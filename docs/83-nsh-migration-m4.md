# 83 · Native Shell（NSH）迁移 M4：Android 引擎进程内化评估

> 日期：2026-12-17　|　状态：M4 完成（评估 + 探针/基准，不切换生产路径）；M5 已按本结论收口（保持 UniFFI/JNA，见 `docs/84-nsh-migration-m5.md`）　|　范围：新增本文、更新 `nsh/README.md` 索引与 `docs/81` 的 M2 更正块；不改 `core/`、`android/` 源码、`desktop/`、根 Cargo/toolchain/config 与 CI
> 关联：M0 [`79-nsh-migration-m0.md`](79-nsh-migration-m0.md)、M1 [`80-nsh-migration-m1.md`](80-nsh-migration-m1.md)、M2 [`81-nsh-migration-m2.md`](81-nsh-migration-m2.md)、M3 [`82-nsh-migration-m3.md`](82-nsh-migration-m3.md)；原始探针/基准与日志在 `target/evidence/nsh-m4/`（按 `docs/AGENTS.md` 不入库）

## 0. 结论摘要

- **推荐：保持现有 UniFFI/JNA 边界（Android 引擎不改为 NSH nshm 直连），M4 判为 no-go（针对“切换”）/ go（针对“维持现状 + 有触发条件的局部优化”）。** 现阶段没有证据表明 nshm 直连能消除 Android 的实时音频跨语言边界或显著改善延迟/体积/维护成本；反而会引入自定义 NSH AAR 构建、绑定重写与双路径维护。
- **关键发现 1：官方 `nsh.aar` + `NshView` 嵌入路径不支持应用自带 Rust nshm。** NSH 0.10.0 文档明确：`NshView`（`nsh.aar`）运行 TSX bundle / 已签名 package，Rust 应用在 Android 上以 `nsh package --target android` 产出的独立 APK 发布。对本仓库 `android/app/libs/nsh.aar` 的实测核对：`NshView` 公开方法中虽有 `runRustApp(String)`，但它调用 `Native.runRust`，而 AAR 的 `libnsh.so` 导出的 92 个 `Java_com_longbridge_nsh_Native_*` 符号里**没有 `runRust`**，也没有 `nsh_app_ui_sets` / `nsh_app_root` / `nsh_app_components`（`target/evidence/nsh-m4/aar-inspect.txt`）。AAR 官方构建 `cargo xtask android-embed` 只编译 `nsh-platform-android` 默认 features，没有挂接应用 crate/nshm 的入口；若坚持 nshm 进嵌入运行时，只能自建/魔改 NSH 源码生成自定义 `libnsh.so`/AAR（NSH standalone 混合应用通过生成 wrapper crate 链接 `nsh-platform-android` + 应用 crate 实现），属于非官方、需长期跟上游同步维护的路径，本次未构建验证。
- **关键发现 2：nshm 直连并不能去掉音频实时路径的跨语言边界。** Android 的 `AudioRecord`/`AudioTrack`/MediaProjection 与四类前台服务仍在 Kotlin；即使把 `audiolink-engine` 编进自定义 AAR 的 `libnsh.so`，Rust 播放/采集线程仍需通过 JNI 回调 Kotlin 的 `FfiPcmFeed`/`PcmPull`（或重写 Android 音频 I/O 到 Rust AAudio，这是另一项大工程）。nshm 直连能省掉的只是 Kotlin/TSX 到 Rust 的控制/遥测调用所经过的 UniFFI/JNA 层；而当前 UI 状态轮询是 500 ms 一次的 host JSON（样例快照约 2.1 KB，约 4.2 KB/s），不在音频路径上。
- **关键发现 3：实测规模与边界开销都不支持重写。**
  - 现有 debug APK（arm64-v8a）**73,006,975 B**：其中 `libnsh.so` **53,707,160 B**（73.6%，AAR 内带符号版本 84,141,400 B，AGP 打包后已剥离符号表）、`libaudiolink_ffi.so` 5,171,648 B、`libjnidispatch.so` 165,992 B、`assets/nsh/*` 323,237 B。`nsh.aar` 81,543,765 B（SHA-256 `9fc0b637…41af7`）。
  - 用真实 core 与 `nsh-core 0.10.0` 编出的 `aarch64-linux-android` nshm cdylib 探针：**4,103,504 B（3.91 MiB）**，冷构建 **137,083 ms（2m17s，198 个 crate 编译）**，改一处源码增量 18,129 ms；比当前 FFI 库 `libaudiolink_ffi.so` 5,171,648 B（4.93 MiB）+ `libjnidispatch.so` 0.16 MiB 还略小，说明 nshm 不是体积问题，但**自定义 AAR 的 `libnsh.so` 增量（与 NSH 运行时重叠后的净值）未实测**。
  - Windows 11/JDK 17/JNA 5.19.1 的 JNA 微基准（代理，非 Android 真机实测）：JNA 标量调用均值 **307.7 ns**（Rust 直接调用基线 0.88 ns，JNA 边界约 +307 ns）；3840 B / 7680 B 的 `byte[]` JNA 参数映射均值 **1.57 µs / 2.20 µs**；**从 Rust 原生线程回调 Java 的 JNA callback 均值约 36.4 µs/次**，且 5 次回调产生 5 个新 Java 线程 id/名称（`Thread-2000…2004`）——JNA 在原生线程回调时按次 attach/detach Java 线程；模拟 `FfiPcmFeed` 完整回调（拷贝 + `ByteBuffer` 解码 + ring 写入）10 ms 帧均值 **36.6 µs**、20 ms 帧 36.3 µs。对应 10 ms 帧预算约 0.37% 单核 CPU、36 µs 延迟开销；Rust 侧 `pcm_bytes` 0.76 µs/10 ms，Kotlin 侧解码+ring 纯 JVM 约 0.12 µs/10 ms。**这是当前边界最大的一项开销，但占比仍小；Android 真机是否同样按次 attach 未直接测量（列入未验）**。
  - 在当前 UniFFI 路径内可做的低风险替代优化（见 §8）：若真机 profiling 证实 native-thread JNA attach 代价明显，优先做“保留现有 cdylib + 局部 JNI/回调优化”而非整体改 nshm；另外可减少 PCM 每帧分配/拷贝、把 host 轮询改为事件/差量推送、保留 AAR 瘦身方向。
