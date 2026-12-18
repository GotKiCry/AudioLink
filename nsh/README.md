# AudioLink (M0 prototype + M1 real core + M2 Android embedded shell + M3 Windows productization + M4 Android engine evaluation + M5 closure)

This directory is the standalone **Native Shell (NSH)** app for the AudioLink
UI migration and is the **current cross-platform shell** (Windows desktop +
Android embedded UI bundle). It sits outside the root Cargo workspace so the
existing product gates, legacy `desktop/`, `android/` host and `core/` stay
untouched.

## Migration documents (docs/79–84)

- M0 feasibility report: [`docs/79-nsh-migration-m0.md`](../docs/79-nsh-migration-m0.md)
- M1 real-core report and Go/No-Go decision: [`docs/80-nsh-migration-m1.md`](../docs/80-nsh-migration-m1.md)
- M2 Android NshView embedding + host channel report: [`docs/81-nsh-migration-m2.md`](../docs/81-nsh-migration-m2.md)
- M3 Windows productization report (tray/update/installer/a11y): [`docs/82-nsh-migration-m3.md`](../docs/82-nsh-migration-m3.md)
- M4 Android engine in-process evaluation report (keep UniFFI/JNA): [`docs/83-nsh-migration-m4.md`](../docs/83-nsh-migration-m4.md)
- **M5 migration closure (design/docs, license compliance, updater-backup fix, owner TODOs)**: [`docs/84-nsh-migration-m5.md`](../docs/84-nsh-migration-m5.md)
- PC NSH legacy-config compatibility removal (Owner 2026-12-17): see the addendum at the top of [`docs/82-nsh-migration-m3.md`](../docs/82-nsh-migration-m3.md); NSH now uses only its own data directory and identity flow.

## M5: migration closure

- Design baseline: NSH + `apple-design-skill` Apple HIG baseline (`docs/79` §6,
  `nsh/theme.json`, `nsh/src/design.ts`, `nsh/App.tsx`, `nsh/AndroidApp.tsx`);
  Fluent 2 / macOS HIG documents in `docs/design/` are archived history.
- License compliance: `docs/compliance/license-report.md` /
  `THIRD-PARTY-NOTICES.md` now include `nsh/ext` metadata (merged by
  `tools/license-audit.ps1`) plus the verified NSH AAR runtime component list
  (`docs/compliance/nsh-aar-components.md` + `.json`); synced to Android assets.
- Updater cleanup: stale `.nsh-updater-old-<pid>-AudioLink.exe` backups
  are removed safely at startup by the bridge (`src/maintenance.rs`), and
  `tools/package-windows.ps1` patches the generated Inno script to delete
  them on install/uninstall.
- Legacy shells: `desktop/` (Tauri + Fluent 2) and the old Android Compose UI
  are marked legacy/fallback in docs/AGENTS files, kept intact for rollback;
  Android Kotlin Service/audio/FFI/self-update remain product core.
- External owner TODOs (not pretended done): Windows code signing certificate
  + signtool, production updater public key / signing key / feed / `latest.json`
  release flow, 8h soak, real tray-menu/keyboard-focus/reduceMotion/fontScale
  screenshots, multi-monitor hot-plug, Android M2 unverified items, AAR size
  strategy. See `docs/84-nsh-migration-m5.md`.

## M4: Android engine in-process evaluation (no production path switch)

M4 evaluated moving the Android `audiolink-engine` boundary from the existing
UniFFI/JNA bridge to an NSH nshm-linked custom `nsh.aar` or a hybrid JNI cdylib.
It is an evidence-based assessment only: **no Android/JS production path was
changed**. Key conclusions (details, numbers and raw evidence in
`docs/83-nsh-migration-m4.md`):

- Official NSH 0.10.0 `nsh.aar` + `NshView` runs TSX bundles/signed packages;
  its stock `libnsh.so` exports no `Native.runRust`/`nsh_app_*` symbols, so the
  embedded AAR cannot load an app's own Rust nshm without a custom NSH build.
- Android audio I/O stays in Kotlin, so an nshm link would still need JNI PCM
  callbacks; it would only remove the low-frequency UniFFI/JNA control calls.
- Existing debug arm64 APK: 73,006,975 B (`libnsh.so` 53,707,160 B); release
  arm64 APK: 61,018,701 B (native libs 59,062,680 B). The aarch64 nshm probe
  linking the real core is 4,103,504 B (cold build 137,083 ms); JNA host proxy
  shows ~0.31 µs scalar calls and ~36.4 µs per native-thread callback (JNA
  attach/detach per callback), about 0.37% of a 10 ms frame on host.
