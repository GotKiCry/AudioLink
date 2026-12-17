# android/app/libs

## `nsh.aar` (M2)

- Project: Native Shell / NSH, version `0.10.0` (`nsh 0.10.0 (138a434)`), Apache-2.0.
- Source release: <https://github.com/longbridge/nsh/releases/download/v0.10.0/nsh-embed-android.zip>
  - archive size: 168,085,059 B
  - archive SHA-256: `d9d15c5fa2893718b47f308d44467ffa748c3b20a48a2e730219576ea9372db8`
- File: `nsh.aar` extracted from `nsh-embed-android/nsh.aar` (release variant only; `nsh-dev.aar` is not shipped).
  - size: 81,543,765 B
  - SHA-256: `9fc0b6373dbbbbeab8941216e7a612663763fe2611647b791c57dc67acd41af7`
- Contents: `classes.jar`, `AndroidManifest.xml` (`minSdk 26`, `INTERNET`, `ACCESS_NETWORK_STATE`), `proguard.txt`, and `libnsh.so` for `arm64-v8a`, `armeabi-v7a`, `x86_64`.
- Dependency: `implementation(files("libs/nsh.aar"))` in `android/app/build.gradle.kts` (release AAR used for debug and release builds; no `nsh-dev` connection).
- **Compliance note (M5, 2026-12-17)**: NSH is Apache-2.0. `docs/compliance/nsh-aar-components.md` + `nsh-aar-components.json` now list the verified `nsh.aar` / `libnsh.so` runtime components (QuickJS/JIT、wgpu/naga、taffy、skrifa、resvg、brotli、html5ever、syntect、ropey、imara-diff、vte、zstd、rustls、tokio 等 604 个可达 package) and non-Cargo assets (KaTeX OFL-1.1 fonts、emoji MIT/Unicode-3.0 data); `tools/license-audit.ps1` merges `nsh/ext` metadata and appends this section to `docs/compliance/` and `android/app/src/main/assets/THIRD-PARTY-NOTICES.md`. Details/evidence in `docs/84-nsh-migration-m5.md`.
