strobe light management for BMW F-series over ENET (cable/wifi) </br>
got annoyed with bimmerlight being paid </br>
</br>
React UI (Vite + Tailwind)</br>
Tauri IPC</br>
Rust command scheduling (for timed activation)</br>
HSFZ and DoIP BMW protocols</br>


<img width="639" height="339" alt="image" src="https://github.com/user-attachments/assets/2a246599-c1f1-462b-b035-a065650d5114" />


## Supported cars

| Chassis | Status |
|---|---|
| F-series (F20-F87), HSFZ | Front outputs, FEM lamp functions, decorative rear outputs |
| G-series, DoIP | Read-only: connect, identify, read fault codes. No lamp control |
| Simulator | Everything, against a built-in mock car |

**Use it parked.** Overriding exterior lighting on the road is dangerous and,
in most places, illegal.

## Safety

Strobes can only send a fixed list of lighting requests. The list lives in
[`slt-transport/src/policy.rs`](src-tauri/crates/slt-transport/src/policy.rs),
and every request is checked against it at the single point where bytes reach
the car. Nothing else can get past it: not a catalog, an effect, the UI, or a
script.

- **Never sent:** routines (`0x31`), programming or other non-standard sessions,
  ECU reset, security access, downloads, memory writes, communication control,
  and anything addressed to the engine module.
- **Signal lamps** (brake, turn, reverse, hazard) are only lit through the FEM's
  timed lamp functions, for at most 2 seconds. The car switches them off itself,
  and Strobes asks for a "parked" confirmation once per session first.
- **Releasing** hands back only the outputs that were actually used, module by
  module. Rear outputs are restored and returned to the module, never forced off.
  Closing the app, reconnecting or loading a catalog releases first.
- **Effects and the Lab** need a passed preflight check.
- **Clear codes** uses the standard clear (`14 FF FF FF`) on the front and rear
  modules only, asks first, and logs the codes beforehand.

### Why

An earlier development script guessed diagnostic routines on a live F30 to
find the lighting commands. One of them (`31 01 0F 0C 03`) put the body module
into flash energy mode, and the car would not start until it was reflashed.

**Never find identifiers by trying requests on a car.** Take them from BMW's
job files or captures of BMW's own tools, add the exact request shapes to the
policy with tests, and only then send them. See
[catalog/README.md](catalog/README.md).

### Wire log

Every request, reply and blocked request is appended to
`%LOCALAPPDATA%\com.strobes.app\logs\wire.log` (on Linux and macOS, under
`$XDG_STATE_HOME` or your home directory). If anything goes wrong on a car, that
file shows exactly what was sent.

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
run the real F-series catalog against a fake car on loopback. No car is needed.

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
