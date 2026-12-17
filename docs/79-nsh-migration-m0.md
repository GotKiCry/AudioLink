# 79 · Native Shell（NSH）迁移 M0：可行性验证与架构方案

> 日期：2026-12-17　|　状态：M0（验证 + 方案 + 最小原型）　|　范围：只新增，不改 `desktop/`、`android/`、`core/` 产品代码与协议、不改现有 CI

## 0. 结论摘要

- **NSH 在本机装得上、编得过、跑得起来。** 官方 v0.10.0 发行包（`nsh 0.10.0 (138a434)`）在 Windows 上完成 TSX、TSX+Rust（nshm）、纯 Rust 三条模板的初始化与 Windows 打包；Android arm64-v8a 实测 TSX 模板可打包、安装并启动到 PJZ110（独立包名 `com.example.hellots`）。**但尚未验证产品级 Android 能力（前台服务 / MediaProjection / 低延迟 AudioRecord / 自更新）在 NSH 独立 app 内的可行实现。**
- **推荐开发路径：TSX + Rust（`ext/` nshm，mixed 模板）。** UI/交互/主题用 TSX（热更新快、与 Apple 设计基线贴合、跨 Windows/Android 复用），音频、网络、引擎与平台能力收进 Rust nshm；M0 原型已实测一个 nshm 通过 path 依赖链接仓库现有 `core/crates/audiolink-types` 并编进 Windows/Android 运行器（见 §4.4）。
- **不建议“整个架构颠覆”。** 现有 Rust 内核（ALP/2、Opus、QUIC、引擎状态机、遥测）继续作为单一事实来源；Windows 用 NSH 独立壳渐进替换 Tauri；Android **优先把 NSH 作为 `nsh.aar` + `NshView` 嵌入现有 Kotlin 应用**，保留现有 `AudioLinkService`（四种 `foregroundServiceType`）、`AudioRecord/AudioTrack/MediaProjection` 采集播放、UniFFI 与自更新链路，只替换 UI 与宿主桥。独立 NSH Android APK 作为后续候选，不作为 M1 前置。
- **两个立刻暴露的工具链 blocker（均有规避）**：
  1. NSH 0.10.0 的 `nsh-core` / `nsh-macros` 要求 **rustc ≥ 1.97**，而产品仓库 `rust-toolchain.toml` 锁定 1.96.1。规避：只在 `nsh/` 子目录放 `rust-toolchain.toml` 指到 1.99.1；wrapper 从仓库外运行使用本机已装 `stable`（1.99.0），同样满足 ≥1.97；产品工作区不动。
  2. 仓库根 `.cargo/config.toml` 设置 `build.target = "x86_64-pc-windows-msvc"`，使 Cargo 把 NSH 的 describe 二进制放到 `target/<triple>/`，而 NSH 0.10.0 只在 `target/describe/<name>.exe` 找它，报错 `... is missing (another build in the same target directory may have replaced it)`。规避：`nsh/tools/nsh.ps1` 切到 `%TEMP%` 后以绝对路径调用 `nsh <app>`，绕开父级 Cargo 配置；不改产品 `.cargo/config.toml`。
- **M0 原型的边界已如实标注**：主屏全部设备、指标为 mock 数据；唯一真实接入的是 `audiolink-types` 的协议常量（`ALP/2 v2.1 · QUIC 58290 · UDP 58280 · mDNS _audiolink._udp.local.`，数据报头 24 B）；音频链路未通。

## 1. 背景与方向变更

- AudioLink 当前唯一生效的设计语言是 Microsoft Fluent 2 / Windows 11 口径，权威文档是根 `DESIGN.md` 与 `docs/design/README.md`（连同 `docs/design/fluent-2.md`、`docs/design/preview/fluent.html`）。**本次不改写、不删除这些旧设计文档**；它们记录的是旧决定。
- 2026-12-17 owner 决定：基于 `apple-design-skill` 重做界面并考虑整体架构颠覆，最终选定 **Native Shell（NSH，`longbridge/nsh`，官方文档 <https://nsh.dev>，仓库 <https://github.com/longbridge/nsh>）** 作为重做框架。本文件是新方向（NSH + apple-design-skill）的独立 M0 方案文档，编号 79（在 78 之后递增，未占用）。
- 本文件所有“已验/文档结论/未验”区分均以本次实测为准。官方文档引用为 v0.10.0 的 Markdown 源（`https://nsh.dev/docs/<page>.md`、`/modules/<name>.md`、`/elements/<name>.md`）；apple-design-skill 引用为本地 `C:\Users\liuzh\.agents\skills\apple-design-skill\references\hig\*.md`（这些 HIG 页面**存在**，本次已实际读过对应文件，引文按 `file.md › Heading` 标注）。

## 2. NSH 安装与版本

| 项 | 实测值 |
|---|---|
| 安装方式 | 官方 `https://nsh.dev/install.ps1`（`$env:NSH_VERSION='v0.10.0'`），等价于下载 `https://github.com/longbridge/nsh/releases/download/v0.10.0/nsh-windows-x86_64.zip` |
| 安装目录 | `C:\Users\liuzh\AppData\Local\nsh`（脚本把 `bin` 加入用户 PATH） |
| 版本 | `nsh 0.10.0 (138a434)` |
| 组件 | `nsh component add android` 已安装（首次下载 + 解压 26.7s，NSH 报告安装 1.1s）；`nsh component list` 中 `windows-linker` 仍未安装，本次 Windows 打包实际触发了本机构建 release runner（7m51s–8m57s） |
| 内置运行时 | `runtime/windows/{nsh-windows-host,nsh-windows-app}.exe`、`runtime/android/{release,dev}`；`embed/android/nsh.aar` 可由发行包/源码获取（本次未单独构建 `nsh.aar`） |
| 文档版本 | nsh.dev 顶部显示 `v0.10.0`，与 CLI 一致 |

## 3. 可行性实测

### 3.1 三模板实测数字

环境：Windows 10/11 x64，16 逻辑核心；`rustc 1.96.1`（产品 pin）/ `stable 1.99.0` / `1.99.1`（NSH 需要 ≥1.97）；Android 设备 PJZ110（`b82634a`，arm64-v8a，Android 16/API 36）；Android SDK 含 platforms 35/36/37、NDK 28.2.13676358、JDK 17。

| 路径 | 模板 / 命令 | 结果 | 关键数字 |
|---|---|---|---|
| 纯 TSX | `nsh init hello-ts --template ts` | 成功 | 179 ms |
| 纯 TSX | `nsh build --release` | 成功 | 2.24 s（内部 bundling 15 ms；`bundle.js` 911 B、`bundle.nshc` 1199 B、source map 1464 B） |
| 纯 TSX | `nsh package --target windows` | 成功 | **494,335 ms（8m14s）**，其中 release runner 构建 **7m51s**、打包 503 ms；`hello-ts.exe` **26,476,032 B**，`hello-ts.zip` **11,429,307 B**；生成 `hello-ts.iss`，因未装 Inno Setup 6 未生成 `-setup.exe` |
| 纯 TSX | 启动 Windows 包 | 成功 | 窗口显示 `0` + `Tap`，截图 `target/evidence/nsh-m0/hello-ts-win.png`（Win32 `PrintWindow` 抓取，外框 1216×839） |
| 纯 TSX | `nsh package --target android --abi arm64-v8a --run` | 成功 | **35,315 ms**（含启动）；APK **22,610,525 B**；包名 `com.example.hellots`；设备启动成功，截图 `target/evidence/nsh-m0/hello-ts-android.png`。有警告：`the app's own library did not build, so it has the prebuilt one, with every native feature: building libnsh.so for arm64-v8a failed`（沿用预构建全功能 runtime，APK 偏大；推测根因同 §8.2 第 5 条 libclang 缺失，未用 hello-ts 重跑复核） |
| TSX + Rust（mixed） | `nsh init hello-mixed --template mixed` | 成功 | 265 ms（`ext/hello-mixed-native`：`nsh-core 0.10.0`） |
| TSX + Rust（mixed） | `nsh package --target windows` | 成功 | **609,973 ms（10m10s）**：nshm crate 1m21s + App.tsx 12 ms + release runner 8m45s + 打包 1.1 s；`hello-mixed.exe` **32,434,176 B**、`hello-mixed.zip` **23,883,598 B**（含 `nsh/` 资产与 `dxcompiler.dll`） |
| TSX + Rust（mixed） | 原型 `nsh`（`audiolink-nsh-bridge` 依赖真实 `audiolink-types`） | 成功 | `nsh check` 通过；`nsh test` 2/2 通过；Windows/Android 构建与真机运行见 §4.4 与 §7 |
| 纯 Rust | `nsh init hello-rust --template rust` | 成功 | 265 ms（`src/lib.rs` 根组件 `App`，`nsh-core`/`nsh-base` 0.10.0，无 QuickJS） |
| 纯 Rust | `nsh package --target windows` | 成功 | **1,202,208 ms（20m02s）**：crate 3m16s + Windows runner 16m23s + 打包 745 ms（与另外两个 Rust 构建并发时测得，耗时偏高）；`hello-rust.exe` **18,501,632 B**、`hello-rust.zip` **18,172,122 B**；无 QuickJS 的 exe 比 mixed 小约 14 MB |
| 纯 Rust / mixed | 是否调用现有 core / crates.io | 已验 | mixed nshm 与纯 Rust 模板均从 crates.io 取 `nsh-core/nsh-base 0.10.0`；原型 nshm 另以 path 依赖 `audiolink-types`（Windows runner 编入并运行）。详见 §4.1 |

> 说明：三种 Rust 参与的 runner 首次打包都会在本机重新编译 NSH 运行时（release），耗时以“分钟到十分钟”计；纯 TSX 的 Windows 打包同样在本机编译了 release runner（7m51s），**并非**文档描述的“零 Rust 预构建直搬”体验——文档说 TSX 的 release runner 用预构建 runtime 并按需链接，但本机首次打包实际触发了本机构建。若后续使用 `huacnlee/cargo` 或缓存 target 可能改善，M1 需确认 CI 缓存策略。

### 3.2 三条开发路径对比与推荐

