//! Vehicle discovery over UDP broadcast.
//!
//! Both transports announce themselves on a UDP port, so the user never has to
//! know the gateway's IP address. HSFZ uses port 6811 with a control word 0x11
//! identification frame; DoIP uses port 13400 with an ISO 13400 vehicle
//! identification request.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use tokio::net::UdpSocket;

use crate::doip::{self, VehicleAnnouncement};
use crate::error::Result;
use crate::hsfz;
use crate::Protocol;

/// A vehicle gateway found on the network.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct DiscoveredVehicle {
    pub ip: IpAddr,
    pub port: u16,
    pub protocol: Protocol,
    /// VIN, when the announcement included one.
    pub vin: Option<String>,
    /// Gateway logical address, when reported.
    pub logical_address: Option<u16>,
}

/// Broadcasts identification requests on both protocols and collects replies
/// until `timeout` elapses.
///
/// Both are probed because the chassis generation is not known in advance, and
/// a G-series car answers DoIP while an F-series answers HSFZ. Running them
/// concurrently keeps discovery fast.
pub async fn discover(timeout: Duration) -> Result<Vec<DiscoveredVehicle>> {
    let (doip_result, hsfz_result) =
        tokio::join!(discover_doip(timeout), discover_hsfz(timeout));

    let mut found = Vec::new();
    let mut failures = Vec::new();
    match doip_result {
        Ok(mut v) => found.append(&mut v),
        Err(e) => {
            tracing::warn!(error = %e, "DoIP discovery failed");
            failures.push(e);
        }
    }
    match hsfz_result {
        Ok(mut v) => found.append(&mut v),
        Err(e) => {
            tracing::warn!(error = %e, "HSFZ discovery failed");
            failures.push(e);
        }
    }

    // A gateway that answers both protocols would otherwise appear twice.
    found.dedup_by(|a, b| a.ip == b.ip && a.protocol == b.protocol);
    if found.is_empty() && failures.len() == 2 {
        return Err(failures.remove(0));
    }
    Ok(found)
}

/// Sends an ISO 13400 vehicle identification request on every local adapter.
pub async fn discover_doip(timeout: Duration) -> Result<Vec<DiscoveredVehicle>> {
    listen_on_each(timeout, discover_doip_on).await
}

async fn discover_doip_on(
    local: Ipv4Addr,
    destination: Ipv4Addr,
    timeout: Duration,
) -> Result<Vec<DiscoveredVehicle>> {
    let socket = UdpSocket::bind(SocketAddr::from((local, 0))).await?;
    socket.set_broadcast(true)?;

    let request = doip::Message::vehicle_ident_request();
    // Cars answer either protocol version. Sending both costs one extra datagram.
    for version in [0x02u8, 0x03] {
        socket
            .send_to(
                &request.encode_with(version),
                SocketAddr::from((destination, doip::PORT)),
            )
            .await?;
    }

    let mut found = Vec::new();
    let deadline = tokio::time::Instant::now() + timeout;
    let mut buf = [0u8; 1024];

    while let Ok(Ok((len, peer))) =
        tokio::time::timeout_at(deadline, socket.recv_from(&mut buf)).await
    {
        let Ok(Some((message, _))) = doip::decode_message(&buf[..len]) else {
            continue;
        };
        if message.payload_type != doip::PayloadType::VehicleAnnouncement {
            continue;
        }
        let announcement = VehicleAnnouncement::parse(&message.payload).ok();
        found.push(DiscoveredVehicle {
            ip: peer.ip(),
            port: doip::PORT,
            protocol: Protocol::DoIp,
            vin: announcement.as_ref().map(|a| a.vin.clone()),
            logical_address: announcement.as_ref().map(|a| a.logical_address),
        });
    }

    Ok(found)
}

/// Sends an HSFZ identification request on every local adapter.
pub async fn discover_hsfz(timeout: Duration) -> Result<Vec<DiscoveredVehicle>> {
    listen_on_each(timeout, discover_hsfz_on).await
}

