# AGENTS.md — android(Android 端)

> **状态（2026-12-17，Android UI 重设计）：NSH 是 Android 唯一 UI。** 旧 Compose UI 与回退机制（`android/.../ui/`、`ShellPreference`、`BuildConfig.NSH_SHELL_DEFAULT`、`-PnshShellDefault`、`shell.useLegacy`）已删除；`MainActivity` 始终加载 `nsh/AndroidApp.tsx` 经 `nsh.aar` + `NshView` 嵌入的 bundle。Kotlin `AudioLinkService`/四类 FGS/低延迟音频/MediaProjection/UniFFI/自更新是产品核心，M4 结论保持 UniFFI/JNA（`docs/83`），**不得删除**；低延迟热切换行为与文案见 `docs/85`，Android 界面重设计与删除清单见 `docs/86-android-ui-redesign.md`。

Kotlin 宿主 + 前台服务承载收发,Rust 内核经 UniFFI(JNA)接入；UI 为 NSH 嵌入（`nsh.aar` + `NshView`），通过 host v1 通道读写现有 Service。单模块 `:app`,包名 `com.gotkicry.audiolink`。仓库级约定见根 `AGENTS.md`。

## 布局地图

| 路径 | 是什么 |
|---|---|
| `app/src/main/kotlin/com/gotkicry/audiolink/AudioLinkApp.kt` | Application(刻意不承载业务状态)→ `MainActivity.kt` |
| `…/MainActivity.kt` | 始终加载 NSH `NshView`；保持透明系统栏、通知/麦克风权限 launcher 与 MediaProjection 入口 |
| `…/shell/` | M2 host 通道：`NshHostProtocol.kt`(纯协议 v1，无 `shell.useLegacy`)、`NshHostBridge.kt`(Service/权限/更新/发现) |
| `app/src/main/assets/nsh/` | NSH 嵌入 bundle(由 `nsh/tools/build-android-bundle.ps1` 从 `nsh/AndroidApp.tsx` 生成，入库；勿手改) |
| `app/libs/nsh.aar` | 官方 v0.10.0 NSH 嵌入运行时(AAR 来源/校验见 `app/libs/README.md`) |
| `…/service/AudioLinkService.kt` | 核心前台服务(FGS: mediaPlayback\|connectedDevice\|microphone\|mediaProjection) |
| `…/audio/` | 播放:`LowLatencyPlayer`(AudioTrack 低延迟)、`PlayoutLoop`、`PcmRingBuffer`、`FfiPcmFeed` |
| `…/capture/` | 采集:麦克风 / `SystemLoopbackCaptureSource`(MediaProjection)/ 状态机 |
| `…/service/` | `EngineLifecycle`、`LanDiscovery`、UI 状态映射(`PeerUiState` 等) |
| `…/diagnostics/` | `ProtocolSelfTest`(协议自检)+ 时序探针(`IntervalRing`/`EventRing`/`ProbeHub`,见下「诊断探针」) |
| `…/update/` | 应用内更新(GitHub Releases,FileProvider 安装) |
| `app/src/main/jniLibs/{arm64-v8a,armeabi-v7a}/` | `libaudiolink_ffi.so`(JNA 加载) |
| `app/src/test/` | 纯 JVM 单测(JUnit4；2026-12-17 删除旧 UI 测试后 29 个测试类 / 248 项) |
| `app/build.gradle.kts` | SDK/ABI/签名/版本;UniFFI 绑定挂为 source set |
| `core/crates/audiolink-ffi/bindings/` | Kotlin 绑定(入库交付物)+ README(再生成纪律) |
| `android/scripts/build-rust.ps1` | Rust .so 交叉编译脚本 |
| `docs/61-android-self-update.md` | 应用内更新设计 |

## 命令(仓库根执行)

```powershell
pwsh android/scripts/build-rust.ps1 [-Abi arm64-v8a] [-Debug]  # 交叉编译 .so,默认 release 双 ABI
pwsh tools/gradlew.ps1 assembleDebug      # 务必走包装(自动 JDK 17+/ANDROID_HOME)
pwsh tools/gradlew.ps1 testDebugUnitTest  # JVM 单测（含 shell/NshHostProtocolTest）
pwsh tools/gradlew.ps1 lint
# M2 NSH 嵌入：改 nsh/AndroidApp.tsx/host/ locales 后必须先重建 bundle（NSH 是唯一 UI，无旧界面回退开关）
pwsh nsh/tools/build-android-bundle.ps1
pwsh nsh/tools/nsh.ps1 check
pwsh nsh/tools/nsh.ps1 test
pwsh tools/check-version.ps1              # versionName 与根 Cargo.toml 一致
pwsh core/crates/audiolink-ffi/bindings/check-so-symbols.ps1  # FFI 四环自检
```

## 诊断探针(时序取证)

排查「诊断面板计数器全绿、声音却断断续续」这类问题的取证通道:**常开内存环**(record 路径稳态零分配、不打日志,统计只在快照时算),事后由 PC 侧 Agent 拉取分析。

