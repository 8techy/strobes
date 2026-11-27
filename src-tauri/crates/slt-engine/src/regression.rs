//! Regression tests against a fake F-series car on loopback.
//!
//! The fake car answers every request positively and records the exact bytes
//! it received. The connection runs the real-vehicle policy (`Policy::BmwF`)
//! and the real `catalog/chassis/f-series.toml`, so these tests see what a car
//! would see.
//!
//! They pin down the failures found after a no-start on 2026-11-14: releases
//! that wrote OFF to brake lights, keepalives left running, a refused front
//! release that skipped the rear, and signal lamps held instead of timed.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use slt_transport::{Connection, Policy, Protocol};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::effect::{self, Effect, LampCommand, Step, Timing};
use crate::{Actuator, Engine, SafetySupervisor};

type Log = Arc<Mutex<Vec<(u8, Vec<u8>)>>>;

const FEM: u8 = 0x40;
const REM: u8 = 0x72;
const BRAKE_AND_SIGNAL_OUTPUTS: &[u8] = &[
    0x0D, 0x0E, 0x10, 0x11, 0x18, 0x19, 0x1A, 0x1B, 0x1E, 0x1F, 0x20, 0x21, 0x23, 0x26,
];

struct FakeCar {
    engine: Engine,
    client: Arc<slt_uds::UdsClient>,
    log: Log,
}

/// Starts a fake car. `refuse_fem_release` makes the FEM reject
/// ReturnControlToECU, as a car in the wrong session does.
async fn fake_car(refuse_fem_release: bool) -> FakeCar {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log: Log = Arc::default();
    let record = Arc::clone(&log);
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        loop {
            let mut header = [0u8; 6];
            if stream.read_exact(&mut header).await.is_err() {
                return;
            }
            let len = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
            let mut body = vec![0u8; len];
            if stream.read_exact(&mut body).await.is_err() {
                return;
            }
            let (tester, ecu, payload) = (body[0], body[1], body[2..].to_vec());
            record.lock().unwrap().push((ecu, payload.clone()));
            if payload.first() == Some(&0x3E) && payload.get(1) == Some(&0x80) {
                continue;
            }
            let reply = if refuse_fem_release
                && ecu == FEM
                && payload.starts_with(&[0x2F, 0x45, 0x01, 0x00])
            {
                vec![0x7F, 0x2F, 0x7F]
            } else {
                let mut reply = payload.clone();
                reply[0] += 0x40;
                reply
            };
            let mut frame = ((reply.len() + 2) as u32).to_be_bytes().to_vec();
            frame.extend([0x00, 0x01, ecu, tester]);
            frame.extend(reply);
            if stream.write_all(&frame).await.is_err() {
                return;
            }
        }
    });

    let connection = Connection::open_with_policy(
        Protocol::Hsfz,
        "127.0.0.1",
        Some(port),
        Duration::from_secs(2),
        Some(Policy::BmwF),
    )
    .await
    .unwrap();
    assert_eq!(connection.policy(), Policy::BmwF);
    let client = Arc::new(slt_uds::UdsClient::new(connection));
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../catalog/chassis/f-series.toml");
    let catalog = Arc::new(slt_catalog::Catalog::load(&path).unwrap());
    let actuator = Actuator::new(Arc::clone(&client), catalog).unwrap();
    let engine = Engine::spawn(actuator, SafetySupervisor::new(Duration::from_millis(40)));
    FakeCar { engine, client, log }
}

impl FakeCar {
    async fn ready(&self) {
        let preflight = SafetySupervisor::new(Duration::ZERO).evaluate_preflight(
            vec![],
            Some(HashMap::new()),
            true,
        );
        self.engine.set_preflight(preflight).await.unwrap();
    }

    fn sent(&self) -> Vec<(u8, Vec<u8>)> {
        self.log.lock().unwrap().clone()
    }

    fn sent_to(&self, ecu: u8) -> Vec<Vec<u8>> {
        self.sent().into_iter().filter(|(e, _)| *e == ecu).map(|(_, p)| p).collect()
    }

    /// Asserts nothing outside the allowlist, and no signal output, was sent.
    fn assert_clean(&self) {
        for (ecu, payload) in self.sent() {
            assert_ne!(payload[0], 0x31, "a routine reached the car: {payload:02X?}");
            assert!(
                Policy::BmwF
                    .check(slt_transport::EcuAddress::new(u16::from(ecu)), &payload)
                    .is_ok(),
                "{payload:02X?} to 0x{ecu:02X} is not on the allowlist"
            );
            let output = match payload.as_slice() {
                [0x2F, 0x45, 0x01, 0x03, out, _] | [0x2E, 0x45, 0x01, out, _] => Some(*out),
                _ => None,
            };
            if let Some(out) = output {
                assert!(
                    !BRAKE_AND_SIGNAL_OUTPUTS.contains(&out),
                    "signal output 0x{out:02X} was written directly: {payload:02X?}"
                );
            }
        }
    }
}

fn preset(id: &str) -> Effect {
    effect::presets().into_iter().find(|e| e.id == id).unwrap()
}