- **对 M5 的影响：保持 UniFFI 后 M5 可安全下线旧 Compose UI 与 `desktop/`，无需改 `AudioLinkService`/音频/FFI 契约；M5 可顺带补齐 NSH AAR 许可合规、release/R8 与 AAR 瘦身评估；并按 Owner 2026-12-17 追加要求移除 PC NSH 壳对旧配置/身份的兼容与导入逻辑。**
- **Owner 2026-12-17 追加口径：NSH 不需要兼容旧配置（旧 Tauri 配置/身份）。** 后续 PC NSH 壳要移除兼容旧配置的文案、设置入口与只读兼容/身份导入逻辑；NSH 仅使用自己的新配置目录与身份流程。本条为后续 M5/PC 壳改动约束；后续提交已按此移除（见 `docs/82-nsh-migration-m3.md` 顶部 2026-12-17 补充块与 §10 第 5 项），M4 探测/基准代码未受影响。

## 1. 问题与范围

M4 对应 `docs/79-nsh-migration-m0.md` §5.3 的可选评估项：评估是否应把 Android 的 `audiolink-engine` 从当前 UniFFI/JNA 边界改为 NSH nshm 直接链接（或 hybrid/JNI 路径），保留 Kotlin 音频 I/O 与 Service；还是保持现有 UniFFI 路径。本任务只做评估、可复现探针/基准和文档，**不切换生产路径**。

需要回答的三个问题：

1. NSH 0.10.0 嵌入形态（`nsh.aar` + `NshView`）是否支持应用自带 Rust nshm？若官方嵌入路径无法直接链接，替代方案（自定义 AAR、独立 JNI cdylib、保持 UniFFI）各是什么代价？
2. 当前 UniFFI/JNA vs nshm 直连 vs JNI/hybrid 的收益/成本：调用边界与 PCM 搬运开销、产物/构建/启动/内存、线程/生命周期/维护/风险。
3. 明确建议、触发条件、替代优化，以及对 M5 的影响。

## 2. 实测环境与复现

| 项 | 实测值 / 路径 |
|---|---|
| 主机 | Windows 11（NT 10.0.26300.0），Intel Core i7-10700，16 逻辑核 |
| 工具链 | `rustc 1.99.1 (58cf8f9c3 2026-10-13)`（探针/NSH 构建）；根仓库默认 `1.96.1`；`cargo-ndk 4.1.2`；JDK 17.0.20.1（Corretto）；NSH `nsh 0.10.0 (138a434)` |
| Android | SDK platforms 35/36/37、build-tools 37.0.0、NDK 28.2.13676358；`CC_aarch64_linux_android=aarch64-linux-android26-clang.cmd`、`AR=llvm-ar.exe`、`LIBCLANG_PATH=C:\Program Files\IDA Professional 9.2`；设 `CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=aarch64-linux-android26-clang.cmd` 才能链接（M1 只做 `cargo check`，本次首次完成真链接） |
| 设备（仅确认可用，未安装/未清数据/未改状态） | `adb devices`: `b82634a device`；PHK110，Android 16 / API 36，arm64-v8a |
| 输入产物 | `android/app/libs/nsh.aar` 81,543,765 B，SHA-256 `9fc0b6373dbbbbeab8941216e7a612663763fe2611647b791c57dc67acd41af7`；`android/app/build/outputs/apk/debug/app-{arm64-v8a,armeabi-v7a}-debug.apk`；`nsh.aar` 解包与 `classes.jar` javap/NDK `llvm-nm`、`llvm-size` |
| 原始证据 | `target/evidence/nsh-m4/`（环境 `environment.txt`、`aar-inspect.txt`、`nsh-0.10-source-evidence.txt`、`apk-composition-debug.json`、`probe-nshm-result.json`、`jna-bench-result.json`、`host-snapshot-size.json`、`android-assemble-release.log` 等）；探针/基准源码在 `target/evidence/nsh-m4/{probe-nshm,jna-bench}/`（不入库） |

复现命令（仓库根执行，完整环境变量见上表）：

```powershell
# 1) AAR / APK 构成与符号核对（PowerShell + JDK javap + NDK llvm-nm/llvm-size）
#    见 target/evidence/nsh-m4/aar-inspect.txt 与 apk-composition-debug.json；v0.10.0 源码引用见 nsh-0.10-source-evidence.txt

# 2) Android nshm 依赖图/链接探针（release, thin LTO, strip；独立 target 目录）
$env:ANDROID_NDK_HOME=$env:NDK_HOME
$env:PATH="$env:NDK_HOME\toolchains\llvm\prebuilt\windows-x86_64\bin;$env:PATH"
$env:CC_aarch64_linux_android="aarch64-linux-android26-clang.cmd"
$env:AR_aarch64_linux_android="llvm-ar.exe"
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="aarch64-linux-android26-clang.cmd"
$env:LIBCLANG_PATH="C:\Program Files\IDA Professional 9.2"
$env:CARGO_TARGET_DIR="<repo>\target\evidence\nsh-m4\probe-target"
Push-Location $env:TEMP
cargo +1.99.1 build --release --target aarch64-linux-android --manifest-path "<repo>\target\evidence\nsh-m4\probe-nshm\Cargo.toml"
Pop-Location

# 3) JNA 边界微基准（Windows host 代理；JNA 5.19.1 jar 从 Maven Central 取得）
cargo +1.99.1 build --release --manifest-path "<repo>\target\evidence\nsh-m4\jna-bench\Cargo.toml"
javac -cp "<repo>\target\evidence\nsh-m4\jna-bench\jna-5.19.1.jar" -d "<repo>\target\evidence\nsh-m4\jna-bench\classes" "<repo>\target\evidence\nsh-m4\jna-bench\JnaBench.java"
java "-Djna.library.path=<repo>\target\evidence\nsh-m4\jna-bench-target\release" -cp "<repo>\target\evidence\nsh-m4\jna-bench\jna-5.19.1.jar;<repo>\target\evidence\nsh-m4\jna-bench\classes" JnaBench "<repo>\target\evidence\nsh-m4\jna-bench-result.json"

# 4) 现有 M2 debug APK 的 release/R8 对照构建（仅证据，不改 android 源码；使用本地 gitignore 的签名配置）
$env:GRADLE_USER_HOME = 'C:\_Project\AudioLink\.gradle-home'
pwsh tools/gradlew.ps1 -JavaHome 'C:\Users\liuzh\scoop\apps\corretto17-jdk\current' assembleRelease -PskipRust=true
```

## 3. 问题 1：NSH 嵌入形态是否支持应用自带 Rust nshm？

### 3.1 官方文档与 AAR 实测