| 维度 | 纯 TSX（QuickJS） | TSX + Rust（`ext/` nshm） | 纯 Rust |
|---|---|---|---|
| UI 开发与热更新 | 最好：TSX 改动秒级 HMR | 最好：TSX HMR；Rust 改动重编重启 | 较慢：所有 UI 改动重编 |
| 构建/产物 | 快（构建 2.2 s），包最小（Windows zip 11.4 MB；Android arm64 APK 22.6 MB 预构建 runtime；本地自编 libnsh.so 时更小） | 中：nshm 首次 ~1m21s；Windows 总 ~10m（首编）；Android 首次 11m22s（自编 libnsh.so 11m14s），增量 6.4s/3.0s；原型 APK 13.4 MB / Windows zip 23.9 MB（见 §7） | 中/慢：无 QuickJS；runner 链接整个 crate，首编与 mixed 同量级（实测 20m，受并发构建影响）；Windows exe 18.5 MB / zip 18.2 MB |
| 调用现有 Rust core / crates.io | 不能直接调（只能走 host/自定义原生模块） | 可直接 path/Cargo 依赖现有 core crate 与 crates.io；M0 已验证 `audiolink-types` | 可直接依赖；root 即 Rust |
| UI 能力 | 全套 NSH 元素 + `nsh/base` + Canvas/图形 | 同左 + 可在 Rust 导出组件/模块/类与信号 | 同左，但需用 Rust builder 写 UI |
| 原生/平台能力 | 依赖宿主或 nshm；独立 Android 受 NSH 能力限制 | 同左，Rust nshm 可 JNI、构建脚本、平台 crate | 同左，Rust 全权 |
| 音频/网络实时路径 | 必须下沉到原生模块；JS 不适合音频实时路径 | 核心留在 Rust nshm，TSX 只做低频遥测显示 | 核心直接同进程 |
| 开发复杂度 | 最低 | 中：需维护 TS↔Rust 声明与 nshm 构建 | 较高：UI 迭代慢、组件生态弱于 TSX |
| 适合 AudioLink 程度 | 原型/嵌入 UI 可用；无法承载引擎 | **综合最优**：UI 保持高迭代，core 直接复用 | 引擎强但 UI 成本高；适合作为“无 JS 运行时”的备选 |

**推荐：TSX + Rust（mixed）**。理由：
1. AudioLink 内核已经是 Rust，且桌面/Android 两条产品线都需要同一套内核；nshm 这条路能在同一个 app 内直接链接 `core/crates/*`，无需 HTTP/JSON 桥或把逻辑重写进 JS。
2. 新界面要按 apple-design-skill 重做，TSX 的组件迭代与热更新收益最大；`nsh/base` + Tailwind + theme tokens 能落地设计基线。
3. Android 上 UI 通过 `nsh.aar` 嵌入现有 Kotlin 宿主时，TSX bundle 可独立热替换/OTA，而 Kotlin/Java 服务与音频继续不动；mixed 路径同时给独立 Windows app 和 Android 嵌入两种交付留了同一套 UI 代码。
4. 纯 Rust 并非不可行（正式产品可去掉 QuickJS、包更可控）；M1 若实测 TSX 桥接开销或安全/包体不可接受，可保留同一套 Rust 模块边界切换为纯 Rust UI，成本主要在 UI 层。

**待实测并建议 M1 先验证的取舍**：mixed 路径在 Android 独立 APK 上的 Rust 交叉编译时间/产物大小（§4.4 原型已实测：首次 11m14s 编 `libnsh.so`、APK 13.4 MB，增量 6.4s）；以及 `audiolink-engine` 全量依赖（tokio/quinn/opus-rs/wasapi/ring）与 NSH 平台 crate 的链接兼容性（M0 已做 `cargo check` 依赖图探针，Windows/Android 均通过；但未在 NSH runner 真正链接运行；见 §4.1 与 §9）。

## 4. NSH 能力边界逐项核对

### 4.1 现有 Rust 内核接入 NSH

| 问题 | 结论 | 证据/说明 |
|---|---|---|
| `core/crates/*` 能否作为库接入 NSH Windows 运行器 | **部分实测通过（types）；engine 全量未验** | 原型 `nsh/ext/audiolink-nsh-bridge` 用 `audiolink-types = { path = "../../../core/crates/audiolink-types" }`，`nsh check` 通过并成功被 Windows runner 编译（`nsh 0.10.0` 原生 nshm 机制，见 nsh.dev `/docs/nshm.md#an-apps-own-rust-ext` 与 `/docs/rust.md`）。全量 `audiolink-engine/audio/net` 未在 M0 链接；依赖方向与 Windows 平台线程需 M1 验证。 |
| 能否接入 Android 运行器 | **types 已在原型 Android 运行器实测执行；engine 全量未验** | NSH mixed app 的 Android 产物为 ABI 自构建 `libnsh.so`（含 nshm crate，见 `/docs/packaging.md#android`）；原型设置 `android.targetSdk 36` / `minSdk 26` 并打包成功，真机“接收”页底部显示由 `audiolink-types` 生成的协议常量（`ALP/2 v2.1 · QUIC 58290 · UDP 58280 · mDNS _audiolink._udp.local.`），证明 nshm 在 Android 侧真实执行（§7）。`audiolink-engine` 的 Android 交叉编译在现有 Gradle/cargo-ndk 链路已存在，且 `cargo check --target aarch64-linux-android` 依赖图探针通过；但 NSH runner 内真实链接运行仍需 M1 验证。 |
| Android 现有 UniFFI/JNA 桥保留还是改为进程内 Rust 调用 | **建议过渡期保留** | 独立 NSH APK 走进程内 Rust 调用需要重做 Kotlin `AudioLinkService`/音频 I/O；嵌入 `NshView` 方案保留现有 Activity/Service/UniFFI 最稳。长期可让 NSH 的 Rust nshm 进程内直接调用 `audiolink-engine`，把 Kotlin 侧缩为纯音频 I/O 与系统服务（通过 JNI/`host` 通道），但这属于 M3+ 的决策，非 M0 已验能力。 |
| crates.io 依赖 | **已验（在 NSH runner 内）** | 原型 nshm 使用 `nsh-core = "0.10.0"`（crates.io）同时依赖 path crate；`nsh check`/打包成功（日志见 §7）。混合模板的 `hello-mixed-native` 同样从 crates.io 取 `nsh-core`。 |
| 依赖图共存探针（engine + audio） | **Windows 与 Android `cargo check` 均通过** | 临时探针 crate（非 NSH app）同时依赖 `nsh-core 0.10.0` + `audiolink-engine` + `audiolink-audio` + `audiolink-types`：Windows `cargo check`（rustc 1.99.1）**2m16s 通过**；Android `aarch64-linux-android` **1m59s 通过**（需把 NDK 的 `toolchains/llvm/prebuilt/windows-x86_64/bin` 加入 PATH 并设 `CC_aarch64_linux_android=aarch64-linux-android26-clang.cmd`，否则 cc-rs 报 `failed to find tool "clang.exe"`；两次均仅 core 既有 `fetch_update` deprecated warning）。证明 `wasapi 0.24` / `windows 0.62` / tokio / quinn / opus-rs / rustls-ring 与 NSH 依赖图可共存于同一编译单元。**注意：这只是 `cargo check` 依赖兼容，不等于 NSH runner 真正链接并运行音频链路（仍未验）。** |

### 4.2 Android 能力边界

NSH 文档事实（`/docs/android.md`、`/docs/native-components.md`、`/docs/packaging.md`、`/docs/nshm.md`、`/modules/nsh-mobile.md`、`/docs/embedding.md`）：

| 能力 | NSH 提供 | 本次实测/结论 | 风险 |
|---|---|---|---|
| 原生视图/JNI 互操作 | `NshView`（`FrameLayout`，`nsh.aar`）；`registerComponent` 原生组件；Rust 侧 `nsh-platform-android` 提供 `permissions`、`activity::start_for_result`、`proxy::implement`（Java 接口动态代理）、`receiver::register`、`notifications::set_foreign_handler`、`set_runtime`；`ndk_context::android_context()` 在首个 `NshView` 创建时注入 | 文档结论；未在 M0 写 JNI 代码验证 | 中 |
| 运行时权限 | `nsh::permissions::request(&["android.permission.RECORD_AUDIO"])`，状态 `Granted/Denied/Undeclared`；`nsh.json` `android.permissions` 声明 | 文档结论；原型已声明 `ACCESS_WIFI_STATE`、`CHANGE_WIFI_MULTICAST_STATE`（打包见 §7），未发权限请求 | 低 |
| 前台服务（`mediaPlayback` / `microphone` / `mediaProjection`） | **无内置 API**。可用 `nsh.json` `android.application` 加 `<service>` 清单项，用 `android.libraries` 携带自写 Java/Kotlin 编译出的 jar/dex（或 nshm `[package.metadata.nsh].android.application/libraries`），Rust 通过 JNI 启动；独立 NSH app 的 Activity 固定为 `com.longbridge.nsh.AppActivity` | **未验**；已有产品的 `AudioLinkService` 同时声明 `mediaPlayback|connectedDevice|microphone|mediaProjection` 四种类型，独立 NSH app 需整体迁移并补 Java 服务类 | **高** |
| MediaProjection 采集 | 无内置 API；需 Activity 结果回调（`nsh::activity::start_for_result` + `MediaProjectionManager`）与 Android 14+ `FOREGROUND_SERVICE_MEDIA_PROJECTION` 前台服务；每次会话需用户授权 | **未验**；嵌入 `NshView` 可直接沿用现有 `MediaProjectionRequestActivity` 与采集代码 | **高** |
| 低延迟 AudioRecord / AudioTrack | NSH 的 `Sound`/`AudioPlayer` 只是短音效与媒体播放（Android `SoundPool`/`MediaPlayer`，见 `/modules/nsh.md#sound`），**不是**低延迟全双工/采集的替代；无内置 `AudioRecord`/`AudioTrack` API | **未验**；需保留 Kotlin `LowLatencyPlayer`/`AudioRecordSupport`/`SystemLoopbackCaptureSource`（经 `NshView` 嵌入或 Java library + JNI 桥） | **高** |
| 通知 | `POST_NOTIFICATIONS`（Android 13+；声明 `notifications` capability 时 `nsh package` 写清单）；`Notifications.show/requestPermission`、`on("press")`、`setForeignHandler` | 文档结论；前台服务的常驻通知仍由自有 Service 负责 | 中 |
| 应用更新安装 | `nsh/updater` 在 Android **只检查并给出链接**，`canInstall=false`，不负责下载安装 APK（`/docs/app-updates.md`）；独立 APK 由 `nsh package` 产出 debug 或 release keystore 签名 | **未验**；现有 Android 自更新（docs/61，FileProvider + `REQUEST_INSTALL_PACKAGES` + 用户确认）不能直接被 NSH updater 替代；嵌入方案可保留 | 中 |
| 返回键/生命周期 | `BackHandler`（`press`/`progress`）、导航栈自动 pop；打包 app `configChanges` 处理旋转/主题/密度等，`NshView.handleBack()`；`NshView.destroy()` | 文档结论；原型真机实测按返回键离开 NSH `AppActivity`（回到前一 task）；`BackHandler`/导航栈拦截、旋转、后台恢复未逐一测（M1 验证） | 低 |
| 打包 | `nsh package --target android` 自组 APK（`aapt2/zipalign/apksigner`，无 Gradle）；默认 `targetSdk 35`，可设 36/37；ABI 默认 `arm64-v8a`+`armeabi-v7a`，`--abi arm64-v8a` 单 ABI | **TSX 已实测**（35.3 s，22.6 MB，`com.example.hellots` 在 PJZ110 启动）；**mixed 原型已实测**（首次 11m22s / `libnsh.so` 11m14s，APK 13.4 MB，`com.gotkicry.audiolink.nsh` 在 PJZ110 启动并完成交互，见 §7） | 低/中 |

