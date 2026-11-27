//! Strobes application library.
//!
//! The Tauri shell is deliberately thin: it owns process lifetime and the IPC
//! surface, and delegates everything else to the `slt-*` crates so the domain
//! logic stays testable without a GUI.

pub mod ipc;
pub mod state;

use std::path::PathBuf;

use tauri::Manager;
use tracing_subscriber::filter::{EnvFilter, Targets};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::Layer;

/// Where the wire log is kept: every frame sent to or received from a car,
/// every blocked request, and fault codes recorded before a clear.
pub fn wire_log_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_STATE_HOME"))
        .or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(base).join("com.strobes.app").join("logs").join("wire.log"))
}

fn init_logging() {
    let console = tracing_subscriber::fmt::layer().with_filter(
        EnvFilter::try_from_env("STROBELIGHT_LOG")
            .unwrap_or_else(|_| EnvFilter::new("info,slt_engine=debug")),
    );

    // Append-only, so a record of what reached the car survives restarts.
    let wire = wire_log_path().and_then(|path| {
        std::fs::create_dir_all(path.parent()?).ok()?;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok()
    });
    let wire_layer = wire.map(|file| {
        tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(file))
            .with_filter(Targets::new().with_target("wire", tracing::Level::INFO))
    });

    tracing_subscriber::registry()
        .with(console)
        .with(wire_layer)
        .init();
    if wire_log_path().is_some() {
        tracing::info!(target: "wire", "Strobes started");
    }
}

/// Builds and runs the desktop application.
pub fn run() {
    init_logging();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state::AppState::new())
        .invoke_handler(tauri::generate_handler![
            ipc::discover_vehicles,
            ipc::connect_vehicle,
            ipc::disconnect_vehicle,
            ipc::connection_status,
            ipc::read_vehicle_info,
            ipc::scan_ecus,
            ipc::read_dtcs,
            ipc::clear_dtcs,
            ipc::read_short_circuit_counters,
            ipc::run_safety_preflight,
            ipc::list_catalogs,
            ipc::load_catalog,
            ipc::active_catalog,
            ipc::list_lamps,
            ipc::list_effects,
            ipc::set_lamp,
            ipc::release_all,
            ipc::panic_stop,
            ipc::start_effect,
            ipc::stop_effect,
            ipc::engine_status,
            ipc::submit_beat,
            ipc::set_beat_sync,
            ipc::set_safety_critical_confirmed,
            ipc::start_simulator,
            ipc::stop_simulator,
            ipc::simulator_status,
        ])
        .build(tauri::generate_context!())
        .expect("failed to start Strobes")
        .run(|app, event| {
            // Closing the window must not leave outputs held: hand everything
            // back over the live connection before the process exits.
            if let tauri::RunEvent::ExitRequested { .. } = event {
                let state = app.state::<state::AppState>();
                tauri::async_runtime::block_on(async {
                    state.session.lock().await.disconnect().await;
                });
            }
        });
}