| 核对项 | 结果 | 证据 |
|---|---|---|
| `NshView` 能加载什么 | `loadAssetBundle(String)`（`assets/<dir>/bundle.nshc`）、`loadBundleFile(File)`（JS 源）、`runPackage(NshPackage)`（已签名包）、`registerComponent(name, NshComponent.Factory)`（宿主 Java/Kotlin 原生控件）、`handle/send`（host 通道）。**没有运行时加载/注册 Rust nshm 模块的 API** | `javap` 导出见 `target/evidence/nsh-m4/aar-inspect.txt`；文档 `docs/android.md`（v0.10.0）明确 “An app written in Rust ships on Android as the APK `nsh package --target android` builds.”、“The AAR runs TSX”。 |
| AAR 是否含应用 nshm 槽位 | 否。AAR 内 `jni/{arm64-v8a,armeabi-v7a,x86_64}/libnsh.so` 是通用运行时；arm64 带符号版本 84,141,400 B、剥符号后 APK 内 53,707,160 B。导出 92 个 `Java_com_longbridge_nsh_Native_*`，**无 `runRust`**；也无 `nsh_app_ui_sets` / `nsh_app_root` / `nsh_app_components` 动态符号 | `aar-inspect.txt`（NDK `llvm-nm -D --defined-only` 实测） |
| `NshView.runRustApp(String)` 的实际行为 | 公开方法内部调用 `Native.runRust(handle)`；该方法只由 NSH standalone Rust 应用的 `libnsh.so`（`nsh::main!` 宏生成 `Java_com_longbridge_nsh_Native_runRust`）实现。官方 AAR 的 `libnsh.so` 没导出该符号，直接调用会 `UnsatisfiedLinkError`（静态核对，未在真机调用） | `NshView.java` 字节码与源码（`nsh-0.10-source-evidence.txt`）、AAR 符号表 |
| 官方自定义 AAR 构建入口 | `cargo xtask android-embed` 只调用 `build(true, dev, abis, false)`，即 `cargo build -p nsh-platform-android --target ... --release`（默认 features：`js,shader,editor,emoji-picker,highlight,math,plot,rich-editor,term,zlib,crypto,websocket,updater,svg`），然后打包 Java `classes.jar` + `libnsh.so` + 固定 `AndroidManifest.xml`/`proguard.txt`。**没有参数/钩子把应用 nshm 加进这次构建** | `crates/xtask/src/android.rs`（v0.10.0）见 `nsh-0.10-source-evidence.txt` |
| 技术上能否自建带 nshm 的 AAR | **原则上可，但属非官方自定义构建**：NSH 给 standalone 混合/Rust 应用生成 wrapper crate，依赖 `nsh-platform-android` 与 app crate（ext nshm），生成 `nsh::ui_sets!`/`components!`/`main!` 并由 `nsh package --target android` 编成含 nshm 的 `libnsh.so`。嵌入场景要让 `NshView` 用的 `libnsh.so` 带 nshm，需要自己维护类似 wrapper + NSH 源码/构建（或替换 AAR 内同 ABI `libnsh.so`），且每次 NSH 升级都要重建；官方未提供该组合的 CLI/支持面。**本次未构建完整自定义 AAR**，只完成的可行性边界：真实 core+nsh-core 的 nshm cdylib 可在 `aarch64-linux-android` 完整链接（§5.2） | `crates/nsh-cli/src/rust_app.rs`（v0.10.0）见 `nsh-0.10-source-evidence.txt`；§5.2 探针 |
| 独立 NSH Android APK 形态 | 可行但要求把现有 `AudioLinkService`（四类 FGS）、`AudioRecord`/`AudioTrack` 低延迟音频、MediaProjection、自更新迁移到 NSH 固定 `com.longbridge.nsh.AppActivity` + 无 Gradle 的 `nsh package` 体系；M0 已评高风险，且会丢失现有 Kotlin 宿主资产 | `docs/79` §4.2、§5.3；并非 M4 推荐候选 |

### 3.2 对候选路径的界定

- **候选 A（现状，推荐）**：`android/` Gradle 应用保留 `NshView` + `assembleDebug/Release`、UniFFI 生成的 Kotlin 绑定（JNA）+ `libaudiolink_ffi.so`；TSX 壳经 host v1 读写现有 Service/FFI。
- **候选 B（nshm 直连）**：自建自定义 `nsh.aar`/`libnsh.so`，把 `audiolink-engine` 及 core crates 链接进 NSH 嵌入式运行时；TSX/UI 经 NSH nshm 直接调引擎；Kotlin 保留 Service/音频 I/O，仍需 JNI 回调搬运 PCM。需维护 NSH 源码分叉/构建、重写 FFI 导出面与桥接层。
- **候选 C（hybrid JNI，保持官方 AAR）**：继续用官方 `nsh.aar` 跑 UI + host v1；把 `libaudiolink_ffi.so`/UniFFI+JNA 替换为手写 JNI cdylib（或仅对 PCM 回调做 JNI 优化），保持 Kotlin 音频 I/O 与 Service。理论上可省 JNA 依赖（约 5.34 MB 目前产物的替代）并缓存原生线程 JNI attach，但要重做生成绑定/异步/错误/回调契约与护栏测试。

## 4. 当前引擎边界拆解（M2 现状）

```text
TSX (NshView/QuickJS) ──host.call JSON 每 500 ms──► NshHostBridge (Kotlin, UI 线程)
   │ audiolink.v1.state (~2.1 KB 样例) / command            │
   └─────────────────────────────────────────────────────────┤
                                                             ▼
AudioLinkService (Kotlin, FGS 4 类型) ──► UniFFI/JNA ──► libaudiolink_ffi.so (Rust core)
   ▲                                                     │  tokio 4 worker + engine 线程
   │  playback: Rust playout thread                      │
   │    KotlinPlayoutSink::write                         │
   │      pcm_bytes: Vec<f32> ──alloc+copy──► Vec<u8>    │
   │      UniFFI callback PcmFeed.feedPcm(Vec<u8>) ──────┘
   │        └─ JNA callback (Rust 原生线程 → Kotlin)
   │             FfiConverterByteArray.lift: alloc ByteArray + copy + free RustBuffer
   │             FfiPcmFeed.feedPcm(@Synchronized): ByteBuffer→FloatArray scratch→PcmRingBuffer.write
   │             LowLatencyPlayer 线程(URGENT_AUDIO) → AudioTrack
   │  capture: Kotlin CapturePump 线程(AudioRecord→PcmConversion→CaptureRing)
   │             ▲ CapturePcmPull.readPcm(maxSamples): alloc ByteArray + copy
   │             └─ JNA callback (Rust capture thread ← Kotlin)
   │                  Rust extend_pcm_from_bytes: copy → Vec<f32>
   └─ engine 遥测 1 Hz IO 轮询 ffiTelemetry()（JNA 同步调用）
```

从 `core/crates/audiolink-ffi/src/audio_bridge.rs`、生成的 `audiolink_ffi.kt` 与 `android/.../audio/FfiPcmFeed.kt`、`capture/CapturePcmPull.kt` 可核对每帧的拷贝/分配：