### 4.3 Windows 能力边界

| 能力 | NSH 提供 | 结论/证据 |
|---|---|---|
| WASAPI 采集/渲染复用 | NSH 不管音频引擎；`audiolink-audio` 的 `cfg(windows)` WASAPI 代码（`wasapi 0.24` + `windows 0.62`）可在 Rust nshm/runner 里继续编译运行 | **未验**（M0 未把 `audiolink-audio` 链入 NSH）；需 M1 实测 COM 初始化、线程亲和（现有实现把 WASAPI 放独立音频线程，与 NSH Win32 主线程解耦，理论上兼容） |
| 标题栏/窗口控制 | `<Window titleBar={{style:"hidden"}}>` + `<TitleBar>`（`nsh/base`），`windowControl`/`windowResize`、`windowDrag`，Windows 保留系统 caption buttons/吸附布局 | 文档与原型使用（原型 Windows 截图显示自绘 TitleBar 与原生最小化/最大化/关闭，见 §7）；`windows.md › Best practices` 提醒避免自绘窗口框架，NSH 的 `TitleBar` 仍用系统控制按钮，是折中 |
| 托盘/后台 | `Tray.set({icon, tooltip, title, menu, onClick})`；`Window` 关闭后是否退出由 `application.quitMode` 控制；`notifications` toast + 任务栏 badge | 文档结论；未实测托盘图标显示/菜单/后台驻留 |
| 单实例 | `nsh.json` `"singleInstance": true`：Windows 命名 mutex + 第二实例把参数/工作目录经 `WM_COPYDATA` 交给运行中窗口，`Application.on("secondInstance")`；`nsh run` 不走该逻辑 | 文档结论；原型已配置但未做双开验证（M1 验证） |
| 安装包/自动更新 | `nsh package --target windows` 产出目录、`.zip`、`.iss`，装 Inno Setup 6 则生成 `<Name>-setup.exe`（当前用户安装到 `%LOCALAPPDATA%\Programs\<Name>`，含卸载项/登录项清理）；`nsh/updater` 支持 GitHub Releases 或自建 HTTPS + 签名 `latest.json`，桌面可下载替换并重启/退出时安装；也支持 TSX OTA（`.nshpkg`） | 打包已实测（无 Inno Setup，未产出 setup.exe）；更新未实测。现有 Tauri updater 的签名/发布流程需迁移到 NSH 的 Ed25519 manifest 体系或保留自研更新逻辑 |
| 日志 | `nsh.json` `logDir` / `dataDir`；桌面打包 app 写 `app.log` 轮转；`log_file()`/`process.logFile`；开发时日志在终端。Android 无内置日志文件 | 文档结论；产品需保留 `tracing`/日志导出能力，可由 Rust 侧自写文件与导出 |
| 窗口状态/设置存储 | `Store`/`Storage`（TSX `Storage`、`nsh_core::data_dir()`），窗口状态/位置未发现内置 `window-state` 插件（Tauri 现有 `tauri-plugin-window-state` 需自行持久化 `Window.state()`） | 文档结论；`nsh/desktop` 有 `WindowRef.state()`、`setBounds`，未验持久化细节 |
| 字体/输入法 | Win32 + Direct2D + DirectWrite，输入用 `RichEdit, TSF`；中文输入法组合不触发提交；系统文本缩放/Reduce motion/深色模式跟随系统 | 文档结论；未在 M0 做 IME 测试 |
| 无障碍 | UI Automation；文档明示 alert dialogs 与 toasts 不暴露 | 文档结论；原型给 Canvas/导航加了 label/role，未用屏幕阅读器实测 |
| WebView | Windows 11 有 WebView2 Runtime 即可；NSH `WebView` 支持 | 无需（AudioLink 无远程 Web 管理页，见 `00-overview.md` 边界） |

### 4.4 M0 原型实测（`nsh/`）

- `nsh check`（wrapper）：通过。`audiolink-nsh-bridge` 的 Rust `#[module]` 导出生成 TS 声明为 `Bridge.protocolConstants()`（Rust `protocol_constants` 自动转 camelCase；`nsh check` 首轮抓到命名/类型问题已修）。检查耗时 ~1.8 s（增量）。
- `nsh test`（headless，两个用例：桌面 1100×720 暂停/恢复广播、手机平台切接收并模拟接收）：**2 passed, 0 failed**；首次 920,198 ms（runner 构建 9m47s），只改 TSX 后增量 11.4 s。
- Windows 打包与运行（mixed + audiolink-types）：首次 540,582 ms（runner 8m57s），产物 `nsh/.nsh/out/AudioLink NSH/`（exe 32,400,384 B）与 `AudioLink NSH.zip`（23,887,089 B，最后一次增量打包后大小；首次 23,887,156 B）；只改 TSX 后增量重打包 2,964 ms；截图 `target/evidence/nsh-m0/proto-win.png`（系统深色模式，内容完整，中文正常）。
- Android 打包与真机运行（`com.gotkicry.audiolink.nsh`，独立包名）：首次 681,909 ms（`libnsh.so` 11m14s；需 `LIBCLANG_PATH`+NDK clang，见 §8.2）；APK 13,361,840 B；增量重打包 6,445 ms；真机四张截图与 `uiautomator` 视图树见 §7。
- **Android 上真实执行了 nshm**：真机“接收”页底部显示 `协议常量来自 audiolink-types：ALP/2 v2.1 · QUIC 58290 · UDP 58280 · mDNS _audiolink._udp.local.`，即 Rust `Bridge.protocolConstants()` 在 Android runner 中被调用并返回值（§7 截图）。
- `nsh/theme.json` 主题在 `nsh check`/打包时无 unknown class 警告（若出现会在构建输出打印 `warn nsh::build ... unknown class`）。
- **Android 原生视图证据**：`uiautomator dump` 抓到的视图树包含 `android.widget.ScrollView`、`android.widget.ImageView`（Signal Ribbon Canvas）、`android.widget.Button`（主按钮/底部 tab）与文本节点，确认 NSH 使用原生 Android 视图而非 WebView；文件见 `target/evidence/nsh-m0/android-uiautomator-*.xml`。

## 5. AudioLink → NSH 迁移架构方案

### 5.1 目标仓库/工程布局

```text
AudioLink/
├─ core/crates/*                 # 不变：协议/音频/网络/发现/身份/引擎/FFI，唯一事实来源
├─ desktop/                      # 过渡期冻结：Tauri 2 壳 + React UI，不再新增功能
├─ android/                      # 过渡期冻结 + M2 嵌入宿主：保留 Kotlin Service/音频/UniFFI/自更新
├─ nsh/                          # 新增 NSH 工程（独立 Cargo workspace，不在根 members 内）
│  ├─ App.tsx / src/ / theme.json / locales/
│  ├─ ext/audiolink-nsh-bridge/  # nshm：TSX 与 core 之间的类型化接口（M0 仅 types 常量）
│  ├─ tools/nsh.ps1              # 规避根 .cargo/config.toml 的启动包装
│  └─ rust-toolchain.toml        # 1.99.1（NSH crates 要求 ≥1.97），不改根工具链
├─ docs/79-nsh-migration-m0.md   # 本文
└─ .github/workflows/release.yml # M0 不改；M1 再评估新增独立 nsh CI 或并行 job
```

- **共存策略**：M0–M3 旧 `desktop/`、`android/` 保持可构建可发布；NSH 原型/新壳在 `nsh/` 独立演进。Android 最终形态是 `android/` 继续作为宿主，仅把 Compose UI 区域换成 `NshView` 并加载 `nsh` 构建的 bundle（`app/src/main/assets/nsh/`）；Windows 最终由 `nsh` 打包产物替换 Tauri 安装包。
- **根 Cargo workspace 不改**（`members = ["core/crates/*", "desktop/src-tauri"]`），避免 `cargo fmt/clippy/nextest/test` 门禁回归；`nsh` 自带 `[workspace]`（ext crate Cargo.toml 内）与独立 `target/`。
- **名称/包名**：产品壳保留 `AudioLink` 显示名；Android 嵌入沿用 `com.gotkicry.audiolink` 与现有签名（升级安装）；独立 NSH 原型/试验包必须使用不同 application id（当前 `com.gotkicry.audiolink.nsh`）。Windows 安装目录/Inno AppId 由 `nsh.json` `id` 决定，正式切换时需决定保留旧 AppId 以覆盖升级还是并存过渡（判断：过渡期并存用新 id 更安全，切换时提供设置/身份迁移）。

### 5.2 分层与模块边界