- Recommendation: keep UniFFI/JNA; revisit only if NSH ships embedded Rust
  module support or on-device profiling proves FFI callback cost matters, in
  which case a local JNI hot-path optimization is preferable to a custom AAR.

## M3: Windows shell productization

The desktop entry (`App.tsx`) now has the Windows shell features needed for an
installed product, while keeping the independent app id/display name
`AudioLink` / `com.gotkicry.audiolink.nsh` so the classic Tauri app
(`com.gotkicry.audiolink`) and its data are never overwritten:

- **Tray / background / single instance**: `Tray.set` icon, tooltip and menu
  (`Show main window`, `Pause/Resume broadcast`, live status, `Quit`); closing
  the window hides it to the tray while the engine/audio keeps running;
  `singleInstance` + `Application.on("secondInstance")` brings the existing
  window forward and logs the second launch arguments.
- **Explicit shutdown**: tray quit, `Application.on("quit")` and update install
  call `Core.shutdown(graceMs)` (stops loopback, sends stop/disconnect,
  drops discovery, awaits `Engine::shutdown()`); duration is returned, written
  to `core.log` and exposed as `snapshot.shutdownMs`.
- **Launch at login**: Settings toggle calls `Application.setLaunchAtLogin`
  only when the user changes it (HKCU Run value `com.gotkicry.audiolink.nsh`,
  off by default, removed by the Inno uninstaller; never written at startup).
- **Window state**: `Window.state().placement` is persisted in NSH `Storage`
  (`src/windowState.ts`, key `audiolink.nsh.window.main.v1`) and fitted to the
  current displays on launch (out-of-bounds/offscreen fallback to the primary
  display, oversized clamp, maximized mode preserved).
- **Logs**: `nsh.json` sets `dataDir` and `logDir` to
  `%APPDATA%\com.gotkicry.audiolink.nsh` and its `logs` folder. The bridge
  writes `core.log` (1 MiB, 3 backups) there; the NSH runner opens `app.log`
  in the same folder on its first logged line (warnings/errors/app console),
  so a clean run can contain only `core.log`. Settings has real `Open log
  folder` and `Export logs` actions (export writes a combined text bundle to
  `Documents\AudioLink Logs` by default; `AUDIOLINK_NSH_EXPORT_DIR`
  overrides).
- **Own data directory only**: NSH keeps its own data directory
  (`%APPDATA%\com.gotkicry.audiolink.nsh\core`) for settings and identity.
  The classic Tauri directory is never read, imported or written by NSH
  (owner decision 2026-12-17: no legacy config compatibility). When NSH has
  no identity yet, the engine creates a new one in its own directory.
  ALP/2 and ports 58290/58280 stay unchanged (port fallback notice remains
  when another AudioLink instance is already using the default port).
- **Updates**: official `nsh/updater` (Ed25519 signed manifest + SHA-256/size
  verification + in-place replace and restart). `nsh.json` uses
  `updater.source = "runtime"` with a **development test public key**; the
  feed URL comes from `Core.updateFeedUrl()` (`AUDIOLINK_NSH_UPDATE_URL` env
  override for local verification, otherwise a production placeholder URL
  pending owner configuration). Settings exposes check/download-install with
  real progress, notes and error states. No private key is committed; the
  test key lives only under gitignored `target/evidence/nsh-m3/keys/`.
- **Installer**: `pwsh nsh/tools/package-windows.ps1` wraps
  `nsh package --target windows`, adds a per-user Inno Setup 6 install to
  `PATH` when `ISCC.exe` is not found, and produces
  `.nsh\out\AudioLink-setup.exe` in addition to the unpacked directory,
  `.zip`, `.iss` and update archive. The NSH installer is unsigned (no code
  signing certificate on the build machine).
- **Settings screen** (`设置`): tray behaviour, launch at login, language
  (`Follow system` / `简体中文` / `English`), NSH data directories/identity,
  log actions, software update. The always-on low-latency profile uses 10 ms
  Opus frames. Jitter buffer priority is **per connected device**, not a
  global setting: each device row exposes Latency first (120 ms) / Stability
  first (250 ms), changes apply live only to that peer channel (no engine
  restart, other devices unaffected) and sync over `SET_JITTER_POLICY`
  (`0x23`, LWW `(rev, origin NodeId)`), persisted per peer fingerprint in
  `core/settings.json` under `peerJitterPolicies` with legacy `jitterPriority`
  / `lowLatency` ignored; see `docs/91-per-peer-jitter-policy.md`. Broadcast
  defaults to armed and persists only the manual pause flag
  (`broadcastPaused`); the main button and tray item show `Pause broadcast`
  when armed and `Resume broadcast` when paused.