- 快照:`adb shell dumpsys activity service com.gotkicry.audiolink/.service.AudioLinkService`
  (`AudioLinkService.dump` 输出 ProbeHub.report + PlaybackUiState 关键字段 + FFI `telemetry()` 摘要)
- 心跳:`adb logcat -d -s AudioLink:I`(引擎运行中每 5 s 一行 ProbeHub.oneLine)
- 埋点地图:`FfiPcmFeed.feedPcm`(内核→播放环供给节拍)、`CapturePump.pumpOnce`(设备读节拍)、
  `CapturePcmPull.readPcm`(内核拉采集节拍,空返回记事件)、`PcmRingBuffer`(overflow/供给欠载)、
  `PlaybackCounters.recordSilence`(欠载补静音)、`LowLatencyPlayer` 播放循环(AudioTrack 欠载正增量)
  —— 全部汇入 `AudioLinkService.probeHub`。
- 改埋点时守同一纪律:热路径只写预分配数组/原子量,不许分配、不许打日志;间隙阈值等新口径进 `diagnostics/` 的纯 Kotlin 类并补 JVM 单测。

## 硬约束与坑

- **改完 Rust 必须重新生成 UniFFI 绑定**(checksum 连注释变化都变);绑定由 Rust 侧 `kotlin_guard.rs` 测试守护,再生成方法见 `bindings/README.md`。
- 进 APK 的 .so 必须 **release profile**;打 APK 前防 `merged_native_libs/` 缓存旧 .so;`-Debug` 产物 ~94MB 不可发布。
- `targetSdk` 锁 **36**(ADR-009),`minSdk` 26;ABI 仅 arm64-v8a + armeabi-v7a,分 ABI 出包(FR-40)。
- JNA 必须 `jna:5.19.1@aar`(只有它带 `libjnidispatch.so`);不引 okhttp/ExoPlayer。
- R8 必须 keep JNA 与 `com.gotkicry.audiolink.core.**`(否则 release 启动 UnsatisfiedLinkError)。
- 签名:`keystore.properties` 不入库;debug/release 共用同一签名与包名;Manifest 不声明 usesCleartextTraffic、不开机自启。
- JDK 路径禁写进 `android/gradle.properties`;`sdk.dir` 走不入库的 `local.properties`;Gradle 9 无任务级 `exec {}`,用注入的 `ExecOperations`。
- **M2 NSH 嵌入纪律**：NSH 壳只经 host 通道（`audiolink.v1.state`/`audiolink.v1.command`，见 `docs/81-nsh-migration-m2.md` §4）读写现有 Service；**不许在 TSX 里另起第二套 Engine 或替代 AudioRecord/AudioTrack/MediaProjection**。协议改动必须同步 `NshHostProtocol.kt`、`nsh/src/host.ts`、文档与 JVM/headless 测试并递增 `API_VERSION`。`nsh.aar` 是官方 0.10.0 产物（sha256 见 `app/libs/README.md`），不要随手替换；`assets/nsh/*` 是生成物，只通过 `nsh/tools/build-android-bundle.ps1` 更新。旧 Compose UI 已删除（见 `docs/86`），不要再引入第二套 UI 或回退/切换机制；首屏必须保持连接入口与主操作无需滚动可见（`nsh/AndroidApp.test.tsx` 布局断言守护）。
- **不得对 suspend FFI 调用使用 `withTimeout`/`withTimeoutOrNull`(尤其 `connect()`)。** 依据:UniFFI 当前生成的 `uniffiRustCallAsync`(`core/crates/audiolink-ffi/bindings/kotlin/com/gotkicry/audiolink/core/audiolink_ffi.kt` 的 `uniffiRustCallAsync`)没有 `invokeOnCancellation`,`ffi_audiolink_ffi_rust_future_cancel_*` 导出存在却零调用 —— 协程取消只 `freeFunc` 掉 Kotlin 侧句柄,Rust future 照跑。后果是「UI 先报超时 → 内核稍后真连上 → 设备卡片自己冒出来」的状态错位,比不兜底更糟。超时统一由内核 `connect_timeout` 负责(失败形态 `code=1008`,`context` 以 `connect timeout (<N>ms): ` 固定前缀开头,靠前缀分档、**不许** `contains("timed out")` 模糊匹配),UI 侧只做文案分档与解禁。用户手快点两次会打出并发 connect,所以 `connectAttempt` 代次必须做 —— `engineLifecycle.generation` 只在引擎启停时变,判不出同一引擎内的新旧。将来真需要「用户主动取消连接」时,先评估升级 uniffi 版本验证,不要 fork、不要改生成物(`kotlin_guard.rs` 是只读护栏,不是改写器)。

## 风格

- `kotlin.code.style=official`;无 ktlint/detekt,静态检查靠 Android Lint + cargo 门禁。
- 中文注释记「为什么」与踩坑日期;单点声明(ABI 只在 splits.abi、签名一次、版本号单一来源)。
- Android 改动门禁 = 根门禁全套(见根 `AGENTS.md`)+ `build-rust.ps1` + `assembleDebug`。