```text
┌───────────────────────────────────────────────────────────────────────┐
│ UI 层（TSX：App.tsx / src/screens / src/ui）                          │
│  设计 tokens(theme.json) · i18n · 视图状态(signal) · 无障碍语义       │
└───────────────▲───────────────────────────────────────┬───────────────┘
                │ 低频状态/命令（Rust Signal / 模块函数，类型由 #[native_module] 生成）
┌───────────────┴───────────────────────────────────────▼───────────────┐
│ nshm 桥接层（ext/audiolink-nsh-core，Rust；M1 起）                     │
│  EngineHandle · 事件订阅 · 遥测快照 · 设备/会话视图模型 · 设置           │
└───────────────▲───────────────────────────────────────┬───────────────┘
                │ 进程内调用                           │ 平台边界
┌───────────────┴───────────────────────────────────────▼───────────────┐
│ AudioLink core（core/crates/*，不改）                                  │
│  engine(状态机/会话/同步组/遥测) → audio(Opus/抖动/混音/重采样)           │
│  → net(quinn QUIC/ALP/2) · discovery(mDNS/UDP) · identity(自签证书)     │
└───────────────────────────────┬───────────────────────────────────────┘
        Windows：WASAPI（audiolink-audio cfg(windows)，独立音频线程）
        Android：现有 Kotlin AudioRecord/AudioTrack/MediaProjection ← JNI/host 通道
                 现有 Kotlin AudioLinkService（FGS 四类型）与通知
        存储/日志：nsh_core::data_dir()/log 或沿用现有配置目录（一次性迁移）
        更新：Windows nsh/updater（签名 manifest）；Android 保留现有 APK 自更新
```

模块边界：
- **音频采集/播放**：Windows 继续用 `audiolink-audio::wasapi`；Android 保留 Kotlin `capture/*` 与 `audio/*`（`LowLatencyPlayer`、`AudioRecordSupport`、`SystemLoopbackCaptureSource`、`MediaProjectionRequestActivity`），通过嵌入 `NshView` 的 host 通道或 nshm JNI 与 UI/引擎交互；**不要把采集/播放搬进 QuickJS**。
- **网络/发现**：全部留在 Rust core（QUIC 数据报/控制流、mDNS、UDP 广播兜底）；NSH 的 `fetch`/WebSocket/TCP capabilities 不管 QUIC/UDP，Rust 侧继续直接使用 sockets；Android 网络权限由宿主 manifest 声明（现有已含 `INTERNET/ACCESS_NETWORK_STATE/ACCESS_WIFI_STATE/CHANGE_WIFI_MULTICAST_STATE`）。若使用 TSX 的 `net.connect` 需 `capabilities.network.sockets`（本方案不需要）。
- **设置/存储**：桌面 `nsh.json` `dataDir` 指向现有 `%APPDATA%\AudioLink`（或 M1 读旧 `config.json` 后迁移）；Android 保留现有 DataStore/filesDir 配置（宿主）；身份文件（证书/私钥）继续由 `audiolink-identity` 管理，桌面注意私钥保护（DPAPI/文件权限）；NSH `Storage` 只用于 UI 级偏好（如 locale、窗口状态）。
- **遥测/诊断**：引擎指标（`StreamStats` 等）**不改 wire schema**；NSH 端通过 nshm 导出的进程内快照/事件读取（遵循 `02-architecture.md` 的独立出口先例，不向冻结帧追加字段）；高频音频电平可用 `AnimatedRef`/Canvas 或在 Rust 侧降采样到 UI；日志用 Rust `tracing`/`log` + NSH 日志目录，保留现有导出/脱敏口径。
- **更新**：Windows 用 `nsh/updater` 或保留自研更新（二者择一，M3 决策）；Android 保留 docs/61 自更新；NSH OTA 只用于 TSX bundle（如果未来采用）。
- **本地化**：沿用现有中英双语口径；NSH `locales/` + `nsh/i18n`（`locales/app.yml` 原型已建 zh-CN/en），数字/时间 `Intl`；系统文案（无障碍状态词）随 `setLocale` 切换。

### 5.3 迁移阶段、验证产物与回滚

| 阶段 | 范围 | 可验证产物 / 出口条件 | 回滚方式 |
|---|---|---|---|
| M0（本项） | 可行性 + 方案 + 原型 | 本文件、`nsh/` 原型、Windows/Android 证据；不改产品 | 无产品变更；删除分支即可 |
| M1 | Windows NSH 新壳接入真实 core（只读遥测 + 采集/播放自环/单链路） | `nsh/ext/audiolink-nsh-core` 链接 `audiolink-engine/audio/net/discovery/identity`；Windows 真 WASAPI 采集→本机/第二节点播放；实测延迟/启动/内存/8h soak 入口；`nsh run`/`package` 可复现 | 旧 Tauri 桌面仍在，继续可发布；NSH 产物仅内部试用（独立 id） |
| M2 | Android 嵌入 `NshView` 替换 UI 外壳 | `android/` 引入 `nsh.aar`，`NshView.loadAssetBundle("nsh")`；`host.call/on` 暴露现有 Service/UniFFI 状态与命令；PJZ110 实测：接收/发送/系统内录（MediaProjection 授权）/麦克风权限/通知/FGS 保活/返回键/旋转/自更新仍工作；旧 Compose 页面可经 feature flag 回退 | 保留 Compose 页面与开关（或上一版 APK）；同一 applicationId + 签名可升级回旧 UI |
| M3 | Windows NSH 壳替换 Tauri 发布 | 托盘、单实例、自启、更新（签名 manifest）、安装/卸载、日志导出、中英文、窗口状态、通知与 JS 对齐；发布签名（signtool）；旧 Tauri 版本作为回滚包 | 回滚发布上一版 Tauri 安装包；数据目录兼容 |
| M4 | Android 引擎进程内化评估（可选） | 评估 nshm 直接链接 `audiolink-engine` 是否省掉 UniFFI 层（保留 Kotlin 音频 I/O 经 JNI）；对比延迟/包体/复杂度后再决定 | 保留 UniFFI 路径，不强制切换 |
| M5 | 下线旧壳/文档收口 | 删除或归档 `desktop/`、Compose UI，`DESIGN.md` 挂历史说明指向新设计文档；更新 CONTRIBUTING/CI | 以 Git 历史与旧 tag 回退 |

**跨端兼容与契约变更（单列）**：
- **ALP/2 线协议零变更**：`PROTO_VERSION 0x0201`、数据报头 24 B、控制帧、`postcard` 严格解码、`StreamStats` 等冻结 schema、golden vectors 全部不动；NSH 只是新的 UI/壳，新旧客户端（Tauri/Compose ⇄ NSH）共用同一 core crate 与同一协议版本，可互通。
- **发现/身份/端口零变更**：QUIC 58290、UDP 发现 58280、mDNS `_audiolink._udp.local.`、TLS 1.3 自签证书与指纹身份不变；`nsh.json` 不声明会改变这些行为的网络能力。
- **M0 必须做的跨端契约变更：无。**
- **未来唯一需要变更的情形**：若 UI 需要 core 尚不提供的新控制指令或观测值，先评估能否走进程内 `Engine` 独立出口（先例 `depth_drops`）或 Android host 通道；确需改 wire 时必须单独立项、三端同步并更新 golden vectors，**不得夹带在 NSH 迁移 PR 中**。Android 嵌入阶段 `NshView` 的 host 通道属于壳内私有 JSON 协议，不是 ALP/2，需单独版本化且不跨端影响线格式。
- **升级/回滚兼容**：Windows 新旧壳共存期用不同 app id 避免安装冲突（数据迁移需显式一次）；Android 嵌入方案沿用同一 `applicationId` 与签名，保证旧版 APK 与新 UI APK 可互相升级回滚，`allowBackup=false` 与身份文件迁移需在 M2 验证。

### 5.4 “整个架构是否值得/必须颠覆”的判断

- **内核架构不需要颠覆，也不应该重写。** Rust core 的分层（types→proto→audio/net/discovery/identity→engine→ffi）与 ALP/2 已验证，Android/Windows 共用同一内核是资产；迁移风险集中在 UI 壳与平台集成，而非 core。
- **UI 壳与交互层值得换。** 旧 Fluent 2 + Tauri/WebView + Compose 双实现造成两套 UI 代码与双倍维护；NSH 用同一套 TSX + 原生视图/系统文本/IME/无障碍，且能直接嵌 Rust，这与 AudioLink“Rust 内核 + 两壳”的结构匹配。Windows 上独立 NSH app（Win32/Direct2D，无 WebView 运行时依赖）明显轻于 Tauri；Android 嵌入 `NshView` 可逐步换 UI 而不动最难的 Service/音频。
- **“整个架构颠覆”的代价被低估的部分**：NSH 仍是 v0.10.0 年轻项目（文档/API 仍在快速变动；本机已踩到 MSRV 与 Cargo config 两个集成坑）；Android 独立 app 缺少 FGS/MediaProjection/低延迟音频/自更新安装能力；首次 release 构建 8–10 分钟；无内置截图/日志导出/窗口状态等产品级配套。因此结论是 **渐进式换外壳（Windows 先行、Android 嵌入过渡），不是一次性重写**；M1 的 audio/engine 实测是继续投入的 go/no-go 闸门。

## 6. Apple 风格设计基线（按 apple-design-skill，Design improvement mode）