New optional environment variables (evidence/isolated runs):

| Variable | Purpose |
|---|---|
| `AUDIOLINK_NSH_LOG_DIR` | Override the configured log directory (otherwise `nsh.json` `logDir` / `<data dir>/logs`). |
| `AUDIOLINK_NSH_EXPORT_DIR` | Override the log export directory (default `%USERPROFILE%\Documents\AudioLink Logs`). |
| `AUDIOLINK_NSH_UPDATE_URL` | Override the update manifest URL (local HTTP/HTTPS feed verification). |
| `AUDIOLINK_NSH_AUTO_QUIT_MS` | Non-interactive evidence hook: call the normal explicit quit path after N ms. |
| `AUDIOLINK_NSH_QUIT_AFTER_SELFTEST` | Quit via the normal explicit path after `AUDIOLINK_NSH_SELFTEST` loopback stops. |
| `AUDIOLINK_NSH_UPDATE_AUTOTEST` | `check` or `install`: run the same `nsh/updater` path as the Settings buttons at startup and log results to `core.log`. |
| `AUDIOLINK_NSH_AUTOSTART_AUTOTEST` | `read`, `on`, `off`: read/change the launch-at-login entry via `Application.launchAtLogin`/`setLaunchAtLogin`. |
| `AUDIOLINK_NSH_LOCALE` | Startup locale override (`en`, `zh-CN`, `system`) via the same `chooseLocale` path as Settings. |
| `AUDIOLINK_NSH_OPEN_SETTINGS` | Start on the Settings view (for non-interactive screenshots/UIA dumps). |