- 播放（每帧）：Rust `pcm_bytes` 分配 `Vec<u8>` 并逐样本转换 → UniFFI `RustBuffer` → Kotlin `liftFromRustBuffer` 通过 ByteBuffer 读出新 `ByteArray` 并调用 `RustBuffer.free`（又一次 JNA 调用）→ `FfiPcmFeed` 用复用 `FloatArray` 转 f32 → `PcmRingBuffer.write` 再 `System.arraycopy` 到环数组。
- 采集（每次拉取）：Kotlin `CapturePcmPull.readFromRing` 每次分配 `ByteArray(got*4)` 并写入 → UniFFI 返回 `RustBuffer` → Rust `KotlinCaptureSource::read` 调 `extend_pcm_from_bytes` 解码到 `Vec<f32>`（`max_samples` 一帧）。
- 控制/遥测：`engineStart/connect/startSend/stopSend/...` 走 UniFFI async（JNA 同步调用 + Rust tokio 派发 oneshot）；`telemetry()/peers()/localStatus()` 为同步 JNA 接口调用。UI host 轮询在 Kotlin/TSX 侧独立，`NshHostBridge` 每秒在 IO 协程取一次 FFI telemetry 缓存。

补充观察（仅记录，未改代码）：`LowLatencyPlayer` 播放线程设了 `THREAD_PRIORITY_URGENT_AUDIO`；core `audiolink-engine` 在 Android 的采集/播放线程调用 `boost_audio_thread_priority()`（`setpriority(PRIO_PROCESS, 0, -19)`）；Kotlin `CaptureController` 的 `audiolink-capture` 线程未见显式 `setThreadPriority`。这些是现有实现的线程优先级现状，nshm 直连不会自动改变音频设备线程归属。

## 5. 实测与证据数字

### 5.1 AAR / APK / 原生库构成

| 项 | 数字 | 证据 |
|---|---|---|
| `nsh.aar` | 81,543,765 B（SHA-256 `9fc0b6373dbbbbeab8941216e7a612663763fe2611647b791c57dc67acd41af7`）；`classes.jar` 659,075 B（250 个 `com/longbridge/nsh/*.class`）；`AndroidManifest.xml` 1,170 B；`proguard.txt` 303 B；`jni/arm64-v8a/libnsh.so` 84,141,400 B（带符号）、`armeabi-v7a` 62,425,872 B、`x86_64` 82,982,000 B | `aar-inspect.txt`、`apk-composition-debug.json` |
| Debug APK arm64-v8a | **73,006,975 B**；native libs 未压缩合计 59,062,680 B（80.9%）；其中 `libnsh.so` **53,707,160 B**（73.6%）、`libaudiolink_ffi.so` 5,171,648 B（7.1%）、`libjnidispatch.so` 165,992 B、`libandroidx.graphics.path.so` 10,096 B、`libdatastore_shared_counter.so` 7,784 B；dex 未压缩 33,816,720 B；`assets/nsh/*` 323,237 B（`bundle.nshc` 108,200 B、`bundle.js` 78,580 B、`bundle.js.map` 136,058 B、`app.json` 187 B、`capabilities.json` 212 B） | `apk-composition-debug.json` |
| Debug APK armeabi-v7a | **54,647,433 B**；native libs 40,687,660 B；`libnsh.so` 37,133,464 B；`libaudiolink_ffi.so` 3,424,692 B | 同上 |
| Release/R8 APK（M2 代码，本次新测） | arm64-v8a **61,018,701 B**（SHA-256 `71bd188a67a5dd66898376619f08bb97c1184b03b483e48c4ad19abb48d1491b`）；armeabi-v7a **42,659,159 B**；native libs 仍为 59,062,680 / 40,687,660 B（`libnsh.so` 占 arm64 release APK **88.0%**，`libaudiolink_ffi.so` 8.5%，`libjnidispatch.so` 0.27%，native libs 合计 96.8%）；dex 由 debug 的 33,816,720 B 降至 **3,146,216 B**；`assets/nsh/*` 323,237 B；签名证书 SHA-256 `593b7766db0956fe073c251df36c81915a253a6a7c08173a40e6a36fea349c3c`（与 M2 一致）；构建耗时 116,475 ms（1m55s，含冷 Gradle daemon） | `apk-composition-release.json`、`android-assemble-release.log`、`android-assemble-release-summary.txt` |
| AAR 符号剥离核对 | APK 内 `libnsh.so` `llvm-nm` 无符号（AAR 带符号版本 84,141,400 B → APK 53,707,160 B），说明 **AGP 打包时已剥离 `libnsh.so` 符号/调试信息**；`docs/81` §8 的“未剥离 `libnsh.so`”说法应以此更正（不影响 M2 结论） | `target/evidence/nsh-m4/` 命令输出、`apk-composition-debug.json` |
| AAR 重组件存在性（解释 53.7 MB 大头） | 带符号 `libnsh.so` 含 QuickJS（`JS_CallInternal`）、wgpu/naga（数千符号）、taffy、brotli、html5ever、markdown、skrifa/字体、resvg/tiny_skia 等；说明 AAR 是完整 NSH 运行时而非可裁剪最小壳 | `aar-heavy-components.txt` |

### 5.2 `aarch64-linux-android` nshm 真实依赖图/链接探针

探针 crate（`target/evidence/nsh-m4/probe-nshm`）：`nsh-core = "0.10.0"` + 仓库 `audiolink-{types,proto,audio,net,discovery,identity,engine}` path 依赖 + `rcgen = "=0.14.10"`，cdylib 导出 `m4_probe_force_link()` 调用 `registry()` 使 `#[native_module]` 注册的 `Probe`（包含 `Engine::start`/shutdown、`CodecConfig`、`DiscoveryBeacon`/`Advertiser`/`Browser` 引用）被真正链接；release profile `opt-level=3, lto="thin", codegen-units=1, strip=true`（与根 FFI release 配置一致；NSH 自己的 release 用 `lto="fat"`）。