> 依据说明：`C:\Users\liuzh\.agents\skills\apple-design-skill\references\hig\` 下 124 个 Markdown 文件（SKILL 所称 123 页 Apple HIG 原文 + 1 个 curated `liquid-glass.md`）均存在，**没有缺失**，本基线实际读过 `accessibility.md`、`layout.md`、`typography.md`、`color.md`、`dark-mode.md`、`materials.md`、`liquid-glass.md`、`buttons.md`、`sidebars.md`、`toolbars.md`、`motion.md`、`writing.md`、`playing-audio.md`、`privacy.md`、`windows.md`、`branding.md`、`designing-for-ios.md`、`designing-for-macos.md`，以及 `cross-platform.md`、`tokens.md`。引文均按 `file.md › Heading`；标为“判断/建议”的是本方案选择，不是 Apple 原文。按 `tokens.md › Color`：Apple 不提供系统色 hex 文本（hex 为图片），下文的 hex 是**本方案选定值**，对比度按 WCAG 公式用 `nsh/tools/contrast.mjs` 实算。

### 6.1 产品定位与主屏单一职责

**一段话**：AudioLink 是给家庭/小型工作室用的局域网实时音频分发控制台——把 Windows 电脑的系统声音或 Android 手机的声音，低延迟、可选同步地推给同网段的其他设备。使用者常在夜间长时间挂着它，很少盯屏，主要靠余光判断“在推什么、给谁、是否健康”；手机端则随时拿起切换接收/发送。界面不是仪表盘展览，而是**一条持续存在的音频通道的安静状态面板**，只在异常或切换时要求注意力。

- **主 Console 屏（桌面默认“广播”）单一职责**：三秒内回答“现在在推什么、给了谁、链路是否正常”，并让“暂停/开始广播”一键可达。次要任务（设备详情、诊断、设置）渐进展开，不与主状态争焦点（`layout.md › Visual hierarchy`：按重要度排序、渐进披露）。
- **受众与场景**：Windows 主机用户在桌面长时间后台运行；Android 接收端用户单手操作、常在暗环境；两者都需要中英双语、深浅跟随系统、可缩放文字。

### 6.2 紧凑 Token 系统（6 个命名 hex 核心 + 语义别名）

**核心 6 色**（每个都含明暗变体）：

| 命名 token | 角色 | 浅色 hex | 深色 hex | 对比度（实算，见下） |
|---|---|---|---|---|
| `canvas` | 页面底 / 分组背景 | `#F2F2F7` | `#000000` | 非文字图形承载；ink 对 canvas：18.82 / 21.00 |
| `surface` | 卡片 / 分组列表 / 指标单元表面 | `#FFFFFF` | `#1C1C1E` | ink 对 surface：21.00 / 17.01；ink2 对 surface：5.99 / 7.69 |
| `ink` | 主文字 / 主要图标 | `#000000` | `#FFFFFF` | 对 surface 21.00 / 17.01；对 canvas 18.82 / 21.00 |
| `ink2` | 次要文字 / 单位 / 离线状态 | `#636366` | `#AEAEB2` | 对 surface 5.99 / 7.69；对 canvas 5.37 / 9.50 |
| `accent` | 唯一主操作填充 / 选中 / 焦点 | `#0071EC` | `#0974DF` | 白字 `#FFFFFF` 对 accent 4.59 / 4.59；对 canvas 4.12 / 4.58（≥3 非文字） |
| `signal` | “音频在流动/正在接收”的语义绿 + 签名声纹带 | `#1B7F37` | `#4CD964` | 对 surface 5.08 / 9.25；对 canvas 4.55 / 11.42 |

**语义别名（同属主题文件，服务于状态/可读文本，避免把核心色误用）：**

| 别名 | 用途 | 浅色 | 深色 | 对比度（实算） |
|---|---|---|---|---|
| `accentink` | 可交互文字/选中 tab 文字 | `#0062CE` | `#3F9EFF` | 对 surface 5.77 / 6.11；对 canvas 5.17 / 7.55 |
| `primary-foreground` | 主按钮文字 | `#FFFFFF` | `#FFFFFF` | 对 accent 4.59 / 4.59 |
| `warn` | 网络不稳/重连提示 | `#9A5B00` | `#FFD60A` | 对 surface 5.43 / 12.05；对 canvas 4.86 / 14.88 |
| `danger` | 失败/断开/破坏性 | `#C62F2A` | `#FF6961` | 对 surface 5.47 / 6.03；对 canvas 4.90 / 7.45 |
| `border` | 分隔发丝线（装饰） | `#D1D1D6` | `#38383A` | 不承载正文；焦点/边界靠 accent/文本对比 |
| `ring` | 焦点环 | `#0071EC` | `#3F9EFF` | 对 surface 4.59 / 6.11；对 canvas 4.12 / 7.55（≥3 非文字） |

规则（遵循 `color.md › Best practices`、`color.md › Inclusive color`、`dark-mode.md › Dark Mode colors`）：
- 一个颜色只表达一个意思：**signal 绿只表示“音频正在流动/接收中”**；accent 蓝只用于主操作、选中、焦点；warn/danger 只表达对应状态；状态永远“颜色 + 文字 + 圆点形状”双通道（`color.md › Inclusive color`：不要只靠颜色）。
- 深浅两套各自校准，不是简单反转；所有正文/小字 ≥4.5:1（本表全部 ≥4.55），大号/非文字 ≥3:1。
- **不提供 app 内深浅切换开关**，跟随系统（`dark-mode.md › Best practices`：避免 app-specific appearance setting）。这是对现有 AudioLink 设置项的一处有依据的移除（判断：若产品必须保留手动主题，至少默认 “跟随系统”，并在 M1 与 owner 确认）。
- 玻璃/材质：`liquid-glass.md › The two layers` 与 `materials.md › Liquid Glass` 明确 Liquid Glass 只属于功能层（导航栏、工具栏、浮层），**不进入内容层**；Android 上模糊代价高且平台语言不同（`liquid-glass.md › Cross-platform translation`）。本基线内容层全部不透明（canvas/surface），不用卡片玻璃、不用渐变、不用阴影堆叠；浮层（菜单/Sheet/对话框）若在 M1 使用可保留系统材质/轻模糊，但不在内容卡片上使用。`materials.md › Liquid Glass` 的 35% 暗化层只适用于“clear”变体覆盖明亮媒体，本基线不采用 clear 变体。

### 6.3 字体与字号阶梯

依据：`typography.md › Ensuring legibility`（默认/最小字号：iOS/iPadOS 17/11 pt，macOS 13/10 pt；小字避免 Ultralight/Thin/Light）、`typography.md › Using system fonts`（界面用系统字体，不内嵌系统字体）、`tokens.md › Type scale (iOS and iPadOS, default size)` 与 `typography.md › Specifications › macOS built-in text styles`。

- **字体**：系统 UI 字体（`system-ui`：Windows 11 = Segoe UI Variable / Android = Roboto/系统字体）；等宽仅用于对齐数值/协议标识符（`ui-monospace`：Windows Cascadia Mono/Consolas，Android 系统等宽）。不引入展示衬线体；品牌感放在签名元素而非字体（判断）。
- **字号（两层：桌面 macOS 口径 / 手机 iOS Large 口径，单位 pt，与 NSH style `fontSize/lineHeight` 同值）**：

| 语义角色 | 桌面（macOS 口径） | 手机（iOS Large 口径） | 用途 |
|---|---|---|---|
| `largeTitle` | 26 / 32 · 700 | 34 / 41 · 700 | 主屏标题（“系统声音”/“广播”） |
| `title2` | 17 / 22 · 700 | 22 / 28 · 700 | 关键读数、空态标题 |
| `title3` | 15 / 20 · 600 | 20 / 25 · 600 | 分区标题 |
| `headline` | 13 / 16 · 700 | 17 / 22 · 600 | 按钮/强调正文 |
| `body` | 13 / 16 · 400 | 17 / 22 · 400 | 正文、列表主行 |
| `callout` | 12 / 15 · 400 | 16 / 21 · 400 | 按钮文字、次级说明 |
| `footnote` | 10 / 13 · 400 | 13 / 18 · 400 | 设备详情、版权/说明（桌面 10 在内建 Footnote 范围） |
| `caption` | 11 / 13 · 400 | 12 / 16 · 400 | 徽标、极简辅助 |

- 文字随系统字号缩放（NSH 文本/输入自动缩放；`fontScale()` 可读可测，见 `/docs/device-and-environment.md`）；大字号时布局允许换行/纵向堆叠（`layout.md › Adaptability`：为 Dynamic Type 变化准备布局）。M0 原型用 `src/design.ts` 集中管理以上阶梯（无散落字号）；M1 起用 `nsh.json` 的 theme 数字 token 暴露 `text-*` 步骤以便 `setTheme` 热更新。

### 6.4 布局与线框图

布局原则：`layout.md › Visual hierarchy`（重要内容靠上/前，对齐与分组，渐进披露）、`layout.md › Adaptability › Size classes`（**按可用空间而非设备类型决定布局**）、`accessibility.md › Mobility`（控件尺寸：iOS 44×44 默认、最小 28×28；macOS 28×28 默认、最小 20×20；控件间距同样重要）、`sidebars.md › Best practices`（侧栏最多两级、可隐藏、底部不放关键操作）、`toolbars.md › Best practices`（工具栏项目克制，减少自绘背景与着色）。

**桌面宽屏（≥720pt，默认 1100×720；侧栏 236pt + 主区）**

```text
┌──────────────────────────────────────────────────────────────────────────────┐
│ [TitleBar 40pt] AudioLink │ 广播                            [原型 · 模拟数据]  │  ← 自绘 TitleBar，系统 caption 按钮保留
├───────────────┬──────────────────────────────────────────────────────────────┤
│ 客厅电脑      │  系统声音                                    [ 暂停广播 ]      │  ← LargeTitle 26/32 + accent 按钮 32pt 高
│ 本机主机 ·    │  客厅电脑 · 48 kHz · 立体声 · Opus 160 kbps                    │
│ 192.168.3.10  │                                                              │
│               │  ~~~~~~~ Signal Ribbon（Canvas，128pt，唯一动效）~~~~~~~      │
│ ▸ 广播        │  ● 正在广播给 2 台设备                                        │  ← signal 绿点 + 文案
│   接收        │                                                              │
│               │  ┌ 网络往返 ┬ 丢包 ┬ 缓冲水位 ┬ 欠载 ┐                        │  ← 4 列指标带，无卡片阴影
│               │  │ 12 ms    │ 0.02%│ 40 ms    │ 0     │                        │
│               │  └──────────┴──────┴──────────┴───────┘                        │
│               │  已连接设备                                     2 台          │
│               │  ┌────────────────────────────────────────────────────────┐  │
│               │  │ 客厅音箱    Android 16 · 192.168.3.21  ● 正在接收     │  │  ← inset grouped 列表（surface 14pt 圆角，无边框）
│               │  │ 书房手机    Android 16 · 192.168.3.42  ● 正在接收     │  │
│               │  │ 卧室平板    Android 15 · 192.168.3.77  ○ 未连接       │  │
│               │  └────────────────────────────────────────────────────────┘  │
│               │  协议常量（来自 audiolink-types）…                              │  ← Footnote 10/13 ink2
│               │  M0 原型，音频链路尚未接入；指标与设备为演示数据。              │
└───────────────┴──────────────────────────────────────────────────────────────┘
```

**手机窄屏（<720pt，390×844；单列 + 底部 tab bar）**