async fn wait(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

#[tokio::test]
async fn stopping_a_front_only_effect_never_touches_the_rear() {
    let car = fake_car(false).await;
    car.ready().await;
    car.engine.start(preset("wig-wag")).await.unwrap();
    wait(300).await;
    car.engine.stop().await.unwrap();
    assert!(car.sent_to(REM).is_empty(), "REM traffic: {:02X?}", car.sent_to(REM));
    // Each ring is handed back individually.
    let fem = car.sent_to(FEM);
    assert!(fem.contains(&vec![0x2F, 0x45, 0x01, 0x00, 0x30]));
    assert!(fem.contains(&vec![0x2F, 0x45, 0x01, 0x00, 0x31]));
    car.assert_clean();
}

#[tokio::test]
async fn panic_with_nothing_running_sends_nothing() {
    let car = fake_car(false).await;
    car.engine.panic_stop().await.unwrap();
    wait(50).await;
    assert!(car.sent().is_empty(), "sent {:02X?}", car.sent());
}

#[tokio::test]
async fn rear_outputs_are_restored_on_then_handed_back() {
    // JDM Drift drives the rear taillights through the REM.
    let car = fake_car(false).await;
    car.ready().await;
    car.engine.start(preset("jdm-drift")).await.unwrap();
    wait(400).await;
    // Switching effects releases the first one without writing anything off.
    car.engine.start(preset("wig-wag")).await.unwrap();
    wait(200).await;
    car.engine.stop().await.unwrap();

    let rem = car.sent_to(REM);
    let restores: Vec<_> = rem
        .iter()
        .filter(|p| p.len() == 5 && p[..3] == [0x2E, 0x45, 0x01] && p[4] == 0x01)
        .collect();
    assert!(!restores.is_empty(), "rear outputs were not restored: {rem:02X?}");
    assert_eq!(rem.last(), Some(&vec![0x10, 0x01]), "REM left in extended session");
    assert!(!car.client.keepalive_running(), "keepalive still running after stop");
    car.assert_clean();
}

#[tokio::test]
async fn a_refused_front_release_still_releases_the_rear() {
    let car = fake_car(true).await;
    car.ready().await;
    car.engine.start(preset("jdm-drift")).await.unwrap();
    wait(300).await;
    let result = car.engine.stop().await;
    assert!(result.is_err(), "the refused FEM release must be reported");
    let rem = car.sent_to(REM);
    assert_eq!(rem.last(), Some(&vec![0x10, 0x01]), "REM was skipped: {rem:02X?}");
    assert!(!car.client.keepalive_running());
    car.assert_clean();
}

#[tokio::test]
async fn signal_lamps_only_ever_go_out_as_timed_functions() {
    let car = fake_car(false).await;
    car.ready().await;
    let brake = slt_catalog::lamp::by_code("FN_BRAKE").unwrap().id;
    let hazard = slt_catalog::lamp::by_code("FN_HAZARD").unwrap().id;
    let show = Effect {
        id: "signals".into(),
        name: "signals".into(),
        description: String::new(),
        steps: vec![
            Step {
                commands: vec![LampCommand::on(brake), LampCommand::on(hazard)],
                duration_ms: 150,
            },
            Step {
                commands: vec![LampCommand::off(brake), LampCommand::off(hazard)],
                duration_ms: 150,
            },
        ],
        looping: false,
        timing: Timing::Fixed,
    };

    // Refused until the signal-lamp confirmation is given.
    assert!(car.engine.start(show.clone()).await.is_err());
    assert!(car.sent().is_empty());

    car.engine.set_safety_critical_confirmed(true).await.unwrap();
    car.engine.start(show).await.unwrap();
    wait(500).await;

    let fem = car.sent_to(FEM);
    let functions: Vec<_> = fem.iter().filter(|p| p.starts_with(&[0x2E, 0xD5, 0x42])).collect();
    assert_eq!(functions.len(), 2, "{fem:02X?}");
    for request in functions {
        let ticks = u16::from_be_bytes([request[5], request[6]]);
        assert!((1..=200).contains(&ticks));
        // 150 ms step plus margin, not a long hold.
        assert_eq!(ticks, 21);
    }
    // The off step sends nothing: the FEM ends the function itself.
    assert!(!fem.iter().any(|p| p.starts_with(&[0x2E, 0xD5, 0x42]) && p[6] == 0));
    car.assert_clean();
}

#[tokio::test]
async fn manual_lamps_need_a_passed_preflight() {
    let car = fake_car(false).await;
    assert!(car.engine.set_lamp(0x30, 100).await.is_err());
    assert!(car.sent().is_empty());
    car.ready().await;
    car.engine.set_lamp(0x30, 100).await.unwrap();
    assert!(car.sent_to(FEM).contains(&vec![0x2F, 0x45, 0x01, 0x03, 0x30, 0x01]));
    // All-lamps and signal outputs are refused before anything is sent.
    let before = car.sent().len();
    assert!(car.engine.set_lamp(0xFE, 100).await.is_err());
    assert!(car.engine.set_lamp(0x18, 0).await.is_err());
    assert_eq!(car.sent().len(), before);
    car.engine.release_all().await.unwrap();
    assert!(!car.client.keepalive_running());
    car.assert_clean();
}
