strobe light management for BMW F-series over ENET (cable/wifi) </br>
got annoyed with bimmerlight being paid </br>
</br>
React UI (Vite + Tailwind)</br>
Tauri IPC</br>
Rust command scheduling (for timed activation)</br>
HSFZ and DoIP BMW protocols</br>


<img width="639" height="339" alt="image" src="https://github.com/user-attachments/assets/2a246599-c1f1-462b-b035-a065650d5114" />


## Supported cars
|---|---|
| F-series, HSFZ | Front outputs, FEM lamp functions, decorative rear outputs |
| G-series, DoIP | Read-only: connect, identify, read fault codes. No lamp control |
| Simulator | Everything, against a simulated car |

## Log

Every request, reply and blocked request is logged to
`%LOCALAPPDATA%\com.strobes.app\logs\wire.log`

## Getting started

### Requirements

- Node 20+
- Rust stable (1.77+)
- Platform toolchain for Tauri 2: MSVC build tools and WebView2 on Windows,
  Xcode command line tools on macOS, `webkit2gtk` and `libayatana-appindicator` on
  Linux

### Run

```bash
npm install
npm run dev
```

Launches Tauri Desktop view

### Test

```bash
cd src-tauri
cargo test --workspace
```

Includes allowlist tests for every refused request, and regression tests that
run the catalog against a fake car on loopback.

### Package

```bash
npm run build
```

Produces an MSI and NSIS installer on Windows, a `.dmg` on macOS, and `.deb` plus
AppImage on Linux, in `src-tauri/target/release/bundle/`.

## Architecture

```
src-tauri/
  src/                 Tauri shell: IPC surface, session state, wire log
  crates/
    slt-transport/     HSFZ, DoIP and ISO-TP framing, and the request allowlist
    slt-uds/           UDS client and session keepalive
    slt-catalog/       Chassis catalogs and the lamp enumeration
    slt-engine/        Scheduler, safety supervisor, effect library
    slt-sim/           Mock vehicle
src/
  routes/              Connect, Vehicle, Effects, Editor, Lab, Safety
  components/          Shell chrome, the lamp grid and confirmation dialogs
  audio/               Beat detection
catalog/chassis/       Per-chassis TOML
```