| 指标 | 实测值 |
|---|---|
| 目标 | `aarch64-linux-android`（NDK 28.2 clang，api 26） |
| 结果 | **成功链接**（此前 M1 只做 `cargo check`；本次证实 `nsh-core` + core 全量可在 Android NDK 下生成 cdylib） |
| 冷构建耗时 | **137,083 ms（2m17s）**，编译 198 个 crate（crates 源已有缓存，target 目录冷；含 thin LTO 链接） |
| 改探针源码后增量构建 | **18,129 ms**（只重编探针 + LTO 链接） |
| 产物大小 | `libm4_nshm_probe.so` **4,103,504 B（3.91 MiB）**；`llvm-size`: text 3,954,365 B / data 143,584 B / bss 45,616 B；动态导出 1 个符号 `m4_probe_force_link`；字符串含 `audiolink_engine`/`audiolink_net`/`quinn`/`opus`/`m4-nshm-probe` |
| 依赖规模 | `Cargo.lock` 333 个 package（对比根工作区 652、M1 bridge 355）；`rcgen` 固定 `0.14.10` 与 M1 一致；仅 core 既有的 2 条 deprecation warning（`rustls::ring::default_provider`、`AtomicUsize::fetch_update`） |
| 与现有 FFI 体积对比 | 现 `libaudiolink_ffi.so`（arm64）5,171,648 B + `libjnidispatch.so` 165,992 B = 5,337,640 B；nshm 探针（含 `nsh-core`，与 NSH 运行时重叠）4,103,504 B。**不是直接等价的候选 APK 体积**：自定义 AAR 要把 engine 链进 53.7 MB 的 `libnsh.so`，真实增量需自定义 AAR 构建才能确定（未验）；但可见“nshm 让原生代码大很多/小很多”不是决定性因素 |

### 5.3 JNA / PCM 搬运微基准（Windows host 代理）

环境：Windows 11 x64、JDK 17.0.20.1、JNA 5.19.1（Maven Central `jna-5.19.1.jar`）；原生探针 `m4_jna_bench.dll` 为同机 Rust release cdylib；每个 JNA 接口调用/回调都经真实 JNA 映射。

| 测量项 | 均值 / 分布 | 说明 |
|---|---|---|
| JNA 标量接口调用（`long bench_ping(long)`） | **307.7 ns/次**（100k 次总耗时 30.7 ms） | 对比 Rust 直接内联调用基线 **0.88 ns/次**；JNA 边界约 +307 ns/次 |
| JNA `byte[]` 参数映射（3840 B / 10 ms 帧） | mean 1.57 µs，p50 1.50 µs，p95 1.60 µs | Java byte[]→native 拷贝+求和 |
| JNA `byte[]` 参数映射（7680 B / 20 ms 帧） | mean 2.20 µs，p50 2.20 µs，p95 2.40 µs | 同上 |
| JNA callback（同 Java 线程，最小空回调，3840 B 参数） | **0.94 µs/次** | 同一 Java 线程 id=1 |
| JNA callback（Rust 原生线程 → Java，最小空回调） | **36.43 µs/次**（20k 次） | 5 次探测产生 5 个不同 Java 线程 id（2025–2029，`Thread-2001…2004`），说明每次原生线程回调都重新 attach/detach 一个新 Java 线程 |
| JNA callback（Rust 原生线程，模拟 `FfiPcmFeed` 完整路径：native→ByteArray 拷贝 + `ByteBuffer.asFloatBuffer`→复用 `FloatArray` + ring `arraycopy`） | 10 ms 帧 **36.59 µs/次**；20 ms 帧 **36.34 µs/次** | 与空回调几乎相同 → 瓶颈是 JNA 原生线程 attach/detach，而非字节解码 |
| Kotlin 侧 `FfiPcmFeed` 纯 JVM 工作（ByteBuffer 解码 + ring arraycopy，不含 JNA/ByteArray 分配） | 10 ms 帧 **0.12 µs**；20 ms 帧 **0.24 µs** | 复用 `byteArr`/`scratch` 的纯 Java 代理 |
| Rust `pcm_bytes(&[f32]) -> Vec<u8>`（对应 `audio_bridge.rs` 播放侧每帧） | 10 ms 帧 **0.76 µs**；20 ms 帧 **1.42 µs** | 含每帧 `Vec<u8>` 分配 + 逐样本 `to_le_bytes` 拷贝 |
| Rust `extend_pcm_from_bytes`（对应采集侧解码） | 10 ms 帧 **0.10 µs**；20 ms 帧 **0.17 µs** | 本地 Rust 循环 |
| 估算单帧边界总成本（host 代理） | 10 ms 播放帧约 **36.6 + 1.5 + 0.8 ≈ 39 µs**（≈10 ms 帧预算 0.39% 单核；20 ms 帧约 38.7 µs ≈ 0.19%） | 未计 UniFFI `RustBuffer.free` 额外一次 JNA 调用与每帧新 `ByteArray` 分配；`playout_buffer_state()` 若也由 Rust 音频线程调用则每次同样 ~36 µs（`audio_bridge.rs` 中 `KotlinPlayoutSink::buffer_state` 会回调 `playout_buffer_state`，调用频率取决于 engine 播放循环） |

**重要限定**：以上是 Windows JVM/JNA 代理，**不是 Android 真机测量**；Android ART/JNA 原生库的 attach 行为/耗时可能不同，但机制（JNA 原生线程回调需 attach Java 线程）来自 JNA 通用实现，值得作为后续真机 profiling 项。即便按 36 µs/帧估算，它在 10 ms 帧预算中占 0.37% 单核 CPU，不足以单独推翻当前架构。

### 5.4 Host 通道（非音频路径）

- `NshHostProtocol` 状态快照：约 60+ 顶层/嵌套字段（§ `docs/81` §4；本仓库 `NshHostProtocolTest.sampleState` 等价样例经 Node `JSON.stringify` 实测 **2,106 B**，500 ms 轮询约 **4,212 B/s**）；另有 `telemetry()` 1 Hz 在 Kotlin IO 协程经 UniFFI 读取 14 个标量。两者都不在播放/采集实时回调路径上，`NshHostBridge` 拼接状态只返回不可变 Map，不阻塞 UI 线程。
- 结论：host 轮询不是 nshm 直连的收益来源；若后续优化，改为 `host.on` 事件推送/仅在状态变化或 1 s 节流即可。

### 5.5 构建与门禁结果

- **Android release/R8 对照构建**（`assembleRelease -PskipRust=true`，当前 M2 代码，使用本地 gitignore 签名配置）：**BUILD SUCCESSFUL in 1m 55s**（总耗时 116,475 ms；含冷 Gradle daemon）；arm64 release APK 61,018,701 B（debug 73,006,975 B，减少 11,988,274 B / 16.4%），armeabi-v7a release APK 42,659,159 B；主要收益来自 R8/资源裁剪（dex 33.8 MB → 3.15 MB），native 库未压缩且大小不变；arm64 release 中 `libnsh.so` 占 88.0%，说明 AAR 运行时是包体绝对大头、FFI 库仅 8.5%。仅作证据，未在真机安装/启动 release 包。（`android-assemble-release.log` / `android-assemble-release-summary.txt` / `apk-composition-release.json`）
- **M4 未改 `android/` 源码与 `core/`**；`nsh/` 仅更新 `README.md` 索引/说明；`pwsh nsh/tools/nsh.ps1 check` 通过（`Checked audiolink-nsh-bridge (967ms, 2 warnings)`，2 条为 core 既有依赖弃用警告），`pwsh nsh/tools/nsh.ps1 test` **30 tests: 29 passed, 0 failed, 1 skipped（4.2 s；跳过的是 `#[ignore]` WASAPI 回环探针）**（`nsh-check.log` / `nsh-test.log`）。因未改 Android 源码，未重跑 `testDebugUnitTest`/`assembleDebug`（M2 证据仍适用；本次只做了 release 对照构建）。
- 探针构建/单测：见 §5.2；未跑 `nsh package --target android`/自定义 AAR 构建（非本任务必需，列为未验）。

