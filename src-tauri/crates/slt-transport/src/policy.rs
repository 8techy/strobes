//! What Strobes is allowed to put on the wire.
//!
//! Every request leaves through [`crate::Connection`], and the connection checks
//! it here first. That makes this the one place that decides what can reach a
//! car: no catalog, effect, script or UI path can send anything this module does
//! not allow.
//!
//! The real-vehicle policies are allowlists of exact request shapes. Anything
//! not listed is refused, including every RoutineControl (`0x31`), which is how
//! a probe script once put a body module into flash energy mode
//! (`31 01 0F 0C 03`) and left the car unable to start.
//!
//! Lamp numbering and the FEM lamp-function codes follow the MIT-licensed
//! svietlik PROTOCOL.md (`2F 45 01`, `2E 45 01`, `2E D5 42`).

use crate::EcuAddress;

/// The rules a connection enforces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// BMW F-series over HSFZ: the exact lighting requests listed below.
    BmwF,
    /// Real vehicles without a confirmed lighting protocol (G-series DoIP):
    /// identification, session keepalive and fault-code reads only.
    ReadOnly,
    /// The in-process simulator or a loopback peer. Allows what the simulator
    /// implements, but the hard bans still apply so tests exercise them.
    Loopback,
}

/// A refused request, with the rule that refused it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Denied {
    pub ecu: EcuAddress,
    pub payload: Vec<u8>,
    pub reason: String,
}

impl std::fmt::Display for Denied {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "refused to send {} to {}: {}",
            hex(&self.payload),
            self.ecu,
            self.reason
        )
    }
}

/// Formats bytes as `2F 45 01 ...` for logs and errors.
pub fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

const GATEWAY: u16 = 0x10;
/// Front electronics module: front outputs and lamp functions.
pub const FEM: u16 = 0x40;
/// Rear electronics module.
pub const REM: u16 = 0x72;
/// Modules a scan may ping and identify. Never the engine (0x12).
const SCAN: &[u16] = &[GATEWAY, FEM, 0x41, 0x42, 0x43, 0x44, REM, 0x60];
/// Modules whose fault codes and sessions Strobes touches.
const LIGHTING: &[u16] = &[FEM, REM];

/// Identification reads: VIN, ECU serial, active session.
const READ_DIDS: &[u16] = &[0xF190, 0xF18C, 0xF186];

/// FEM digital outputs Strobes may hold (`2F 45 01 03 <out> <00|01>`).
///
/// Front and accent outputs only. Front turn signals (0x0D, 0x0E, 0x10, 0x11)
/// and the hazard LED (0x26) are absent on purpose: signal lamps are driven only
/// through self-expiring FEM lamp functions.
pub const FEM_OUTPUTS: &[u8] = &[
    0x01, 0x02, // low beam
    0x03, 0x04, // DRL
    0x05, 0x06, // side marker
    0x07, 0x08, // high beam
    0x09, 0x0A, // parking
    0x0B, 0x0C, // front fog
    0x12, 0x13, // bi-xenon shutter
    0x27, 0x28, 0x29, 0x2A, 0x2B, 0x2C, 0x2D, 0x2E, 0x2F, // ambient
    0x30, 0x31, 0x32, 0x33, 0x34, 0x35, // headlight rings, markers, accents
    0x40, 0x41, 0x42, 0x43, 0x44, // dashboard LEDs
];

/// REM outputs Strobes may write (`2E 45 01 <out> <00|01>`).
///
/// Decorative rear lamps only. Brake (0x18, 0x19, 0x23), brake-force (0x1A,
/// 0x1B), reverse (0x1E, 0x1F) and rear turn (0x20, 0x21) are never written on
/// the REM, because this write has no return-control.
pub const REM_OUTPUTS: &[u8] = &[
    0x14, 0x15, // outer tail
    0x16, 0x17, // inner tail
    0x1C, 0x1D, // rear fog
    0x22, // plate
];

