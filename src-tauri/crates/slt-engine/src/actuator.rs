//! Turns lamp commands into UDS requests using the loaded catalog.
//!
//! The engine deals in "lamp 0x30 on"; this translates that into the bytes the
//! connected car expects, and remembers exactly what it has taken over so it
//! can hand back that, and only that.
//!
//! Three kinds of catalog action are understood, all of them allowlisted by the
//! transport policy:
//!
//! - **Held output** (`0x2F` IOControl): switched on or off and held until
//!   released with `ReturnControlToECU` for that output.
//! - **Written output** (`0x2E` without a `function` parameter, the F-series
//!   REM): has no return-control, so release writes each touched output back
//!   on and drops the module to the default session, as svietlik does.
//! - **Lamp function** (`0x2E` with a `function` parameter, FEM `D542`): lights
//!   for a bounded time and is switched off by the module itself. Nothing is
//!   held, so nothing needs releasing. Signal lamps only ever go this way.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use slt_catalog::{Action, Catalog, CatalogError};
use slt_transport::EcuAddress;
use slt_uds::{sid, Session, UdsClient, UdsError};

/// Parameter names the lamp actions use.
pub const PARAM_LAMP: &str = "lamp";
pub const PARAM_LEVEL: &str = "level";
pub const PARAM_FUNCTION: &str = "function";
pub const PARAM_TICKS: &str = "ticks";

/// The catalog action id used for lamp control.
pub const LAMP_ACTION: &str = "lamp.set";

/// Extra time a lamp function is lit beyond its step, so consecutive steps
/// join up instead of flickering between writes.
const FUNCTION_MARGIN_MS: u64 = 60;
/// Upper bound on a lamp-function hold, matching the transport policy.
const MAX_FUNCTION_TICKS: u64 = slt_transport::policy::MAX_FUNCTION_TICKS as u64;