## 6. 对比矩阵

| 维度 | 当前：UniFFI/JNA（保持） | nshm 直连（自定义 AAR/NSH 源码） | hybrid JNI（官方 AAR + 手写 JNI cdylib） |
|---|---|---|---|
| 官方支持/可持续性 | ✅ 现有路径，UniFFI 绑定生成、`kotlin_guard`/golden 护栏已工作 | ❌ 官方 0.10.0 `nsh.aar` 不含应用 nshm 加载能力；需自建/维护 NSH 源码分叉或自定义 `libnsh.so`，紧跟 NSH 升级 | ⚠️ 官方 AAR 保留，但需手写 JNI 契约替代 UniFFI 生成物（可分批，仅优化 PCM） |
| 实时音频边界 | Kotlin `AudioRecord`/`AudioTrack` 留在宿主；Rust↔Kotlin 经 UniFFI/JNA `PcmFeed`/`PcmPull`。host 代理显示原生线程 JNA callback ~36 µs/次（按次 attach/detach） | **仍需 JNI 回调搬运 PCM**（除非把 Android 音频 I/O 全迁 Rust AAudio，超大改动）；可自写 JNI 缓存 attach，但收益上限约 35 µs/帧 | 可保留现有 cdylib，把 `PcmFeed`/`PcmPull` 回调换成 JNI `AttachCurrentThread` 一次 + 直接 ByteBuffer/FloatArray，理论去掉 ~35 µs/次与部分拷贝 |
| 控制/遥测调用 | 同步 JNA ~0.31 µs/次、byte[] ~1.6–2.2 µs；1 Hz telemetry、UI 500 ms host JSON；可忽略 | nshm 在进程内直接调用 Rust（省掉 JNA）；TSX→nshm 仍要经 NSH 原生模块桥（非音频路径） | JNI 直接函数调用 ~ns–µs；需手写错误/异步映射与类型转换 |
| 产物/包体 | debug arm64 73.0 MB；`libnsh.so` 53.7 MB（73.6%）+ `libaudiolink_ffi.so` 5.17 MB + JNA 0.17 MB；release 见 §5.5 | 探针 engine+nshm 3.91 MiB；自定义 AAR `libnsh.so` 增量未验（与 NSH 运行时共享 tokio/rustls 等，估计 +数 MB，同时可移除 FFI+JNA ~5.34 MB）；净包体预计 negligible 到小幅负，**无显著收益** | 手写 JNI cdylib 近似现 `libaudiolink_ffi.so` 量级（~4–5 MB），移除 JNA 0.17 MB；包体基本不变；仍需保留 `nsh.aar` 53.7 MB 大头 |
| 构建链 | Gradle + 现有 `build-rust.ps1`（cargo-ndk）；AAR 官方固定版本入库 | 需 NSH 源码 checkout/自建 AAR 或自定义 `libnsh.so` 流水线 + 双 ABI/16KB/strip/R8；冷构建探针已 2m17s（不含 NSH 运行时本体，`cargo xtask android-embed` 完整运行时更长） | Gradle + 现有 cargo-ndk；JNI 代码手写/生成，需新护栏测试 |
| 线程模型/实时性 | 播放/采集设备线程由 Kotlin 管理；engine 线程由 Rust 管理；Android 优先级现状见 §4；JNA 原生线程回调按次 attach | 同一进程、同一 engine 线程模型不变；Kotlin JNI 回调仍需 attach（可优化为每线程一次）；不会自动修 Kotlin capture 线程优先级 | 可控：JNI 每线程缓存 `JNIEnv`，可保留 `URGENT_AUDIO` 与 core `setpriority`；但引入手写 JNI 线程/引用生命周期风险 |
| Service/FGS/生命周期 | `AudioLinkService`/`EngineLifecycle`/启动队列/自更新原样保留；M2 真机验证充分 | 技术上也保留 Kotlin Service，但需把 FFI 导出面（15 个函数 + 2 callback + 错误/异步/状态映射）重写成 nshm 接口并迁 `NshHostBridge`；Service 停启唯一 engine 语义需重验 | 同左，需重写 uniFFI 接口为 JNI；现有 33+6 单测与 M2 真机闭环需更新/回归 |
| 引擎唯一实例/状态迁移 | 进程级 `ENGINE/RUNTIME/LIFECYCLE` 已稳定；`NshHostBridge` 不另起引擎 | 可复用 core `Engine` 但需新建 NSH bridge service（M1 已有 Windows 版但语义/能力/设置/自更新与 Android host 不同）；有双引擎/状态错位风险 | 同左，可先只替换 PCM 回调保持 API 不变 |
| 崩溃域/调试 | 同一进程内加载 `.so`，崩溃域未变；Rust 日志接 `android_logger` + logcat；UniFFI 错误结构清晰 | 仍在同一进程，崩溃域无改善；自定义 AAR 让 NSH 运行时与 engine 共享 `libnsh.so`，符号/崩溃栈归属混杂，排查更难 | 同进程；JNI 手写层错误处理/异常清理需自建，调试栈经过 JNI 但可控 |
| 绑定/门禁/测试 | `audiolink-ffi` 唯一跨语言边界；`kotlin_guard.rs` 校验生成物；golden/协议自检/nextest 完整 | nshm `#[module]` 生成 TS 声明，但需丢弃或平行维护 UniFFI 绑定/护栏；`core/` 不变，但 NSH 侧新测试面大 | JNI 签名/结构布局手维护，需新增 JNI 契约测试/符号检查；高风险重复劳动 |
| 双 ABI/R8/release | M2 已跑通 debug 双 ABI；R8 keep JNA/UniFFI 规则；release 见 §5.5 | 需为自定义 AAR 的 `libnsh.so` 重做 arm64/armv7 strip/R8 keep（AAR 已带 keep `com.longbridge.nsh.**`/rustls verifier）+ 16KB 对齐验证 | 保留 AAR keep 规则 + 新 cdylib；双 ABI 需编两份 JNI |
| TSX 热更新 / Rust 升级 | TSX bundle 可独立更新（现入库资产；后续 signed package/host v1 兼容）；native 随 APK 升级 | TSX 热更新保留，但 Rust nshm 与 NSH 运行时同体，升级 engine 必须重编自定义 AAR/APK；host profile/NSH 版本敏感性更高 | TSX 热更新保留；native 随 APK 升级不变 |
| 复杂度/维护/许可 | 最低；现有依赖/许可清单已有；NSH AAR 内嵌组件合规待补（M2 已知） | 最高：NSH 源码分叉/自定义 AAR 构建 + engine API 重接 + 回归；许可证仍需覆盖 NSH 运行时 + core/nsh-core 依赖（nshm 引入 `nsh-core` 及依赖） | 中高：手写 JNI 绑定/生命周期 + 双路径维护；不引入 `nsh-core` 到 Android 产物的依赖（许可面不扩大） |
| 对 M5 下线旧壳 | 可直接推进：删旧 Compose UI / 旧 `desktop/` 不影响 Service/FFI；只做文档/合规/CI 收口 | 会被自定义 AAR 流水线/绑定重写阻塞；M5 前需额外大版本验证 | 也可推进但需先完成 JNI 替换回归；不建议与 M5 并行 |

