//! Local IPv4 adapters.
//!
//! An ENET cable shows up as its own interface, usually link-local
//! (`169.254.0.0/16`), while Wi-Fi or a phone hotspot keeps the default route.
//! Connecting or broadcasting without binding to that adapter makes Windows
//! pick the wrong source address. The gateway then resets the socket (os error
//! 10054) or the broadcast is reported unreachable (os error 10065).
//!
//! On Windows, `if-addrs` often omits adapters that only have an APIPA address.
//! Those are exactly the ENET interfaces, so Windows uses `ipconfig` instead.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use tokio::net::TcpStream;

use crate::error::{Result, TransportError};

/// One IPv4 address assigned to a local interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ipv4Nic {
    pub ip: Ipv4Addr,
    pub netmask: Ipv4Addr,
    pub broadcast: Option<Ipv4Addr>,
}

impl Ipv4Nic {
    /// Whether `target` sits in this adapter's subnet.
    pub fn contains(self, target: Ipv4Addr) -> bool {
        let mask = u32::from(self.netmask);
        if mask == 0 {
            return false;
        }
        (u32::from(self.ip) & mask) == (u32::from(target) & mask)
    }

    /// Directed broadcast for this subnet.
    pub fn broadcast_addr(self) -> Ipv4Addr {
        if let Some(broadcast) = self.broadcast {
            return broadcast;
        }
        let mask = u32::from(self.netmask);
        Ipv4Addr::from(u32::from(self.ip) | !mask)
    }
}

fn netmask_from_prefix(len: u8) -> Ipv4Addr {
    if len == 0 {
        return Ipv4Addr::UNSPECIFIED;
    }
    let len = u32::from(len).min(32);
    Ipv4Addr::from(u32::MAX << (32 - len))
}

/// IPv4 adapters, skipping loopback.
pub fn ipv4_nics() -> Vec<Ipv4Nic> {
    #[cfg(windows)]
    {
        let mut nics = ipv4_nics_windows();
        if nics.is_empty() {
            nics = ipv4_nics_if_addrs();
        }
        return nics;
    }
    #[cfg(not(windows))]
    {
        ipv4_nics_if_addrs()
    }
}

fn ipv4_nics_if_addrs() -> Vec<Ipv4Nic> {
    let Ok(addrs) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    addrs
        .into_iter()
        .filter(|iface| !iface.is_loopback())
        .filter_map(|iface| match iface.addr {
            if_addrs::IfAddr::V4(v4) if !v4.ip.is_unspecified() => Some(Ipv4Nic {
                ip: v4.ip,
                netmask: v4.netmask,
                broadcast: v4.broadcast,
            }),
            _ => None,
        })
        .collect()
}

#[cfg(windows)]
fn ipv4_nics_windows() -> Vec<Ipv4Nic> {
    let Ok(adapters) = ipconfig::get_adapters() else {
        return Vec::new();
    };
    let mut nics = Vec::new();
    for adapter in adapters {
        if adapter.oper_status() != ipconfig::OperStatus::IfOperStatusUp {
            continue;
        }
        if adapter.if_type() == ipconfig::IfType::SoftwareLoopback {
            continue;
        }
        for &addr in adapter.ip_addresses() {
            let IpAddr::V4(ip) = addr else {
                continue;
            };
            if ip.is_loopback() || ip.is_unspecified() {
                continue;
            }
            let prefix_len = prefix_len_for(ip, adapter.prefixes()).unwrap_or_else(|| {
                if ip.is_link_local() {
                    16
                } else {
                    24
                }
            });
            let netmask = netmask_from_prefix(prefix_len);
            nics.push(Ipv4Nic {
                ip,
                netmask,
                broadcast: Some(Ipv4Addr::from(u32::from(ip) | !u32::from(netmask))),
            });
        }
    }
    nics
}

#[cfg(windows)]
fn prefix_len_for(ip: Ipv4Addr, prefixes: &[(IpAddr, u32)]) -> Option<u8> {
    let mut best: Option<u8> = None;
    for &(prefix, len) in prefixes {
        let IpAddr::V4(network) = prefix else {
            continue;
        };
        if !(1..=30).contains(&len) {
            continue;
        }
        let mask = u32::MAX << (32 - len);
        if (u32::from(ip) & mask) != (u32::from(network) & mask) {
            continue;
        }
        let len = len as u8;
        best = Some(best.map_or(len, |current| current.max(len)));
    }
    best
}

/// The local address Windows should use as the source when talking to `target`.
///
/// Loopback stays on loopback so the simulator is unaffected. A link-local car
/// address prefers a link-local adapter even when the reported netmask would
/// not otherwise contain it.
pub fn local_ipv4_for(target: Ipv4Addr) -> Option<Ipv4Addr> {
    if target.is_loopback() {
        return Some(Ipv4Addr::LOCALHOST);
    }
    let nics = ipv4_nics();
    if let Some(nic) = nics.iter().find(|nic| nic.contains(target)) {
        return Some(nic.ip);
    }
    if target.is_link_local() {
        return nics
            .iter()
            .find(|nic| nic.ip.is_link_local())
            .map(|nic| nic.ip);
    }
    None
}

/// Opens a TCP connection sourced from the adapter that can reach `target`.
pub async fn connect_tcp(target: SocketAddr, timeout: Duration) -> Result<TcpStream> {
    let socket = tokio::net::TcpSocket::new_v4()?;
    if let IpAddr::V4(ip) = target.ip() {
        if let Some(local) = local_ipv4_for(ip) {
            tracing::info!(
                %local,
                %target,
                "binding the diagnostic socket to the adapter on the car's subnet"
            );
            socket.bind(SocketAddr::new(IpAddr::V4(local), 0))?;
        }
    }
    let stream = tokio::time::timeout(timeout, socket.connect(target))
        .await
        .map_err(|_| TransportError::Timeout(timeout))??;
    stream.set_nodelay(true)?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subnet_match_uses_the_netmask() {
        let nic = Ipv4Nic {
            ip: Ipv4Addr::new(169, 254, 1, 10),
            netmask: Ipv4Addr::new(255, 255, 0, 0),
            broadcast: None,
        };
        assert!(nic.contains(Ipv4Addr::new(169, 254, 87, 130)));
        assert!(!nic.contains(Ipv4Addr::new(192, 168, 1, 20)));
    }

    #[test]
    fn directed_broadcast_is_derived_from_the_mask() {
        let nic = Ipv4Nic {
            ip: Ipv4Addr::new(169, 254, 1, 10),
            netmask: Ipv4Addr::new(255, 255, 0, 0),
            broadcast: None,
        };
        assert_eq!(nic.broadcast_addr(), Ipv4Addr::new(169, 254, 255, 255));
    }

    #[test]
    fn loopback_targets_stay_on_loopback() {
        assert_eq!(
            local_ipv4_for(Ipv4Addr::LOCALHOST),
            Some(Ipv4Addr::LOCALHOST)
        );
    }

    #[test]
    fn netmask_from_common_prefix_lengths() {
        assert_eq!(netmask_from_prefix(16), Ipv4Addr::new(255, 255, 0, 0));
        assert_eq!(netmask_from_prefix(24), Ipv4Addr::new(255, 255, 255, 0));
        assert_eq!(netmask_from_prefix(28), Ipv4Addr::new(255, 255, 255, 240));
    }
}