/// Actuator failures.
#[derive(Debug, thiserror::Error)]
pub enum ActuatorError {
    #[error(transparent)]
    Catalog(#[from] CatalogError),

    #[error(transparent)]
    Uds(#[from] UdsError),

    #[error("the catalog has no '{0}' action, so lamps cannot be controlled")]
    MissingLampAction(String),

    #[error("lamp 0x{0:02X} is not offered by this catalog")]
    UnsupportedLamp(u8),

    /// Every module was attempted; these are the ones that failed.
    #[error("could not hand everything back: {0}")]
    ReleaseIncomplete(String),
}

type Result<T> = std::result::Result<T, ActuatorError>;

/// How an action is driven, decided from its service and parameters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Held,
    Written,
    Function,
}

fn kind_of(action: &Action) -> Kind {
    if action.service == sid::IO_CONTROL_BY_IDENTIFIER {
        Kind::Held
    } else if action.params.iter().any(|p| p.name == PARAM_FUNCTION) {
        Kind::Function
    } else {
        Kind::Written
    }
}

/// Applies lamp commands to a vehicle.
pub struct Actuator {
    client: Arc<UdsClient>,
    catalog: Arc<Catalog>,
    action_id: String,
    address: EcuAddress,
    /// Outputs currently taken over, per module. Only these are released.
    held: BTreeMap<EcuAddress, BTreeSet<u8>>,
    /// Modules with an open session and a running keepalive.
    sessions: BTreeSet<EcuAddress>,
}

impl Actuator {
    /// Binds an actuator to a client and catalog.
    pub fn new(client: Arc<UdsClient>, catalog: Arc<Catalog>) -> Result<Self> {
        let action = catalog
            .action(LAMP_ACTION)
            .map_err(|_| ActuatorError::MissingLampAction(LAMP_ACTION.to_string()))?;
        let address = catalog.action_address(action)?;
        Ok(Self {
            client,
            action_id: action.id.clone(),
            address,
            catalog,
            held: BTreeMap::new(),
            sessions: BTreeSet::new(),
        })
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// Whether every lamp-control action has a confirmed identifier.
    pub fn catalog_verified(&self) -> bool {
        let actions = self.control_actions();
        !actions.is_empty() && actions.iter().all(|action| action.verified)
    }

    pub fn address(&self) -> EcuAddress {
        self.address
    }

    /// The per-lamp dwell floor this chassis requires.
    pub fn min_dwell_ms(&self) -> u64 {
        self.catalog.min_step_ms()
    }

    /// Whether anything is currently taken over.
    pub fn holds_anything(&self) -> bool {
        self.held.values().any(|lamps| !lamps.is_empty())
    }

    fn control_actions(&self) -> Vec<&Action> {
        self.catalog
            .actions
            .iter()
            .filter(|action| action.id == self.action_id || action.id.starts_with("lamp."))
            .filter(|action| action.id != "lamp.counters")
            .collect()
    }

    /// The action that drives `lamp`: the one that lists it, or `lamp.set` for
    /// catalogs that do not list lamps per action.
    fn action_for_lamp(&self, lamp: u8) -> Result<&Action> {
        let entry = slt_catalog::lamp::by_id(lamp).ok_or(ActuatorError::UnsupportedLamp(lamp))?;
        if !self.catalog.lamps().iter().any(|offered| offered.id == lamp) {
            return Err(ActuatorError::UnsupportedLamp(lamp));
        }
        let listed = self.control_actions().into_iter().find(|action| {
            action
                .lamps
                .iter()
                .any(|code| code.eq_ignore_ascii_case(entry.code))
        });
        match listed {
            Some(action) => Ok(action),
            None if self.control_actions().iter().all(|a| a.lamps.is_empty()) => self
                .catalog
                .action(&self.action_id)
                .map_err(|_| ActuatorError::MissingLampAction(self.action_id.clone())),
            None => Err(ActuatorError::UnsupportedLamp(lamp)),
        }
    }

    /// Opens the session `action` needs on `address`, once, and keeps it alive.
    async fn ensure_session(&mut self, action_session: u8, address: EcuAddress) -> Result<()> {
        if self.sessions.contains(&address) {
            return Ok(());
        }
        let session = if action_session == 0x03 {
            Session::Extended
        } else {
            Session::Default
        };
        self.client.start_session(address, session).await?;
        self.client.start_keepalive(address);
        self.sessions.insert(address);
        Ok(())
    }

    /// Commands one lamp.
    ///
    /// `duration_ms` is how long the step lasts. It only matters for lamp
    /// functions, which are lit for that long and then switched off by the
    /// module; turning a lamp function "off" sends nothing.
    pub async fn set_lamp(&mut self, lamp: u8, level: u8, duration_ms: u64) -> Result<()> {
        let action = self.action_for_lamp(lamp)?.clone();
        let address = self.catalog.action_address(&action)?;
        let kind = kind_of(&action);

        let mut values = HashMap::new();
        match kind {
            Kind::Function => {
                if level == 0 {
                    return Ok(());
                }
                let code = slt_catalog::lamp::function_code(lamp)
                    .ok_or(ActuatorError::UnsupportedLamp(lamp))?;
                let ticks = (duration_ms + FUNCTION_MARGIN_MS).div_ceil(10).clamp(1, MAX_FUNCTION_TICKS);
                values.insert(PARAM_FUNCTION.to_string(), f64::from(code));
                values.insert(PARAM_TICKS.to_string(), ticks as f64);
            }
            Kind::Held | Kind::Written => {
                values.insert(PARAM_LAMP.to_string(), f64::from(lamp));
                if let Some(param) = action.params.iter().find(|p| p.name == PARAM_LEVEL) {
                    // On/off outputs take 0 or 1; anything brighter means on.
                    let value = match param.max {
                        Some(max) if max <= 1.0 => f64::from(u8::from(level > 0)),
                        _ => f64::from(level),
                    };
                    values.insert(PARAM_LEVEL.to_string(), value);
                }
            }
        }

        let payload = action.encode_actuate(&values)?;
        self.ensure_session(action.session, address).await?;
        self.client.request(address, &payload).await?;
        if kind != Kind::Function {
            self.held.entry(address).or_default().insert(lamp);
        }
        Ok(())
    }

    /// Hands back everything taken over, module by module.
    ///
    /// Every module is attempted even if an earlier one fails, so a refused
    /// front release can never leave the rear held. Keepalives stop afterwards,
    /// so any module that did not answer drops its session within seconds.
    pub async fn release_all(&mut self) -> Result<()> {
        self.release(false).await
    }

    /// Like [`release_all`](Self::release_all), and also hands back every front
    /// output in one request on modules this session touched.
    pub async fn panic_release(&mut self) -> Result<()> {
        self.release(true).await
    }

    async fn release(&mut self, everything: bool) -> Result<()> {
        let mut failures = Vec::new();
        let held = std::mem::take(&mut self.held);

        for (address, lamps) in &held {
            for &lamp in lamps {
                if let Err(err) = self.release_one(*address, lamp).await {
                    failures.push(format!("{address} lamp 0x{lamp:02X}: {err}"));
                }
            }
        }

        for address in self.sessions.clone() {
            let written = self
                .control_actions()
                .iter()
                .any(|a| kind_of(a) == Kind::Written && self.catalog.action_address(a).ok() == Some(address));
            let io = self
                .control_actions()
                .iter()
                .find(|a| kind_of(a) == Kind::Held && self.catalog.action_address(a).ok() == Some(address))
                .map(|a| (*a).clone());

            if everything {
                if let Some(action) = io {
                    let mut payload = action.encode_release();
                    payload.push(slt_catalog::lamp::ALL_LAMPS);
                    if let Err(err) = self.client.request(address, &payload).await {
                        failures.push(format!("{address} all outputs: {err}"));
                    }
                }
            }
            if written {
                // Written outputs have no return-control: leave the session.
                if let Err(err) = self.client.start_session(address, Session::Default).await {
                    failures.push(format!("{address} default session: {err}"));
                }
            }
            self.client.stop_keepalive_for(address);
        }
        self.sessions.clear();

        if failures.is_empty() {
            Ok(())
        } else {
            for failure in &failures {
                tracing::warn!(%failure, "release step failed");
            }
            Err(ActuatorError::ReleaseIncomplete(failures.join("; ")))
        }
    }

    /// Releases one held output.
    async fn release_one(&self, address: EcuAddress, lamp: u8) -> Result<()> {
        let action = self.action_for_lamp(lamp)?;
        let payload = match kind_of(action) {
            Kind::Held => {
                let mut payload = action.encode_release();
                payload.push(lamp);
                payload
            }
            Kind::Written => {
                // Restore the output to on; the session change that follows
                // hands it back to the module.
                let mut values = HashMap::new();
                values.insert(PARAM_LAMP.to_string(), f64::from(lamp));
                values.insert(PARAM_LEVEL.to_string(), 1.0);
                action.encode_actuate(&values)?
            }
            Kind::Function => return Ok(()),
        };
        self.client.request(address, &payload).await?;
        Ok(())
    }

    /// Reads per-lamp short-circuit counters for the preflight check.
    ///
    /// `None` means they could not be read, which the preflight reports rather
    /// than treating as "all zero".
    pub async fn read_short_circuit_counters(&self) -> Option<HashMap<u8, u8>> {
        let action = self.catalog.action("lamp.counters").ok()?;
        let address = self.catalog.action_address(action).ok()?;
        match self
            .client
            .read_data_by_identifier(address, action.identifier)
            .await
        {
            Ok(data) => Some(parse_counter_pairs(&data)),
            Err(e) => {
                tracing::warn!(error = %e, "could not read short-circuit counters");
                None
            }
        }
    }
}

/// Parses a counter response as `[lamp, count]` pairs.
fn parse_counter_pairs(data: &[u8]) -> HashMap<u8, u8> {
    data.chunks_exact(2)
        .map(|pair| (pair[0], pair[1]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counter_pairs_parse() {
        let counters = parse_counter_pairs(&[0x03, 12, 0x04, 0, 0x30, 50]);
        assert_eq!(counters.get(&0x03), Some(&12));
        assert_eq!(counters.get(&0x04), Some(&0));
        assert_eq!(counters.get(&0x30), Some(&50));
    }

    #[test]
    fn trailing_odd_byte_is_ignored() {
        let counters = parse_counter_pairs(&[0x03, 12, 0x04]);
        assert_eq!(counters.len(), 1);
    }

    #[test]
    fn empty_response_yields_no_counters() {
        assert!(parse_counter_pairs(&[]).is_empty());
    }
}