## 7. 推荐与触发条件

### 7.1 明确建议

**保持当前 UniFFI/JNA 引擎边界（候选 A）；M4 不采用 nshm 直连（B）或整体 JNI 替换（C）。** 依据：

1. 官方嵌入路径不支持应用 Rust nshm；走 B 需要维护 NSH 源码分叉/自定义 AAR，这是持续的构建/升级/调试成本，不是一次性切换，且与 M4 “范围可控才替换”门槛不符。
2. Android 音频 I/O 必须留在 Kotlin（AudioRecord/AudioTrack/MediaProjection/FGS），B 也绕不开 JNI 回调；所谓“省掉 UniFFI 层”只覆盖低频控制/遥测（JNA 调用 0.3–2 µs），没有音频路径的实质收益。
3. 实测现有边界在 host 代理下最大的原生线程 JNA callback 约 36 µs/10 ms 帧（约 0.37% 单核），加上 Rust/Kotlin 转换总计约 39 µs/帧；远未构成当前音频延迟/欠载的主导因素（M2 真机实测 `frame=10ms` 时 `trackUnderruns=0`、`lateDrops=0`）。
4. 包体大头是 NSH 运行时 `libnsh.so` 53.7 MB，不是 FFI 库 5.17 MB；nshm 探针 3.91 MiB 与 FFI 库同量级，换路径不会实质缩包，反而引入自定义 AAR 增量未知数。
5. 现有 UniFFI 绑定由 `kotlin_guard`/golden/33 JVM 单测 + M2 真机闭环守护，重写 nshm/JNI 接口回归面大、收益小，不符合“风险/维护”权衡。

### 7.2 重新评估的触发条件

出现以下**任一**证据/变化时再考虑 B 或 C（并先做小范围原型）：

- NSH 上游发布官方 API/构建流程，支持 `nsh.aar` 嵌入加载应用 Rust nshm（或可配置 `cargo xtask android-embed` 链接应用 crate），且版本升级/双 ABI/R8 支持明确；或 NSH 官方 Android 壳原生提供 FGS/MediaProjection/低延迟音频/自更新能力（使独立 APK 路线可行）。
- Android 真机 profiling（见 §8）证明当前 FFI 回调/拷贝占音频线程 CPU 或调度抖动超过预算（例如 p95 callback > 1 ms，或占单核 > 5%，或出现可归因于 JNA/GC 的欠载），且 hybrid JNI 小原型实测显著改善。
- Android 音频 I/O 本身迁到 Rust（AAudio/NDK）使 Kotlin 边界消失，此时 nshm 直连/全 Rust 路径的收益才完整成立（属于架构级变更，需另立项）。

## 8. 替代优化建议（在保持 UniFFI 路径下投入）

1. **先量化 Android 真机回调成本**（最高优先，成本低）：在现有 `ProbeHub` 诊断环增加 `FfiPcmFeed.feedPcm`/`CapturePcmPull.readPcm` 的单次耗时（预分配、无分配热路径；仅记 p50/p95/最大值），用 M2 已验证的真机推流场景抓 `dumpsys`/logcat；确认 JNA 原生线程 attach（host 代理 36 µs）在 Android ART 上是否同样存在及对欠载/CPU 的影响。若不明显，保持现状即可。
2. **若真机证实回调开销明显，做局部 hybrid，而非整体 nshm**：保留 `audiolink-ffi` 函数面与现有状态机，仅把 `PcmFeed`/`PcmPull` 两个热回调改成 JNI 直调（每 Rust 音频线程缓存 `JavaVM`/`JNIEnv`、全局引用和一次 attach；PCM 用 direct `ByteBuffer` 或预分配拷贝）；需同步更新 `audio_bridge.rs` 边界与 Kotlin 实现、重生成/校验绑定，并对 `AudioLinkService` 闭环回归。避免为省 5 个 JNA 依赖而重写全部控制/异步接口。
3. **减少 PCM 每帧分配/拷贝**：`pcm_bytes` 当前每帧新建 `Vec<u8>`、UniFFI lift 每帧新建 `ByteArray` + `RustBuffer.free`；评估改用可复用缓冲/直接缓冲或 JNI 热路径（需 `core/crates/audiolink-ffi` 变更时按 `kotlin_guard` 重新生成并跑根门禁，不在 M4 动手）。注意保持 ALP/2 wire schema/golden vectors 不变。
4. **Host 通道优化（UI/功耗，非音频延迟）**：把 500 ms 全量 JSON 状态轮询改成 `host.on` 事件或仅在字段变化时推送/降频；样例快照 ~2.1 KB/次、4.2 KB/s，目前开销小，优先级低于 P2。
5. **AAR 瘦身/合规**：APK 中 53.7 MB 的 `libnsh.so` 是完整 NSH 运行时（含 QuickJS/wgpu/taffy/brotli/字体等）。可向上游请求精简 AAR 构建（关闭不需要的 features，如 shader/editor/term/plot/math/rich-editor/emoji-picker 等）或评估仅 `js` 最小运行时；这是独立于引擎边界的压缩路径，需另做兼容性回归。同时补齐 `docs/compliance/` 中 NSH AAR 内嵌组件声明（M2 遗留）。
6. **保持既有护栏**：`rcgen = "=0.14.10"` 固定、`kotlin_guard`/golden、`-PskipRust=true` 构建纪律与双 ABI 分测继续保留。

## 9. 未验清单与风险