async fn discover_hsfz_on(
    local: Ipv4Addr,
    destination: Ipv4Addr,
    timeout: Duration,
) -> Result<Vec<DiscoveredVehicle>> {
    let socket = UdpSocket::bind(SocketAddr::from((local, 0))).await?;
    socket.set_broadcast(true)?;

    // A zero-length identification frame asks the gateway to identify itself.
    let request = hsfz::Frame {
        control: hsfz::ControlWord::VehicleIdent,
        addresses: None,
        payload: Vec::new(),
    }
    .encode();
    socket
        .send_to(
            &request,
            SocketAddr::from((destination, hsfz::CONTROL_PORT)),
        )
        .await?;

    let mut found = Vec::new();
    let deadline = tokio::time::Instant::now() + timeout;
    let mut buf = [0u8; 1024];

    while let Ok(Ok((len, peer))) =
        tokio::time::timeout_at(deadline, socket.recv_from(&mut buf)).await
    {
        let Ok(Some((frame, _))) = hsfz::decode_frame(&buf[..len]) else {
            continue;
        };
        if frame.control != hsfz::ControlWord::VehicleIdent {
            continue;
        }
        // The identification payload begins with the VIN as ASCII. Length
        // varies by gateway firmware, so take the leading printable run.
        let vin = extract_vin(&frame.payload);
        found.push(DiscoveredVehicle {
            ip: peer.ip(),
            port: hsfz::DIAGNOSTIC_PORT,
            protocol: Protocol::Hsfz,
            vin,
            logical_address: None,
        });
    }

    Ok(found)
}

/// Asks every adapter at once. An adapter that cannot broadcast is skipped
/// unless every adapter failed, in which case that error is returned.
async fn listen_on_each<F, Fut>(timeout: Duration, discover_on: F) -> Result<Vec<DiscoveredVehicle>>
where
    F: Fn(Ipv4Addr, Ipv4Addr, Duration) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = Result<Vec<DiscoveredVehicle>>> + Send + 'static,
{
    let targets = broadcast_targets();
    let mut tasks = Vec::with_capacity(targets.len());
    for (local, destination) in targets {
        tasks.push(tokio::spawn(discover_on(local, destination, timeout)));
    }

    let mut found = Vec::new();
    let mut saw_ok = false;
    let mut last_err = None;
    for task in tasks {
        match task.await {
            Ok(Ok(mut vehicles)) => {
                saw_ok = true;
                found.append(&mut vehicles);
            }
            Ok(Err(err)) => last_err = Some(err),
            Err(err) => tracing::warn!(error = %err, "discovery task stopped"),
        }
    }
    if !saw_ok {
        if let Some(err) = last_err {
            return Err(err);
        }
    }
    Ok(found)
}

/// `(local address, broadcast destination)` pairs.
///
/// Each real adapter is asked on its own subnet broadcast. Windows often
/// refuses or silently drops traffic when a link-local ENET adapter is missing
/// from the NIC list, so the IPv4 link-local directed broadcast and the limited
/// broadcast are always included from `0.0.0.0` as well.
fn broadcast_targets() -> Vec<(Ipv4Addr, Ipv4Addr)> {
    let mut targets = Vec::new();
    for nic in crate::nic::ipv4_nics() {
        let directed = nic.broadcast_addr();
        targets.push((nic.ip, directed));
        targets.push((Ipv4Addr::UNSPECIFIED, directed));
    }
    targets.push((
        Ipv4Addr::UNSPECIFIED,
        Ipv4Addr::new(169, 254, 255, 255),
    ));
    targets.push((Ipv4Addr::UNSPECIFIED, Ipv4Addr::BROADCAST));
    targets.sort();
    targets.dedup();
    targets
}

/// Pulls a VIN out of an HSFZ identification payload.
///
/// BMW gateways often pack `BMWVIN` then the 17-character VIN after other
/// ASCII fields. Older firmware may put the VIN first. Either form is accepted.
fn extract_vin(payload: &[u8]) -> Option<String> {
    let text: String = payload
        .iter()
        .map(|&b| b as char)
        .filter(|c| c.is_ascii())
        .collect();
    if let Some(pos) = text.find("BMWVIN") {
        let vin = text.get(pos + 6..pos + 23)?;
        if vin.len() == 17 && vin.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Some(vin.to_string());
        }
    }
    let leading: String = text
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect();
    (leading.len() == 17).then_some(leading)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_a_full_length_vin() {
        assert_eq!(
            extract_vin(b"WBA8E9G51GNT12345"),
            Some("WBA8E9G51GNT12345".to_string())
        );
    }

    #[test]
    fn stops_at_a_non_alphanumeric_byte() {
        assert_eq!(
            extract_vin(b"WBA8E9G51GNT12345\0\xde\xad"),
            Some("WBA8E9G51GNT12345".to_string())
        );
    }

    #[test]
    fn extracts_vin_after_bmw_marker() {
        let payload = b"DIAGADR10BMWMAC0000000000AABMWVINWBA8E9G51GNT12345";
        assert_eq!(
            extract_vin(payload),
            Some("WBA8E9G51GNT12345".to_string())
        );
    }

    #[test]
    fn rejects_a_wrong_length_run() {
        assert_eq!(extract_vin(b"SHORT"), None);
        assert_eq!(extract_vin(b""), None);
        assert_eq!(extract_vin(b"WAYTOOLONGFORAVINNUMBER12345"), None);
    }
}