```text
┌──────────────────────────────┐
│ status bar（safe area）      │
│ 广播                    [原型]│  ← LargeTitle 34/41
│ 客厅电脑 · 48 kHz · 立体声    │  ← Callout 16/21 ink2
│                              │
│ ~~~~~ Signal Ribbon ~~~~~~   │  ← Canvas 104pt，横向出血到页面内边距
│                              │
│ ● 正在广播给 2 台设备         │  ← Body 17/22
│ ┌──────────────────────────┐ │
│ │         暂停广播         │ │  ← 48pt 高 / 全宽 / accent 10pt 圆角
│ └──────────────────────────┘ │
│ ┌────────────┬─────────────┐ │
│ │ 网络往返   │ 丢包        │ │  ← 2×2 指标格，surface 14pt 容器
│ │ 12 ms      │ 0.02%       │ │
│ ├────────────┼─────────────┤ │
│ │ 缓冲水位   │ 欠载        │ │
│ │ 40 ms      │ 0           │ │
│ └────────────┴─────────────┘ │
│ 已连接设备              2 台  │  ← Title3 20/25
│ ┌──────────────────────────┐ │
│ │ 客厅音箱      ● 正在接收 │ │  ← 行高 ≥56pt；详情 Footnote 13/18
│ │ Android 16 · .3.21       │ │
│ │ 书房手机      ● 正在接收 │ │
│ │ 卧室平板      ○ 未连接   │ │
│ └──────────────────────────┘ │
│ 协议/原型说明（Footnote）    │
├──────────────────────────────┤
│    接收        ● 广播        │  ← tab bar 48pt + safe-area bottom；选中 accentink
└──────────────────────────────┘
```

- 桌面与手机共用 `src/design.ts` 语义字号和 `theme.json` 颜色；布局以 720pt 宽度阈值切换（`layout.md › Adaptability › Size classes` 的思想：按可用空间，而非设备型号；原型用 `windowSize()` 实现）。
- **底部不放关键信息/操作**（`layout.md › Platform considerations › Desktop (macOS)`；`sidebars.md › Best practices`）；手机主操作放在拇指易达的中部/下部（`designing-for-ios.md › Best practices`：重要控件放屏幕中部或底部），原型把它放在声纹带下方、指标之上。
- 侧栏仅一级导航（广播/接收），不放关键动作在底部（`sidebars.md › Best practices`）；主区独立滚动，侧栏不滚。
- 桌面标题栏：`windows.md › Best practices` 建议避免自绘窗口框架；但 NSH 设计指南（<https://nsh.dev/docs/design-guides> `Choose a stable shell`）指出系统标题栏在深色/浅色主题下会出现异色条，推荐隐藏后自绘；折中：**保留系统 caption 按钮与拖拽/双击行为**（`TitleBar`/`windowDrag`），只自绘栏底色与标题内容，不自绘最小化/最大化/关闭按钮。判断：在 Windows 11 上收益大于风险；若 owner 偏好完全系统标题栏，切回 `titleBar.style: default` 即可。

### 6.5 签名元素与动效

- **签名元素：Signal Ribbon（声纹带）**。一条横贯主 Console 的单色（`signal`）电平声纹带，由 Canvas 原生绘制（`Canvas` 的 2D 操作在平台原生画布上重放，见 `/docs/canvas.md`）；待机/暂停时是 `ink2` 的细平线；播放时变成有起伏的绿色声纹。它只属于 AudioLink 的题材——声音在局域网里流动——并把“是否在出声”变成余光可读的形状，而不用再堆一个大数字卡片。**全屏只在这里花“大胆”预算**：其余全部中性色、无渐变、无玻璃卡片、无阴影堆叠。
- **动效**：仅一处——声纹带在“广播中”以约 90 ms tick 轻微流动；暂停/系统 `reduceMotion()` 时立即静止（原型已实现 `reduceMotion()` 停止 timer；`motion.md › Best practices`：动效有目的、可关闭、不承载唯一信息）。按钮/导航用系统/平台的按压与焦点反馈，不加自定义入场动画。`motion.md › Best practices`：高频交互不加多余动效。
- **交互状态**：按钮具备 hover/pressed/disabled/focus-visible（`buttons.md › Best practices`：自定义按钮必须有按压态）；焦点环用 `ring`（2pt accent/蓝），不被 `overflow-hidden` 裁掉（NSH 文档说明 focus ring 永不裁剪）；禁用态保持中性色。原型按钮有 `hover:`/`active:`/`focus-visible:ring-2`；禁用态样式留给 M1 表单接入时补齐。
- **无障碍**：声纹带 `role="image"` + `accessibilityLabel`；tab bar `role="tablist"` + Button `role="tab"`/`selected`；状态同时有圆点形状与文字（`color.md › Inclusive color`）；图标按钮必须 label（`accessibility.md` / `/docs/accessibility.md`）；触控目标手机 48pt 高、桌面 32pt（满足 `accessibility.md › Mobility` 的 44pt/28pt 与 28pt/20pt 底线）。

### 6.6 控件、导航、层级、焦点与文案原则

- **控件**：行为一律来自 `nsh/base`（Button / Input / Switch / Tabs / Select / Menu / Dialog / Sheet / Toast 等），`src/ui` 只包外观与变体，不手搓 pressable 按钮或自管选中的 tab（NSH Design Guides `The app's ui layer` / `Build each ui control on its nsh/base counterpart`）。桌面控件高 28–32pt（默认 32），手机触控目标 ≥48pt 高/≥44×44pt；每屏最多 1 个实心强调按钮，其余中性或次级填充；按钮必须有按压反馈与可见焦点（`buttons.md › Best practices`、`buttons.md › Style`）。图标用单一矢量图标族（含无障碍 label），不以文字字符或 emoji 冒充图标（NSH Design Guides；判断：M1 选 Lucide SVG，M0 原型为避免资源依赖暂用文字标签）。数值用等宽数字/tabular figures 右对齐。
- **导航**：桌面侧栏只承担一级视图（广播/接收），不超过两级、可隐藏、底部不放关键操作（`sidebars.md › Best practices`）；手机用底部 tab bar 承载 2 个平级主导航（接收/发送），设置入口放顶栏/二级页，Tab 只导航不执行动作、不隐藏/禁用；浮层与二级页可预测地返回。系统返回键走 NSH 导航栈/`BackHandler`（Android）。
- **层级**：每屏一个 LargeTitle，分区 Title3，正文 Body，辅助 Footnote；先用字号、间距、分组与对齐建立层级，再考虑颜色或容器（`layout.md › Visual hierarchy`）；不用嵌套卡片，不给每张卡加阴影，强调预算只花在签名元素与唯一主操作上；界面上不出现“开发里程碑/内部状态机/设计说明”（沿用 `DESIGN.md` 既有纪律，原型只保留诚实的“原型 · 模拟数据”标识）。
- **焦点**：桌面全部操作键盘可达，Tab 顺序按阅读顺序；聚焦显示 2pt `ring` 焦点环，任何 `overflow-hidden` 不得裁掉它；浮层打开聚焦首个可聚焦元素、`Esc` 关闭、关闭后焦点归还触发按钮（沿用 `docs/design/README.md` 的实施红线 3）。Android 支持预测性返回与 `BackHandler`。图标按钮也必须有可读名称（`accessibility.md › Speech` 键盘可达要求；`color.md › Inclusive color` 不只靠颜色）。
- **动效**：只保留一处有语义的流动（Signal Ribbon 表示音频正在流动），`reduceMotion()` 时静止；其余仅用平台原生按压/选中过渡，不加装饰入场、无限脉冲或视差（`motion.md › Best practices`）。
- **文案**：按钮用动词说清动作（“暂停广播/开始广播”“模拟接收客厅电脑”），状态用用户可控对象命名，错误给成因与恢复路径，空态给下一步（`writing.md › Best practices`）；中文界面不强行全大写、不加宽字距；设置项说明“打开后会怎样”。

### 6.7 自我批评：通用/模板化自查与移除的配件

**先批评再定稿（SKILL Design improvement mode 步骤 3）**：
1. 初版方案是“大号延迟数字 + 渐变环 + 三张统计卡”的常见监控仪表盘——把这套东西换到任何云服务/下载器都成立，**是默认模板，不是 AudioLink**。已废弃：没有渐变环、没有大数字 hero、没有 01/02/03 标记、没有暖奶油衬线/酸性绿/细线报刊式排版。
2. 第二版把“声波”作为装饰背景铺满，会与文本和状态抢注意力，违反 `liquid-glass.md › Review checklist` 的克制原则和 `branding.md › Best practices`（品牌让位内容）。改为**一条**有明确语义（正在流动/暂停）的 Signal Ribbon，其余安静。
3. 颜色上曾想用绿色做品牌主色/按钮色；但 `color.md › Best practices` 要求一色一义，最终绿色只表示“信号在流动”，主操作/焦点用 accent 蓝。状态色不与品牌装饰混用。
4. 控件形态保持系统与 NSH 熟悉的按钮/列表/底部标签，不发明新手势（`designing-for-ios.md › Best practices`：支持熟悉交互；`cross-platform.md › Conventions to check`）。

**需要从现有界面移除的配件（相对 Fluent/Tauri 旧界面）**：
- 移除五层 Mica/Acrylic 玻璃、壁纸/多色背景自定义（内容层玻璃违反 `liquid-glass.md › The two layers`；Android 模糊代价高）；
- 移除卡片上的左侧色条、状态光晕/halo、嵌套卡片与宽投影（改为无阴影的 inset grouped surface + 发丝线）；
- 移除“一屏多个实心 accent 按钮/药丸标签”的强调通胀（`buttons.md › Style`：一屏 1–2 个 prominent 按钮，原型仅 1 个）；
- 移除面板内重复的页面标题/工具栏文案与装饰性分隔（`toolbars.md › Titles`：窗口标题不要重复 app 名；顶部只留必要定位）；
- 移除设备详情里的全大写缩写/加宽字距（保持 `typography.md` 的系统字体原貌与中文可读性）；
- 移除 app 内主题切换开关（`dark-mode.md › Best practices`），默认跟随系统；若 owner 坚持手动关，作为明确例外记录；
- 移除“总音量”控件，只保留每路本地增益（`playing-audio.md › Best practices`：系统音量决定最终输出，app 调相对混音）；
- 不加入未验证的“品牌插画/启动图”；`branding.md › Best practices`：品牌不要占内容空间，启动屏不是品牌展示位。