- [ ] **未在 Android 真机直接测量 JNA 原生线程回调耗时/线程 attach 行为**：§5.3 为 Windows 11 + JNA 5.19.1 代理；Android ART/libjnidispatch 下同一路径的实际 µs 数、是否每帧新建线程仍未验。若需据此做 hybrid 决策，必须先完成 §8.1 真机 profiling。
- [ ] **未构建自定义 AAR（nshm-linked `libnsh.so`）**：本次只核对官方 AAR 符号/源码边界并实测 nshm cdylib 探针（4,103,504 B、冷构建 137,083 ms），未从 NSH 源码 `cargo xtask android-embed`/改造 wrapper 生成带 `audiolink-engine` 的 AAR，因此自定义 AAR 的真实体积增量、构建时间、双 ABI/R8/16KB 对齐与运行稳定性均未验。
- [ ] **未在真机重新安装/测试 M4 构建**：按 M4 范围不改 `android/` 生产路径，未覆盖安装或改设备状态；真机行为继续以 M2 证据（`target/evidence/nsh-m2/`）为准。
- [ ] **release/R8 光测**：`assembleRelease -PskipRust=true` 的结果仅见 §5.5；未验证 release 包在真机启动/NSH 壳交互（M2 已知未验项仍有效）；未做 Android Lint 全量。
- [ ] **NSH Android 独立 APK 路线**未实测（M0 已列高风险）；本评估基于文档/源码/符号核对判断不推荐。
- [ ] **PCM 每帧新 ByteArray/RustBuffer.free 的精确开销**未单独拆测（host 代理只测了复用 `byteArr` 的完整回调 36.6 µs 与 Rust 侧 `pcm_bytes` 0.76 µs；UniFFI `liftFromRustBuffer` 每帧分配/释放与 `playout_buffer_state` 实际调用频率未在真机计数）。
- [ ] **许可合规**：NSH AAR 内嵌第三方（QuickJS/wgpu/等）与 nshm 依赖许可未更新 `docs/compliance/`（沿 M2/M3 遗留）。
- [ ] **Android 采集线程优先级**观察（`CaptureController` 未设 `THREAD_PRIORITY_URGENT_AUDIO`）未修改/未做真机对照，仅记录为后续优化线索。

## 10. 对 M5 的建议

1. **M5 可继续以“保留 UniFFI/JNA + host v1”为前提推进**：下线旧 Compose UI（及 `desktop/` 归档）不需要改 `AudioLinkService`/音频/FFI/协议；保留 `nsh/tools/build-android-bundle.ps1` 资产生成、`ShellPreference` 回退双入口与 `NshHostProtocolTest`。
2. **M5 文档收口**：把 `docs/81` §8 的 `libnsh.so` 剥离说明按本报告 §5.1 更正（AAR 带符号 84.1 MB → APK 剥离后 53.7 MB）；在迁移总览中把 M4 标注为“评估完成，保持 UniFFI（有触发条件再评估）”；更新 `nsh/README.md` 索引。
3. **M5 产物/合规收尾**：补 `docs/compliance/` 对 NSH AAR/QuickJS 等的声明；若 M5 有空再做 AAR 精简构建/features 裁剪；保留 release/R8 与双 ABI 真机回归清单（本报告 §5.5 release 产出可作为起点）。
4. **M5 不夹带**：不在 M5 中做 nshm 直连/自定义 AAR/JNI 整体重写；若未来真机 profiling 触发 §7.2 条件，单独立项做 hybrid 原型。
5. **PC NSH 壳不兼容旧配置（Owner 2026-12-17 追加要求；已落地）**：后续 PC NSH 壳已移除兼容旧配置的文案、设置入口与只读兼容/身份导入逻辑（`nsh/ext/audiolink-nsh-bridge/src/{paths.rs,settings.rs,model.rs,lib.rs,rollog.rs}` 的旧 Tauri `settings.json` 只读继承/旧身份导入/旧目录探测快照字段，以及 `nsh/App.tsx`、`nsh/locales/app.yml`、`nsh/README.md` 与对应测试）；NSH 仅使用自己的新配置目录（`%APPDATA%\com.gotkicry.audiolink.nsh`）与自己的身份生成/流程，不读取、不导入旧 Tauri 目录。移除细节与复验记录见 `docs/82-nsh-migration-m3.md` 顶部 2026-12-17 补充块。

## 11. 证据索引（`target/evidence/nsh-m4/`，gitignored）

| 文件/目录 | 内容 |
|---|---|
| `environment.txt` | 主机/工具链/NDK/JDK/nsh 版本、AAR 校验、adb 设备确认 |
| `aar-inspect.txt` | `nsh.aar` 条目、Manifest、classes.jar 类数、`javap NshView` API、libnsh JNI 导出计数与 `runRust`/`nsh_app_*` 缺失核对、带符号 `llvm-size` |
| `nsh-0.10-source-evidence.txt` | NSH v0.10.0 文档/源码摘录（`docs/android.md`、`docs/embedding.md`、`xtask/src/android.rs`、`NshView.java`、`src/lib.rs` `main!`、Cargo features） |
| `aar-heavy-components.txt` | AAR `libnsh.so` 重组件符号计数（QuickJS/wgpu/naga/taffy/brotli/markdown/skrifa 等） |
| `apk-composition-debug.json` | 现有 debug APK arm64/armv7 构成（native libs、dex、`assets/nsh/*`、各 .so 大小）与 AAR 条目 |
| `probe-nshm/`、`probe-nshm-build*.log`、`probe-nshm-build*.txt`、`probe-nshm-result.json`、`probe-nshm-arm64.so` | Android nshm 探针源码、构建日志/耗时、产物与 size/symbol 结果（含首次 host 误构建日志 `probe-nshm-host-*` 与 Android 冷/增量日志；以 `probe-nshm-result.json` 为准） |
| `jna-bench/`、`jna-bench-result.json`、`jna-bench-run.log` | JNA/PCM 主机微基准源码、JNA 5.19.1 jar、Java 字节码、结果 JSON、运行日志（含原生线程 callback 线程 id 证据） |
| `host-snapshot-size.json` | host 状态快照样例 JSON 估算（2,106 B/次） |
| `apk-composition-release.json` | 本次 release/R8 APK 构成（arm64/armv7 大小、native libs、dex、`assets/nsh/*`、SHA-256） |
| `android-assemble-release.log` / `android-assemble-release-summary.txt` | 本次 release/R8 对照构建日志与耗时（不改源码） |
| `nsh-check.log` / `nsh-test.log`（及 `*-summary.txt`） | M4 收尾 `nsh check`/`nsh test` 复跑日志（`nsh/README.md` 更新后） |
