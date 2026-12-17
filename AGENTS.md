# AGENTS.md — AudioLink(仓库根)

局域网实时音频分发:Windows ⇄ Android 互推音频,QUIC + Opus,组内同步 ±10 ms。
本文件是**导航图**:先按这里定位,细节去指向的文件读,不要全仓库乱翻。

## 布局地图

| 路径 | 是什么 |
|---|---|
| `Cargo.toml` | Rust workspace 根(成员 = `core/crates/*` + `desktop/src-tauri`),版本单一来源 |
| `core/` | Rust 内核 crate 集合 → 内部导航见 `core/AGENTS.md` |
| `core/crates/audiolink-types` | 协议常量/枚举/错误码(零依赖) |
| `core/crates/audiolink-proto` | ALP/2 编解码(L1 严格解码)+ golden vectors |
| `core/crates/audiolink-audio` | 采集/播放、重采样、Opus、抖动缓冲、混音 |
| `core/crates/audiolink-net` | quinn QUIC、FEC/NACK、时钟同步 |
| `core/crates/audiolink-discovery` | mDNS + UDP 广播兜底 |
| `core/crates/audiolink-identity` | 自签证书、节点身份 |
| `core/crates/audiolink-engine` | 编排层:引擎/会话/同步组/遥测/事件总线 |
| `core/crates/audiolink-ffi` | UniFFI 导出供 Android(`bindgen` feature = 绑定生成器) |
| `core/crates/audiolink-tools` | 开发 bins:`alp2-dump`、`latency-probe`、`self-loop`、`soak-runner` |
| `nsh/` | **当前跨平台外壳**：Native Shell（NSH 0.10.0）工程（独立 Cargo workspace + 1.99.1 工具链，不在根 members 内）：`App.tsx`/`src/`/`theme.json`/`locales/`、`ext/audiolink-nsh-bridge`（Rust nshm 桥接真实 core）、`AndroidApp.tsx` + `android/app/src/main/assets/nsh`（Android 嵌入 bundle）、`tools/`（`nsh.ps1`/`package-windows.ps1`/`build-android-bundle.ps1`）；Apple 风格设计基线见 `docs/79` §6、`docs/86`（Android 重设计）与 `nsh/theme.json` |
| `desktop/` | **legacy / 过渡态**（旧 Tauri 2 + React 桌面壳，Fluent 2 外观，保留为回退与历史数据；不再新增功能）→ 见 `desktop/AGENTS.md` |
| `android/` | **Android 宿主 + NSH 唯一 UI**（Kotlin Service/音频/UniFFI/自更新 + `NshView`；旧 Compose UI 与回退开关已删除，见 `docs/86`）→ 见 `android/AGENTS.md` |
| `tools/` | PowerShell 运维脚本(gradlew 包装、版本校验、打包、许可审计)→ 脚本清单见 `tools/AGENTS.md` |
| `docs/` | 契约文档体系,`00-overview.md` 是文档地图 → 写作约定见 `docs/AGENTS.md` |

依赖方向单向:`types → proto → audio/net/discovery/identity → engine → ffi → {desktop, android}`;`audio`/`net` 互不依赖。`nsh/ext/audiolink-nsh-bridge` 以 path 依赖 `core/crates/*`（不改根 workspace/Cargo.lock）；`nsh/` 外部壳当前替代 `desktop/` 发布，Android 保留 `android/` Kotlin 宿主 + `nsh.aar` 嵌入 NSH UI（NSH 是 Android 唯一 UI，旧 Compose 已删除；M4 结论保持 UniFFI/JNA，见 `docs/83`、`docs/84`、`docs/86`）。

## 动手前

1. 按序读契约:`docs/00-overview.md` → `docs/01-requirements.md`(FR 编号即契约)→ `docs/02-architecture.md` → `docs/03-protocol.md`;协作约定见 `CONTRIBUTING.md`。
2. 跨端契约(协议/视图形状/FFI 面)改动必须三端齐动 + 同步 golden vectors。

## 门禁(仓库根,提交前全绿)

```powershell
cargo fmt --all --check        # 非可选
cargo clippy --workspace --exclude audiolink-desktop --all-targets --all-features -- -D warnings
cargo nextest run --workspace --exclude audiolink-desktop --lib --tests
cargo clippy -p audiolink-desktop --all-targets --all-features -- -D warnings
cargo test -p audiolink-desktop
cd desktop; pnpm build
```

别名(`.cargo/config.toml`):`cargo xt` = nextest,`cargo lint` = clippy。发布前加跑 `pwsh tools/check-version.ps1`。

NSH 外壳改动额外跑（在仓库根经 wrapper，从仓库外 `%TEMP%` 调 NSH）：

```powershell
pwsh nsh/tools/nsh.ps1 check
pwsh nsh/tools/nsh.ps1 test
pwsh nsh/tools/package-windows.ps1   # 改 Windows 打包/安装器/更新器时；记录耗时与产物
```

## 红线(违反即返工)

- 不引需要 CMake/NASM/Perl 的依赖;rustls 强制 ring 后端(不开默认 features、不开 `quinn/rustls-aws-lc-rs`)。
- workspace lints 已 deny `unwrap_used`/`expect_used`/`panic`/`unsafe_code`;必需时局部 `allow` 并注明理由。
- Android `targetSdk` 锁 36(ADR-009),`minSdk` 26;ABI 仅 arm64-v8a + armeabi-v7a。
- 行尾一律 LF(仅 `*.bat/*.cmd/*.ps1` 用 CRLF);提交信息用 Conventional Commits。
- wire 载荷是冻结 schema(postcard 严格解码,尾随字节即非法):`StreamStats` 等不许追加字段;进程内可见计数走 `Engine` 独立出口(先例 `depth_drops`,见 `core/crates/audiolink-engine/src/telemetry.rs`)。

## 环境速记(Windows)

- Gradle 一律走 `pwsh tools/gradlew.ps1 <task>`(自动处理 JDK/ANDROID_HOME);JDK 路径禁写进 `android/gradle.properties`。
- 设 `GRADLE_USER_HOME=C:\_Project\AudioLink\.gradle-home` 隔离全局凭证。
- cargo 产物在根 `target/`;Android .so 输出到 `android/app/src/main/jniLibs/`(`target-android/` 是遗留)。
- NSH 0.10.0 在 `%LOCALAPPDATA%\nsh`（`nsh/tools/nsh.ps1` 自动定位）；`nsh/rust-toolchain.toml` 固定 1.99.1，根工具链 1.96.1 不动；`nsh/ext/audiolink-nsh-bridge` 独立 `Cargo.lock` 固定 `rcgen = "=0.14.10"`。
- CI 只有 `.github/workflows/release.yml`;README/docs/CONTRIBUTING 中其他工作流描述(如 core-light、ci.yml)已过时（NSH check/test 的 CI 建议见 `docs/84`）。