**质量底线复查**：
- 响应式：390pt 宽手机与 860–1100pt 桌面两端在原型实现中均可用；≥1.3×/最大字号需 M1 用 `fontScale`/`open` 测试（M0 未做最大字号截图，列入未验）。
- 可见键盘焦点：桌面原型为按钮/导航提供 `focus-visible:ring-2 ring-ring`；未做全键盘走查（未验）。
- 减弱动效：原型 `reduceMotion()` 停止声纹 timer；减弱透明度/增强对比：无玻璃/无透明内容层，天然回退为不透明表面（M1 可在主题增加高对比 variant，未验）。
- 对比度：6 核心色 + 别名全部 ≥4.5（正文）/≥3（非文字），脚本 `nsh/tools/contrast.mjs` 可复算。

## 7. M0 最小可运行原型（`nsh/`）

- 工程结构、命令与身份见 `nsh/README.md`；实际主屏在 `nsh/App.tsx`，设计 token 在 `nsh/theme.json`，签名元素在 `nsh/src/ui/SignalRibbon.tsx`，nshm 桥在 `nsh/ext/audiolink-nsh-bridge/`。
- 原型功能：桌面侧栏（广播/接收）、手机底部 tab（广播/接收）、Signal Ribbon（Canvas 绘制 + 动效，mock 电平）、暂停/恢复广播状态切换、2 台在线 + 1 台离线设备列表（mock）、4 项健康读数（mock）、中英双语（`locales/app.yml`，跟随/切换系统语言由 NSH 负责）、协议常量真实来自 `audiolink-types`、原型声明（不冒充真实链路）。
- 原型证据（原始文件在 `target/evidence/nsh-m0/`，不入库；关键数字如下）：

| 验证项 | 结果 | 证据路径 |
|---|---|---|
| `nsh check`（wrapper） | 通过（增量 ~1.8s） | `target/evidence/nsh-m0/proto-check.log` |
| `nsh test`（headless，2 用例） | **2 passed, 0 failed**（总 920,198 ms 含首次构建；headless runner 构建 9m47s；用例本身 4.0s + 6.0s；`App.tsx` bundle 53,691 B / 17.3 ms） | `target/evidence/nsh-m0/proto-test.log` |
| Windows 打包（mixed + audiolink-types） | **成功，540,582 ms（9m00.6s）**：`App.tsx` 40.0 KB js / 56.8 KB bytecode（24 ms），Windows release runner 8m57s，打包 960 ms；`AudioLink NSH.exe` **32,400,384 B**、`AudioLink NSH.zip` **23,887,089 B**（含 `dxcompiler.dll` 22,462,304 B）；生成 `AudioLink NSH.iss`，无 Inno Setup 6 故未生成 setup exe。只改 TSX 后增量重打包 **2,964 ms** | `nsh/.nsh/out/`、`target/evidence/nsh-m0/proto-win-package.log`、`proto-win-package-incremental.log` |
| Windows 启动截图（系统当前为深色） | 成功：窗口标题 `AudioLink`，外框 1116×729；TitleBar/侧栏/声纹带/指标/设备列表完整，中文文案正常；底部原型脚注在 720 高度首屏折叠线以下，可滚动 | `target/evidence/nsh-m0/proto-win.png`（浅色截图未验） |
| Android 打包（独立包名 `com.gotkicry.audiolink.nsh`） | **成功，681,909 ms（11m22s）**：`App.tsx` 40.0 KB js / 56.8 KB bytecode；`libnsh.so`（arm64-v8a，自编译，非预构建回退）**11m14s**；打包 2.8s；`AudioLink NSH.apk` **13,361,840 B**；debug key 签名；首次失败记录见 §8.2（缺 libclang 时 quickjs-jit-sys bindgen 失败） | `nsh/.nsh/out/AudioLink NSH.apk`、`target/evidence/nsh-m0/proto-android-package.log` |
| Android 增量重打包（仅改 TSX） | **6,445 ms**：bundle 40.0 KB js / 57.0 KB bytecode，打包 2.2s，启动 1.3s（Rust `libnsh.so` 复用缓存） | `target/evidence/nsh-m0/proto-android-package-incremental.log` |
| Android 真机安装/启动/截图（PJZ110，Android 16/API 36） | 成功：启动 `com.gotkicry.audiolink.nsh/com.longbridge.nsh.AppActivity`；中文界面完整；暂停广播（声纹带变灰平线、状态“已暂停 · 连接保持”、按钮“开始广播”）、切到“接收”tab、点击“模拟接收客厅电脑”（“正在接收 客厅电脑”）均实测成功；`uiautomator dump` 可见原生 `ScrollView`/`ImageView`(Canvas)/`Button` 与文本节点 | `target/evidence/nsh-m0/proto-android-broadcast.png`、`proto-android-paused.png`、`proto-android-receive.png`、`proto-android-receiving.png`、`android-uiautomator-*.xml` |
| Android 退出与清理 | 真机按返回键离开 NSH Activity（回到前一 task）；测试后 force-stop 并卸载 `com.gotkicry.audiolink.nsh` 与 `com.example.hellots` 测试包；`adb shell pm list packages` 复核 `com.gotkicry.audiolink` 仍存在 | 本次命令输出（`pm list packages` 仅剩 product 包） |
| 产品包未被覆盖 | `com.gotkicry.audiolink` 始终保留，两个测试包均使用独立包名；原型 APK 卸载后产品包未受影响 | `adb shell pm list packages` 输出 |

## 8. 真实 blocker、风险与未验清单

### 8.1 真实 blocker / 严重风险（按等级）

| 等级 | 问题 | 现状与规避 |
|---|---|---|
| 高 | Android 独立 NSH app 无内置前台服务/MediaProjection/低延迟音频/自更新安装 | 文档结论；建议 M2 用 `NshView` 嵌入现有 Kotlin app 保留这些能力；独立 APK 仅在 M4 后评估。若必须独立，需要写 Java/Kotlin library + JNI 并把 `AudioLinkService` 整体迁移，工作量和回归风险高 |
| 高 | NSH 0.10.0 要求 rustc ≥1.97，产品仓库锁 1.96.1 | 实测 blocker；已用 `nsh/rust-toolchain.toml`（1.99.1）局部规避；产品工作区/CI 不动。M1 需决定是否把 nsh 构建固定到独立 toolchain/CI runner |
| 高 | 仓库根 `.cargo/config.toml` 的 `build.target` 让 NSH describe 产物路径错位 | 实测 blocker；`nsh/tools/nsh.ps1` 从仓库外调用规避。若开发者直接 `cd nsh && nsh run` 会失败；README 已写明 |
| 中 | Rust 参与路径首次 release 构建极慢（Windows 8–10 分钟） | 实测：TSX 7m51s、mixed 8m45s runner；需 CI 缓存（`huacnlee/cargo` 或固定 target cache）与接受首编时长；不影响运行时 |
| 中 | 全量 `audiolink-engine` 尚未在 NSH runner 内链接/实测 | M0 仅验证 `audiolink-types`；Windows COM/WASAPI 线程、Android NDK 交叉编译/链接、`ring`/`wasapi`/quinn 依赖兼容是 M1 闸门；未验前不能宣布架构可行 |
| 中 | TSource 更新/签名体系与现有 Tauri updater 不同 | 文档结论：NSH `nsh/updater` 用 Ed25519 manifest 或 GitHub Releases，现有 Tauri updater 是 minisign 体系（见 `desktop/src-tauri/Cargo.toml` 注释）；M3 需迁移/保留自研，并处理已安装旧版本的升级路径 |
| 中 | NSH 0.10.0 成熟度/兼容承诺 | 文档结论：NSH 有 `nsh-compat` 兼容承诺，但版本仍在 0.x，M0 已遇两次工具链/配置摩擦；需要固定版本 `nsh.json` `nsh` 约束与 lock（`nsh.lock`） |
| 中 | 无内置截图/像素测试 API | 实测/文档：`nsh test` 是 headless 语义测试（texts/selectors）；截图需 Win32 `PrintWindow`、Android `adb screencap` 等外部步骤；CI 视觉回归需自建 |
| 中 | 安全/权限面 | NSH 独立 app 无 `capabilities` 时 TSX 允许一切（文档）；原型未声明 capabilities（不使用 fetch/webview）；M1 生产应显式声明 capabilities 并限制 host/native 接口；Rust nshm 是受信原生代码，不受 capabilities 约束（文档），review 重点在 nshm 依赖与 build script |
| 低 | Inno Setup 未安装时无安装包 | 实测：只出目录/.zip/.iss；M3 安装包需在构建机装 Inno Setup 6 或使用自研安装器 |
| 中 | Android Rust 构建依赖 libclang（Windows 还需 NDK clang 在 PATH） | 实测：缺 libclang 时 mixed/Android 的 `quickjs-jit-sys` bindgen 失败并回退预构建 runtime（TSX 模板出现的 `building libnsh.so ... failed` 警告很可能同源）；配置 `LIBCLANG_PATH` 后自构建成功，APK 13.4 MB（对比预构建回退的 22.6 MB）。构建文档/CI 必须固化 LLVM/libclang 与 NDK 环境变量 |

### 8.2 实测未通过/异常记录（如实）