/// FEM lamp functions (`2E D5 42 00 <fn> <time>`), which switch themselves off
/// when their time runs out.
pub const FEM_FUNCTIONS: &[u8] = &[
    0x01, // position
    0x03, // low beam
    0x04, // DRL
    0x05, // high beam
    0x06, 0x07, // turn left, right
    0x08, // front fog
    0x09, 0x0A, // cornering
    0x0C, // brake
    0x0E, // rear fog
    0x0F, // reverse
    0x10, 0x11, // parking
    0x12, // hazards
    0x13, // interior
];

/// Longest lamp-function hold, in 10 ms ticks. Two seconds.
pub const MAX_FUNCTION_TICKS: u16 = 200;

/// Hand back every FEM output in one request.
pub const ALL_OUTPUTS: u8 = 0xFE;

impl Policy {
    /// The policy for a connection to a real vehicle over `protocol`.
    pub fn for_vehicle(protocol: crate::Protocol) -> Self {
        match protocol {
            crate::Protocol::Hsfz => Self::BmwF,
            _ => Self::ReadOnly,
        }
    }

    /// Checks one request before it goes on the wire.
    pub fn check(self, ecu: EcuAddress, payload: &[u8]) -> Result<(), Denied> {
        let deny = |reason: &str| Denied {
            ecu,
            payload: payload.to_vec(),
            reason: reason.to_string(),
        };

        if let Some(reason) = hard_ban(ecu, payload) {
            return Err(deny(reason));
        }

        match self {
            Self::Loopback => Ok(()),
            Self::ReadOnly => {
                if is_identification(ecu, payload) {
                    Ok(())
                } else {
                    Err(deny(
                        "this vehicle has no confirmed lighting protocol, so only identification and fault-code reads are allowed",
                    ))
                }
            }
            Self::BmwF => {
                if is_identification(ecu, payload) || is_f_lighting(ecu, payload) {
                    Ok(())
                } else {
                    Err(deny("not on the F-series allowlist"))
                }
            }
        }
    }
}

/// Requests refused under every policy, including the simulator.
fn hard_ban(ecu: EcuAddress, payload: &[u8]) -> Option<&'static str> {
    let Some(&sid) = payload.first() else {
        return Some("empty request");
    };
    if ecu.0 == 0x12 || ecu.0 == 0x7E0 {
        return Some("the engine control module is never addressed");
    }
    match sid {
        0x10 if !matches!(payload, [0x10, 0x01] | [0x10, 0x03]) => {
            Some("only the default and extended sessions are allowed")
        }
        0x11 => Some("ECU reset is never sent"),
        0x27 => Some("security access is never sent"),
        0x28 => Some("communication control is never sent"),
        0x2C => Some("dynamically defined identifiers are never sent"),
        0x31 => Some("routines are never started; one set flash energy mode on a real car"),
        0x34..=0x38 => Some("download and upload services are never sent"),
        0x3D => Some("memory writes are never sent"),
        0x83..=0x87 => Some("timing, security and DTC-setting services are never sent"),
        _ => None,
    }
}

/// Pings, session changes, identification reads and fault-code reads.
fn is_identification(ecu: EcuAddress, payload: &[u8]) -> bool {
    let on = |list: &[u16]| list.contains(&ecu.0);
    match payload {
        [0x3E, 0x00] | [0x3E, 0x80] => on(SCAN),
        [0x10, 0x01] | [0x10, 0x03] => on(LIGHTING),
        [0x22, hi, lo] => on(SCAN) && READ_DIDS.contains(&u16::from_be_bytes([*hi, *lo])),
        [0x19, 0x02, _] => on(LIGHTING),
        _ => false,
    }
}

