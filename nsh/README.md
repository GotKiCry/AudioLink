# AudioLink NSH (M0 prototype + M1 real core + M2 Android embedded shell)

This directory is the standalone **Native Shell (NSH)** app for the AudioLink
UI migration. It sits outside the root Cargo workspace so the existing product
gates, `desktop/`, `android/`, and `core/` stay untouched.

- M0 feasibility report: [`docs/79-nsh-migration-m0.md`](../docs/79-nsh-migration-m0.md)
- M1 real-core report and Go/No-Go decision: [`docs/80-nsh-migration-m1.md`](../docs/80-nsh-migration-m1.md)
- M2 Android NshView embedding + host channel report: [`docs/81-nsh-migration-m2.md`](../docs/81-nsh-migration-m2.md)

## M2: Android embedded shell (`AndroidApp.tsx`)

The product Android app (`android/`) embeds NSH as `nsh.aar` + `NshView` and
loads `android/app/src/main/assets/nsh/bundle.nshc`, built from
`nsh/AndroidApp.tsx`. The TSX shell does **not** start a second engine: it
talks to the existing Kotlin `AudioLinkService`, low-latency AudioRecord /
AudioTrack, MediaProjection capture and update logic through the versioned
host channel (`nsh/src/host.ts` ↔ `android/app/src/main/kotlin/com/gotkicry/audiolink/shell/NshHostProtocol.kt`):

- `audiolink.v1.state` — full snapshot: service/playback counters, engine
  identity, peers/telemetry, capture, sender, real LAN discovery, low-latency
  preference, update state and host notice.
- `audiolink.v1.command` — `service.start/stop`, `sender.connect/startSend/stopSend`,
  `capture.select` (off/microphone/systemLoopback), peer disconnect/mute/gain,
  `settings.setLowLatency`, `update.check/download/install`, `discovery.refresh`,
  `shell.useLegacy`.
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

The M2 feature flag lives in Android: `BuildConfig.NSH_SHELL_DEFAULT`
(default `true`; override with `-PnshShellDefault=false`) and the persisted
`ShellPreference` switch between the NSH shell and the classic Compose UI
(both directions available in their settings pages). See `docs/81` for the
AAR provenance (official v0.10.0 `nsh-embed-android.zip`, SHA-256 recorded in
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
- **Real actions:** Start/Pause broadcast arms real `start_send`/`stop_send`
  for connected peers (the capture pipeline starts only when a stream starts);
  Connect/Disconnect on peers; Receive screen shows inbound streams played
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
& "nsh\.nsh\out\AudioLink NSH\AudioLink NSH.exe"
```

## App identity

- Display name: `AudioLink NSH`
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
  nsh.json                   NSH app metadata, window + Android settings, capabilities (host/windows)
  theme.json                 color/radius/font tokens (light + dark)
  locales/app.yml            zh-CN + en translations (rust-i18n format)
  src/design.ts              semantic type scale (macOS / iOS HIG sizes)
  src/format.ts              pure formatting of real readings (missing → —)
  src/ui/SignalRibbon.tsx    signature canvas element driven by real stream/level
  ext/audiolink-nsh-bridge/  nshm crate: engine service, typed snapshots, meters
    src/model.rs             JsObject snapshots exported to TSX
    src/meter.rs             atomic capture/playout meters + instrumented wrappers
    src/service.rs           background engine service, commands, discovery, loopback
    src/lib.rs               Bridge/Core module exports
  tools/nsh.ps1              wrapper that works around repo Cargo config
  tools/build-android-bundle.ps1  build AndroidApp.tsx into android/app/src/main/assets/nsh
  tools/contrast.mjs         WCAG contrast computation for theme tokens
```

## Screenshots and evidence

Raw evidence is kept under the ignored `target/evidence/nsh-m1/` directory;
see `docs/80-nsh-migration-m1.md` for exact paths and numbers. M0 evidence
remains under `target/evidence/nsh-m0/`.