These hooks are for non-interactive evidence collection (especially under the
owner's no-mouse/keyboard automation rule); they are all disabled unless the
environment variable is set and write results through the same code paths as
the Settings UI.

## M2: Android embedded shell (`AndroidApp.tsx`)

The product Android app (`android/`) embeds NSH as `nsh.aar` + `NshView` and
loads `android/app/src/main/assets/nsh/bundle.nshc`, built from
`nsh/AndroidApp.tsx`. The TSX shell does **not** start a second engine: it
talks to the existing Kotlin `AudioLinkService`, low-latency AudioRecord /
AudioTrack, MediaProjection capture and update logic through the versioned
host channel (`nsh/src/host.ts` ↔ `android/app/src/main/kotlin/com/gotkicry/audiolink/shell/NshHostProtocol.kt`):

- `audiolink.v1.state` — full snapshot: service/playback counters, engine
  identity, peers/telemetry (including per-peer `jitterMaxMs` /
  `jitterPriority`: `latency` / `stability`; no global `settings` object),
  capture, sender, real LAN discovery, update state and host notice.
  `service.lowLatency` remains as a read-only AudioTrack performance-mode status.
- `audiolink.v1.command` — `service.start/stop`, `sender.connect/startSend/stopSend`,
  `capture.select` (off/microphone/systemLoopback), peer disconnect/mute/gain,
  `settings.setPeerJitterPriority` with `peerIdHex` and `priority:
  "latency" | "stability"` (live per-channel update + `SET_JITTER_POLICY` sync
  to the peer; persisted per peer fingerprint by
  `PeerJitterPolicyPreference`; legacy global `settings.setJitterPriority` and
  `settings.setLowLatency` are rejected as unknown), `update.check/download/install`,
  `discovery.refresh`. The former `shell.useLegacy` command was removed on
  2026-12-17 together with the legacy Compose UI; `host.shell: "nsh"` stays as
  a read-only v1 state field for wire compatibility.
- Envelopes always carry `api: 1`; errors/timeouts/version mismatch surface as
  explicit UI error states (`nsh/src/host.ts`, `AndroidApp.tsx`).
- `nsh.json` grants only `host: ["audiolink.*"]` (plus `windows: true` so the
  M1 desktop `App.tsx` still opens a `Window`).

Build/refresh the embedded bundle from the repository root:

```powershell
pwsh nsh/tools/build-android-bundle.ps1            # nsh check AndroidApp.tsx + build into android/app/src/main/assets/nsh
pwsh nsh/tools/build-android-bundle.ps1 -CheckOnly # type-check only
pwsh nsh/tools/nsh.ps1 check                       # desktop App.tsx + Rust bridge check
pwsh nsh/tools/nsh.ps1 test                        # App.test.tsx + AndroidApp.test.tsx + Rust unit tests
```

The bundled assets are committed so the Android Gradle build does not require
the NSH CLI; re-run the script after changing `AndroidApp.tsx`, `src/host.ts`
or `locales/app.yml` and commit the regenerated `assets/nsh/*` files.

Since 2026-12-17 NSH is the only Android UI: the legacy Compose UI,
`ShellPreference`, `BuildConfig.NSH_SHELL_DEFAULT` / `-PnshShellDefault` and
`shell.useLegacy` were removed. `MainActivity` always loads `NshView`; see
`docs/86-android-ui-redesign.md` for the first-screen redesign, apple-design
review, deletion list and verification evidence. See `docs/81` for the AAR
provenance (official v0.10.0 `nsh-embed-android.zip`, SHA-256 recorded in
`android/app/libs/README.md`), real-device evidence and the unverified list.

## What is real

- **Real Rust core:** `ext/audiolink-nsh-bridge` links `audiolink-engine`,
  `audiolink-audio` (WASAPI loopback capture + WASAPI render sink on Windows),
  `audiolink-net`, `audiolink-discovery`, `audiolink-identity`,
  `audiolink-proto`, and `audiolink-types` by path.
- **Real state in the UI:** local node name/fingerprint/LAN address, codec
  summary, connected peers and their session state/telemetry (RTT, loss,
  jitter, bitrate, buffer level, underruns, PLC/late drops, e2e latency),
  LAN-discovered hosts, capture/playout meters and last errors all come from
  the running engine. Missing readings render as `—` or an honest empty state;
  there is no mock device or metric data.
- **Real actions:** broadcasting is armed by default (`broadcastPaused` in
  `core/settings.json` defaults to `false`): a newly streaming peer gets
  `start_send` automatically without pressing Start; Pause broadcast persists
  `broadcastPaused=true` and calls `stop_send`, Resume persists `false`
  (paused state survives service restart and new connections stay paused until
  the user resumes); Connect/Disconnect on peers; Receive screen shows inbound streams played
  automatically through WASAPI output; Local loopback starts a real second
  engine peer in-process (`WASAPI loopback capture → Opus → QUIC → WASAPI
  render at 2% attenuation`) for single-machine verification.
- **Android scope in M1:** only the same core dependency graph is checked with
  `cargo check --target aarch64-linux-android`. Android product pages are not
  migrated in M1; `nsh package --target android` still builds the same TSX app
  with stubbed capture/playout (no WASAPI) and is not a product deliverable.

## Requirements

- NSH CLI 0.10.0 (`nsh --version` must print `nsh 0.10.0 (138a434)`).
  Installed on the test machine from the official release:
  <https://github.com/longbridge/nsh/releases/download/v0.10.0/nsh-windows-x86_64.zip>
- Rust >= 1.97 for the `ext/` nshm. The product workspace pins 1.96.1, so this
  directory has its own `rust-toolchain.toml` (1.99.1); the wrapper runs from
  `%TEMP%` and uses the installed default `stable` toolchain (1.99.0 on the test
  machine), which also satisfies >= 1.97 and has the Android targets.
- Android cross-check: Android SDK with `platforms;android-36` and
  build-tools, JDK 17, and an Android 8+ device/emulator. Cross-compiling
  `audiolink-engine` also needs the NDK clang tools on `PATH` and libclang for
  `quickjs-jit-sys` bindgen (M0/M1 used IDA 9.2's `libclang.dll`):

  ```powershell
  $env:ANDROID_NDK_HOME = $env:NDK_HOME
  $env:PATH = "$env:NDK_HOME\toolchains\llvm\prebuilt\windows-x86_64\bin;$env:PATH"
  $env:CC_aarch64_linux_android = "aarch64-linux-android26-clang.cmd"
  $env:LIBCLANG_PATH = "C:\Program Files\IDA Professional 9.2"  # or C:\Program Files\LLVM\bin
  ```

- **`rcgen` is pinned to `=0.14.10` in `ext/audiolink-nsh-bridge/Cargo.toml`**:
  the independent `ext/` workspace initially resolved `rcgen 0.14.12`, whose
  default self-signed key is P-384, while `audiolink-identity` requires P-256
  and rejects that key. Pinning to the product workspace's locked 0.14.10
  keeps identities compatible without changing the root workspace.

## Commands

Always run through the wrapper from the repository root:

```powershell
pwsh nsh/tools/nsh.ps1 check
pwsh nsh/tools/nsh.ps1 test
pwsh nsh/tools/nsh.ps1 run --target windows
pwsh nsh/tools/nsh.ps1 package --target windows
pwsh nsh/tools/package-windows.ps1            # 同上，并自动把用户级 Inno Setup 6 加入 PATH（产出 -setup.exe）
```

The wrapper only changes the working directory to `%TEMP%` before invoking
`nsh` with this directory as the app entry. This is required because the repo
root `.cargo/config.toml` sets `build.target = "x86_64-pc-windows-msvc"`:
Cargo then puts NSH's `describe` binary under `target/<triple>/`, while NSH
0.10.0 expects it directly under `target/`. Do **not** add the prototype to the
root Cargo workspace.

## Environment variables

All optional; defaults are safe for normal use.

| Variable | Purpose |
|---|---|
| `AUDIOLINK_NSH_DATA_DIR` | Identity data directory (default: NSH app data dir + `core`, fallback `%TEMP%\audiolink-nsh-data`). |
| `AUDIOLINK_NSH_NODE_NAME` | Local node display name (default: `AudioLink · <COMPUTERNAME>`). |
| `AUDIOLINK_NSH_LISTEN_PORT` | QUIC listen port (default `58290`; `0` = ephemeral). If the default port is busy (for example the installed Tauri desktop is running), the service falls back to an ephemeral port and shows a notice. |
| `AUDIOLINK_NSH_SELFTEST` | `loopback:<seconds>` (or `<seconds>`): after the engine starts, run the built-in loopback for that many seconds and stop it cleanly. Used for reproducible Windows runner evidence. |
| `AUDIOLINK_NSH_EVIDENCE` | Path of a JSONL file; one full core snapshot is appended roughly every 200 ms for evidence collection. |

Example reproducible real-audio run with the packaged exe:

```powershell
$env:AUDIOLINK_NSH_SELFTEST = "loopback:15"
$env:AUDIOLINK_NSH_EVIDENCE = "<repo>\target\evidence\nsh-m1\selftest-evidence.jsonl"
$env:AUDIOLINK_NSH_DATA_DIR = "<repo>\target\evidence\nsh-m1\selftest-data"
& "nsh\.nsh\out\AudioLink\AudioLink.exe"
```

## App identity

- Display name: `AudioLink`
- Application id: `com.gotkicry.audiolink.nsh` (deliberately different from the
  installed product `com.gotkicry.audiolink`, so it never overwrites it)
- Android: `targetSdk 36`, `minSdk 26`, `allowBackup false`
- Windows: `singleInstance true`, 1100×720 default window, 860×600 minimum

## Layout

```text
nsh/
  App.tsx                    desktop TSX console (real-core broadcast + receive screens, M1)
  App.test.tsx               headless tests (desktop + compact phone) + Rust unit tests
  AndroidApp.tsx             M2 embedded Android TSX shell (NshView + host channel, real Service state)
  AndroidApp.test.tsx        headless host-mock tests for AndroidApp.tsx
  src/host.ts                typed Android host bridge client (protocol v1)
  nsh.json                   NSH app metadata, window + Android settings, capabilities (host/windows/application/openUrl), dataDir/logDir, updater
  assets/icon.png|tray.svg   app icon (exe/installer) and 32x32 tray template icon
  theme.json                 color/radius/font tokens (light + dark)
  locales/app.yml            zh-CN + en translations (rust-i18n format)
  src/design.ts              semantic type scale (macOS / iOS HIG sizes)
  src/format.ts              pure formatting of real readings (missing → —)
  src/windowState.ts         main-window placement parsing + display fitting (M3)
  src/ui/SignalRibbon.tsx    signature canvas element driven by real stream/level
  ext/audiolink-nsh-bridge/  nshm crate: engine service, typed snapshots, meters, settings, logs
    src/model.rs             JsObject snapshots exported to TSX (core + settings/logs/shutdown)
    src/meter.rs             atomic capture/playout meters + instrumented wrappers
    src/service.rs           background engine service, commands, discovery, loopback, explicit shutdown
    src/settings.rs          NSH settings (own data dir), identity snapshot, update feed URL
    src/rollog.rs            rolling core.log, log info/export, open log dir
    src/paths.rs             NSH data/log/export directory resolution
    src/maintenance.rs       startup cleanup of stale `.nsh-updater-old-*` backups
    src/lib.rs               Bridge/Core module exports + Ed25519 manifest verification tests
  tools/nsh.ps1              wrapper that works around repo Cargo config
  tools/package-windows.ps1  Windows package helper (adds per-user Inno Setup 6 to PATH)
  tools/build-android-bundle.ps1  build AndroidApp.tsx into android/app/src/main/assets/nsh
  tools/contrast.mjs         WCAG contrast computation for theme tokens
```

## Screenshots and evidence

Raw evidence is kept under the ignored `target/evidence/nsh-m1/` directory;
see `docs/80-nsh-migration-m1.md` for exact paths and numbers. M0 evidence
remains under `target/evidence/nsh-m0/`.