/// The F-series lighting requests, plus clearing fault codes.
fn is_f_lighting(ecu: EcuAddress, payload: &[u8]) -> bool {
    match (ecu.0, payload) {
        // Clear all stored codes (FS_LOESCHEN). Never the info memory (31 01 0F 06).
        (FEM | REM, [0x14, 0xFF, 0xFF, 0xFF]) => true,
        // Hold a front output on or off.
        (FEM, [0x2F, 0x45, 0x01, 0x03, out, 0x00 | 0x01]) => FEM_OUTPUTS.contains(out),
        // Hand a front output, or all of them, back.
        (FEM, [0x2F, 0x45, 0x01, 0x00, out]) => *out == ALL_OUTPUTS || FEM_OUTPUTS.contains(out),
        // Light a lamp function for a bounded time.
        (FEM, [0x2E, 0xD5, 0x42, 0x00, function, hi, lo]) => {
            let ticks = u16::from_be_bytes([*hi, *lo]);
            FEM_FUNCTIONS.contains(function) && (1..=MAX_FUNCTION_TICKS).contains(&ticks)
        }
        // Switch a decorative rear output.
        (REM, [0x2E, 0x45, 0x01, out, 0x00 | 0x01]) => REM_OUTPUTS.contains(out),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const F: Policy = Policy::BmwF;
    fn at(a: u16) -> EcuAddress {
        EcuAddress::new(a)
    }

    #[test]
    fn the_request_that_set_flash_mode_is_refused_everywhere() {
        for policy in [Policy::BmwF, Policy::ReadOnly, Policy::Loopback] {
            for mode in 0..=3u8 {
                assert!(policy.check(at(FEM), &[0x31, 0x01, 0x0F, 0x0C, mode]).is_err());
            }
            assert!(policy.check(at(FEM), &[0x31, 0x01, 0x0F, 0x06]).is_err());
        }
    }

    #[test]
    fn dangerous_services_are_refused_everywhere() {
        let cases: &[&[u8]] = &[
            &[0x10, 0x02],
            &[0x10, 0x82],
            &[0x10, 0x83],
            &[0x10, 0x41],
            &[0x11, 0x01],
            &[0x27, 0x01],
            &[0x28, 0x03, 0x01],
            &[0x2C, 0x01],
            &[0x31, 0x01, 0xFF, 0x00],
            &[0x31, 0x01, 0x02, 0x05],
            &[0x34, 0x00],
            &[0x36, 0x01],
            &[0x37],
            &[0x3D, 0x11],
            &[0x85, 0x02],
            &[],
        ];
        for policy in [Policy::BmwF, Policy::ReadOnly, Policy::Loopback] {
            for case in cases {
                assert!(policy.check(at(FEM), case).is_err(), "{policy:?} allowed {}", hex(case));
            }
        }
    }

    #[test]
    fn the_engine_module_is_never_addressed() {
        for policy in [Policy::BmwF, Policy::ReadOnly, Policy::Loopback] {
            assert!(policy.check(at(0x12), &[0x3E, 0x00]).is_err());
            assert!(policy.check(at(0x7E0), &[0x22, 0xF1, 0x90]).is_err());
        }
    }

    #[test]
    fn allowed_f_series_requests_pass() {
        let cases: &[(u16, &[u8])] = &[
            (0x10, &[0x3E, 0x00]),
            (FEM, &[0x3E, 0x80]),
            (FEM, &[0x10, 0x03]),
            (REM, &[0x10, 0x01]),
            (0x10, &[0x22, 0xF1, 0x90]),
            (FEM, &[0x19, 0x02, 0xFF]),
            (FEM, &[0x14, 0xFF, 0xFF, 0xFF]),
            (FEM, &[0x2F, 0x45, 0x01, 0x03, 0x30, 0x01]),
            (FEM, &[0x2F, 0x45, 0x01, 0x03, 0x30, 0x00]),
            (FEM, &[0x2F, 0x45, 0x01, 0x00, 0x30]),
            (FEM, &[0x2F, 0x45, 0x01, 0x00, 0xFE]),
            (FEM, &[0x2E, 0xD5, 0x42, 0x00, 0x0C, 0x00, 0x14]),
            (REM, &[0x2E, 0x45, 0x01, 0x22, 0x00]),
            (REM, &[0x2E, 0x45, 0x01, 0x14, 0x01]),
        ];
        for (ecu, payload) in cases {
            assert!(F.check(at(*ecu), payload).is_ok(), "refused {}", hex(payload));
        }
    }

    #[test]
    fn lighting_shapes_outside_the_allowlist_are_refused() {
        let cases: &[(u16, &[u8])] = &[
            // Signal lamps are never held on the FEM.
            (FEM, &[0x2F, 0x45, 0x01, 0x03, 0x0D, 0x01]),
            (FEM, &[0x2F, 0x45, 0x01, 0x03, 0x26, 0x01]),
            // All outputs at once.
            (FEM, &[0x2F, 0x45, 0x01, 0x03, 0xFE, 0x01]),
            // Levels other than on or off.
            (FEM, &[0x2F, 0x45, 0x01, 0x03, 0x30, 0xFF]),
            (FEM, &[0x2F, 0x45, 0x01, 0x03, 0x30, 0x64]),
            // Freeze or reset-to-default control parameters.
            (FEM, &[0x2F, 0x45, 0x01, 0x02, 0x30]),
            // Any other IOControl identifier.
            (FEM, &[0x2F, 0xD0, 0xFF, 0x00]),
            // Brake, reverse and turn on the REM.
            (REM, &[0x2E, 0x45, 0x01, 0x18, 0x00]),
            (REM, &[0x2E, 0x45, 0x01, 0x23, 0x00]),
            (REM, &[0x2E, 0x45, 0x01, 0x1E, 0x01]),
            (REM, &[0x2E, 0x45, 0x01, 0x20, 0x01]),
            // REM write on the FEM, FEM forms on the REM.
            (FEM, &[0x2E, 0x45, 0x01, 0x22, 0x01]),
            (REM, &[0x2F, 0x45, 0x01, 0x03, 0x22, 0x01]),
            // Lamp function held too long, for zero time, or unknown.
            (FEM, &[0x2E, 0xD5, 0x42, 0x00, 0x05, 0x00, 0xC9]),
            (FEM, &[0x2E, 0xD5, 0x42, 0x00, 0x05, 0x00, 0x00]),
            (FEM, &[0x2E, 0xD5, 0x42, 0x00, 0x02, 0x00, 0x10]),
            (FEM, &[0x2E, 0xD5, 0x42, 0x01, 0x05, 0x00, 0x10]),
            // Any other write.
            (FEM, &[0x2E, 0x30, 0x61, 0x01]),
            // Trailing bytes.
            (FEM, &[0x2F, 0x45, 0x01, 0x03, 0x30, 0x01, 0x00]),
            // Lighting requests to modules that do not own them.
            (0x30, &[0x2E, 0x45, 0x01, 0x22, 0x01]),
            (0x60, &[0x14, 0xFF, 0xFF, 0xFF]),
            // Reads outside the identification set.
            (FEM, &[0x22, 0x10, 0x0A]),
            (FEM, &[0x22, 0xD5, 0x42]),
            // Sessions on modules Strobes does not drive.
            (0x10, &[0x10, 0x03]),
        ];
        for (ecu, payload) in cases {
            assert!(F.check(at(*ecu), payload).is_err(), "allowed {}", hex(payload));
        }
    }

    #[test]
    fn read_only_policy_allows_no_lighting() {
        let p = Policy::ReadOnly;
        assert!(p.check(at(0x10), &[0x22, 0xF1, 0x90]).is_ok());
        assert!(p.check(at(FEM), &[0x19, 0x02, 0xFF]).is_ok());
        assert!(p.check(at(FEM), &[0x2F, 0x45, 0x01, 0x03, 0x30, 0x01]).is_err());
        assert!(p.check(at(FEM), &[0x14, 0xFF, 0xFF, 0xFF]).is_err());
        assert!(p.check(at(FEM), &[0x2F, 0x00, 0x00, 0x03, 0x30, 0x64]).is_err());
    }

    #[test]
    fn signal_outputs_are_absent_from_held_output_lists() {
        for signal in [0x0D, 0x0E, 0x10, 0x11, 0x18, 0x19, 0x1A, 0x1B, 0x1E, 0x1F, 0x20, 0x21, 0x23, 0x26] {
            assert!(!FEM_OUTPUTS.contains(&signal));
            assert!(!REM_OUTPUTS.contains(&signal));
        }
    }
}