1. **`nsh check` 首次失败（已解决，非 NSH bug）**：在 `nsh/` 内直接运行 `nsh check` 报 `nsh-core@0.10.0 requires rustc 1.97`（产品 rust-toolchain 1.96.1）。加 `nsh/rust-toolchain.toml`（1.99.1）后仍报 describe exe 缺失；定位为根 `.cargo/config.toml` 的 `build.target` 导致 Cargo 输出到 `target/describe/x86_64-pc-windows-msvc/debug/`。在仓库外工作目录调用 `nsh check <abs nsh>` 后通过；已封装为 `nsh/tools/nsh.ps1`。曾尝试在 `nsh/.cargo/config.toml` 写 `build.target = []`，Cargo 报 `failed to merge key build ... expected array, but found string`，已删除该文件。
2. **TSX Android 打包警告**：`hello-ts` 执行 `nsh package --target android --abi arm64-v8a --run` 输出 `warn ... building libnsh.so for arm64-v8a failed`，但 APK 成功生成并启动（回退预构建 runtime）。未定位底层原因（需 `-v` 重跑）；列为未验。
3. **Windows 打包无 Inno Setup**：`warn wrote .nsh\out\hello-ts.iss but not the installer: install Inno Setup 6 ...`；未生成 `-setup.exe`。
4. **Android 依赖图探针首次失败**：`cargo check --target aarch64-linux-android` 在未配置 NDK 工具链时报 `cc-rs: failed to find tool "clang.exe": program not found`；把 NDK `llvm/prebuilt/windows-x86_64/bin` 加入 PATH 并指定 `CC_aarch64_linux_android` 后 1m59s 通过。说明交叉编译 core 需要明确的 NDK 环境（M1 的 NSH Android 构建脚本要固化这些变量）。
5. **Android mixed 原型首次打包失败（已解决）**：`nsh package --target android --abi arm64-v8a --run` 在 57.4s 时失败：`error building libnsh.so of audiolink-nsh-bridge for arm64-v8a failed`，底层为 `quickjs-jit-sys v0.15.0` 的 build script 调用 bindgen 0.72.1 panic：`Unable to find libclang: "couldn't find any valid shared libraries matching: ['clang.dll', 'libclang.dll'], set the LIBCLANG_PATH environment variable ..."`。本机 `C:\Program Files\LLVM` 不存在；在 `C:\Program Files\IDA Professional 9.2\libclang.dll`（以及旧 NDK renderscript 目录）找到 `libclang.dll`，设置 `LIBCLANG_PATH="C:\Program Files\IDA Professional 9.2"` 并把该目录与 NDK `llvm/prebuilt/windows-x86_64/bin` 加入 PATH 后重跑成功（libnsh.so 11m14s、APK 13,361,840 B）。NSH 安装文档也说明 Windows 构建 runtime 需要 LLVM/libclang。**推测** `hello-ts` 的 `building libnsh.so ... failed` 警告同源（未用 hello-ts 重跑复核）；正式项目应按 NSH 文档安装 LLVM 到 `C:\Program Files\LLVM` 或在构建机固定 `LIBCLANG_PATH`。

### 8.3 未验清单（CONTRIBUTING §6 风格）

- [ ] `audiolink-engine/audio/net/discovery/identity` 全量链接进 NSH Windows/Android runner 并运行真实 WASAPI/QUIC/mDNS/身份链路（目前仅 `audiolink-types` 在 NSH 原型中链接，另有 `nsh-core`+engine+audio 依赖图 `cargo check` 在 Windows/Android 通过；均未跑真实音频）。
- [ ] NSH 独立 Android app 的前台服务（四种类型）、MediaProjection 授权采集、低延迟 AudioRecord/AudioTrack、通知渠道、自更新安装安装包、返回键/生命周期真机行为。
- [ ] `nsh.aar` + `NshView` 嵌入现有 `android/` 的构建与真机实测（含 `host.call/on` 桥、旧 Compose UI 回退开关、同一 applicationId/签名升级、Android 17/API 37 权限行为）。
- [ ] Windows 托盘/后台驻留、单实例双开、开机自启、`nsh/updater` 签名 manifest 更新、Inno Setup 安装/卸载、窗口状态持久化、日志轮转/导出。
- [ ] 系统字体/中文输入法（Windows TSF/RichEdit、Android EditText）实测；`fontScale` 1.5/2.0 最大字号与 `reduceMotion`、深色模式截图验收；TalkBack/Narrator/UI Automation 实测（含 Windows alert/toast 不暴露的已知限制）。
- [ ] 原型深色模式截图；M0 只在 Windows/Android 实际设备上抓浅色/系统当前显示，未强制切换系统深色（headless 可设置 colorScheme，但无像素截图）。
- [ ] TSX 模板的 `building libnsh.so ... failed` 告警是否与 mixed 原型的 libclang 缺失完全同源（mixed 已通过配置 `LIBCLANG_PATH` 解决，TSX 模板未复测；见 §8.2 第 5 条）。
- [ ] 长时间运行（8h soak）、启动时间/内存/CPU 与旧 Tauri/Compose 的对比（NSH 官方性能报告的数字不是本机 AudioLink 实测）。
- [ ] 安全评审：nshm build script/依赖、capabilities 声明、Android exported 组件、桌面签名与更新密钥管理。
- [ ] 许可合规：NSH（Apache-2.0）依赖与现有 NOTICE/许可审计（`docs/compliance/`）合并检查。

## 9. 建议的下一阶段（M1）具体任务

1. **Go/No-Go 技术闸门（最高优先）**：在 `nsh/ext/audiolink-nsh-core` 中链接 `audiolink-engine` + `audiolink-audio`（Windows）+ `audiolink-proto/types/identity/discovery`，在 NSH Windows runner 里完成一次真实采集→编码→本机/第二节点播放（或 self-loop/latency-probe），记录构建时间、启动、内存、CPU、延迟读数；验证 `wasapi 0.24`/`windows 0.62` 与 NSH Win32 运行时共存、COM 线程模型与 `tokio` runtime 不冲突。Android 用临时 nshm 验证同一组 core crate 的 `cargo check --target aarch64-linux-android` 与 NSH Android runner 链接（只构建、不迁移产品页面）。
2. **Android 嵌入原型（`nsh.aar` + `NshView`）**：在独立分支给 `android/` 引入 NSH aar + bundle，在现有 `MainActivity`/Compose 里用 `AndroidView` 包一个 `NshView`；用 `host.handle("engine.*")`/`host.send` 对接现有 Service/UniFFI 状态；真机验证 MediaProjection 同意流、FGS 四类型保活、低延迟播放、麦克风权限、通知、返回键、配置变更、自更新；保留 feature flag 回退旧 Compose。确认不覆盖产品包测试用独立 debug applicationId 或只在本机 debug 构建验证。
3. **Windows 桌面壳补齐**：托盘（`Tray.set` + 菜单/点击唤回）、`singleInstance` 双开、`launchAtLogin`（切换用户主动设置，不每次启动强写）、`nsh/updater` 或保留自研更新（评估迁移成本/签名密钥管理）、Inno Setup 安装与卸载清理、`logDir`/日志导出、窗口状态持久化；把现有 `config.json`/身份文件读取迁移到 `nsh_core::data_dir()`（或兼容读取旧路径）。
4. **构建与 CI 方案**：决定 `nsh/` 在仓库内的 Cargo 配置隔离方式（保持包装脚本，或长期在 CI 用独立 `CARGO_HOME`/工作目录）；评估 `huacnlee/cargo`/固定 target cache 把首次 Windows runner 8–10 分钟压下来；新开独立 CI job（不改现有 `release.yml` 门禁，先旁路）跑 `nsh check`/`nsh test`/Windows/Android 打包并上传证据；固定 `nsh` 版本与 `nsh.lock`。
5. **设计系统与 UI 组件层**：把原型 `src/ui` 扩展为完整 `ui` 层（基于 `nsh/base` 的 Button/Input/Tabs/Switch/Select/Dialog/Menu/Sheet/Toast 等封装、SVG 图标集、禁用/加载/校验/空态/错误态）；接入真实遥测与设备列表状态机（连接/握手/推流/降级/重连、暂停/恢复、单路增益，遵循无总音量原则）；补深色/浅色/`fontScale`/TalkBack/键鼠走查与像素证据；与 owner 确认“跟随系统外观”是否替代现有主题开关。
6. **合规与安全**：把 `nsh/` 与 nshm 纳入许可审计/第三方声明；安全评审 nshm 依赖与 capabilities；确定 Windows 代码签名与更新密钥离线保管流程（不把 secret 入库）。

---

## 附录 A：证据与可复现命令

原始证据目录：`target/evidence/nsh-m0/`（按 `docs/AGENTS.md`，原始件不入库）。完整命令输出摘要见 `nsh/README.md` 与上述日志；关键命令：

```powershell
# 1) 安装 NSH（官方脚本；已固定 v0.10.0）
$env:NSH_VERSION='v0.10.0'; irm https://nsh.dev/install.ps1 | iex

# 2) 原型检查/测试（从仓库根经 wrapper）
pwsh nsh/tools/nsh.ps1 check
pwsh nsh/tools/nsh.ps1 test

# 3) Windows 打包（从仓库根经 wrapper）
pwsh nsh/tools/nsh.ps1 package --target windows

# 4) Android 打包 + 安装 + 启动（独立包名，不覆盖 com.gotkicry.audiolink）
# 前置：ANDROID_NDK_HOME 指向 NDK；LIBCLANG_PATH 指向含 libclang.dll 的目录（建议 LLVM）
$env:ANDROID_NDK_HOME = $env:NDK_HOME
$env:PATH = "$env:NDK_HOME\toolchains\llvm\prebuilt\windows-x86_64\bin;$env:PATH"
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"   # 本机实测用 IDA 9.2 的 libclang.dll
pwsh nsh/tools/nsh.ps1 package --target android --abi arm64-v8a --run

# 5) 对比度复算
node nsh/tools/contrast.mjs
```

## 附录 B：参考来源

- NSH（v0.10.0）：<https://nsh.dev/docs/installation>、`/docs/getting-started`、`/docs/platforms`、`/docs/windows`、`/docs/android`、`/docs/packaging`、`/docs/rust`、`/docs/nshm`、`/docs/embedding`、`/docs/native-components`、`/docs/testing-and-trace`、`/docs/app-updates`、`/docs/ota-updates`、`/docs/sandbox-and-capabilities`、`/docs/compatibility`、`/docs/i18n`、`/docs/fonts`、`/docs/accessibility`、`/docs/design-guides`、`/docs/coding-guides`、`/docs/tailwind`、`/docs/styling`、`/docs/project-structure`、`/docs/cli`、`/docs/architecture`；模块 `/modules/nsh`、`/modules/nsh-desktop`、`/modules/nsh-base`、`/modules/nsh-mobile`、`/modules/nsh-updater`、`/modules/nsh-i18n`；仓库 <https://github.com/longbridge/nsh>（v0.10.0 commit 见 `nsh 0.10.0 (138a434)`）。
- apple-design-skill：本地 `C:\Users\liuzh\.agents\skills\apple-design-skill\`（`SKILL.md`、`references/tokens.md`、`references/cross-platform.md`、`references/hig/*.md`）。
- AudioLink 既有契约：`docs/00-overview.md`、`docs/02-architecture.md`、`docs/design/README.md`、`DESIGN.md`、`core/crates/*`。
