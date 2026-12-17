# AudioLink NSH M0 prototype

This directory is the standalone **Native Shell (NSH) M0 prototype** for the
AudioLink UI redesign. It is intentionally outside the root Cargo workspace so
the existing product gates, `desktop/`, `android/`, and `core/` are untouched.

See [`docs/79-nsh-migration-m0.md`](../docs/79-nsh-migration-m0.md) for the
feasibility report, architecture proposal, design baseline, and unverified list.

## What is real and what is mock

- **Real:** NSH 0.10.0 project config, theme tokens, TSX UI, headless test suite,
  i18n catalog (`locales/app.yml`), and an `ext/` nshm crate
  (`audiolink-nsh-bridge`) that links the existing `core/crates/audiolink-types`
  crate and reads real ALP/2 protocol constants into the UI footer.
- **Mock:** broadcast/receive state, connected device list, and all health
  numbers (RTT, loss, buffer, underruns). The AudioLink audio/network engine is
  **not** connected in M0. The UI marks this as `原型 · 模拟数据`.

## Requirements

- NSH CLI 0.10.0 (`nsh --version` should print `nsh 0.10.0 (138a434)`).
  Installed on the test machine from the official release:
  <https://github.com/longbridge/nsh/releases/download/v0.10.0/nsh-windows-x86_64.zip>
- Rust >= 1.97 for the `ext/` nshm. The product workspace pins 1.96.1, so this
  directory has its own `rust-toolchain.toml` (1.99.1); the wrapper runs from
  `%TEMP%` and uses the installed default `stable` toolchain (1.99.0 on the
  test machine), which also satisfies >= 1.97 and has the Android targets.
- Android packaging: Android SDK with `platforms;android-36` and build-tools,
  JDK 17, and an Android 8+ device/emulator. Building the mixed Rust runner
  (`libnsh.so`) on Windows also needs LLVM/libclang (`LIBCLANG_PATH` pointing at
  the directory with `libclang.dll`, ideally `C:\Program Files\LLVM\bin`) and
  the NDK LLVM tools on `PATH` (`ANDROID_NDK_HOME` set); without libclang,
  `quickjs-jit-sys` bindgen fails and NSH falls back to the prebuilt runtime.

## Commands

Always run through the wrapper from the repository root:

```powershell
pwsh nsh/tools/nsh.ps1 check
pwsh nsh/tools/nsh.ps1 test
pwsh nsh/tools/nsh.ps1 run
pwsh nsh/tools/nsh.ps1 package --target windows
pwsh nsh/tools/nsh.ps1 package --target android --abi arm64-v8a --run
```

For Android Rust builds on this machine the shell also needs:

```powershell
$env:ANDROID_NDK_HOME = $env:NDK_HOME
$env:PATH = "$env:NDK_HOME\toolchains\llvm\prebuilt\windows-x86_64\bin;$env:PATH"
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"  # the test machine used IDA 9.2's libclang.dll
```

`package` output goes to `nsh/.nsh/out/` (the wrapper injects `--out`), even
though `nsh` itself runs from `%TEMP%`.

The wrapper only changes the working directory to `%TEMP%` before invoking
`nsh` with this directory as the app entry. This is required because the repo
root `.cargo/config.toml` sets `build.target = "x86_64-pc-windows-msvc"`:
Cargo then puts NSH's `describe` binary under `target/<triple>/`, while NSH
0.10.0 expects it directly under `target/describe/`. Keeping the product
config untouched was a hard M0 constraint. Do **not** add the prototype to the
root Cargo workspace.

Equivalent manual invocation from outside the repo:

```powershell
Set-Location $env:TEMP
& "$env:LOCALAPPDATA\nsh\bin\nsh.exe" check "<repo>\nsh"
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
  App.tsx                    main TSX entry (broadcast + receive screens)
  App.test.tsx               headless tests (desktop + compact phone)
  nsh.json                   NSH app metadata, window + Android settings
  theme.json                 color/radius/font tokens (light + dark)
  locales/app.yml            zh-CN + en translations (rust-i18n format)
  src/design.ts              semantic type scale (macOS / iOS HIG sizes)
  src/ui/SignalRibbon.tsx    signature canvas element (mock level band)
  ext/audiolink-nsh-bridge/  nshm crate reusing core/crates/audiolink-types
  tools/nsh.ps1              wrapper that works around repo Cargo config
  tools/contrast.mjs         WCAG contrast computation for theme tokens
```

## Screenshots and evidence

Raw evidence is kept under the repo's ignored
`target/evidence/nsh-m0/` directory (see the M0 document for exact paths and
numbers).
