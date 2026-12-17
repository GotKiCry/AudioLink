# 80 · Native Shell（NSH）迁移 M1：真实 Rust 内核接入与 Windows NSH 壳（Go/No-Go）

> 日期：2026-12-17　|　状态：M1（真实 core 接入 + Windows NSH 壳 + Go/No-Go 结论）　|　范围：只改 `nsh/` 并新增本文件；不改 `desktop/`、`android/`、`core/` 协议与测试语义、根 `Cargo.toml`/`rust-toolchain.toml`/`.cargo/config.toml`、现有 CI
> 关联：M0 见 [`79-nsh-migration-m0.md`](79-nsh-migration-m0.md)；原始证据在 `target/evidence/nsh-m1/`（按 `docs/AGENTS.md` 不入库）

## 0. 结论摘要

- **Go/No-Go 结论：Go（Windows 桌面 M1 范围）。** 真实 AudioLink Rust 内核（`audiolink-engine` + `audiolink-audio` + `audiolink-net` + `audiolink-discovery` + `audiolink-identity` + `audiolink-proto` + `audiolink-types`）已通过 path 依赖链接进 NSH nshm（`nsh/ext/audiolink-nsh-bridge`），在 **NSH Windows 打包出的 runner** 内跑通真实音频链路：**真实 WASAPI loopback 采集（默认扬声器 Realtek）→ Opus → QUIC 回环 → 第二 Engine 解码 → 真实 WASAPI render 输出**，并观察到真实遥测（RTT、抖动、码率、缓冲水位、丢包/欠载、采集/播放帧数与峰值），停止回环时音频线程干净收尾。**没有在 NSH runner/Win32 主线程上发现 WASAPI COM 冲突、死锁或崩溃。**
- **M1 接入的真实内容**：本机节点名/指纹/监听地址/LAN 候选地址、真实 codec 配置摘要、已连接对端会话与状态、真实遥测（RTT/抖动/丢包/码率/水位/欠载/PLC/迟到丢弃/e2e，缺读数显示 `—`）、局域网发现的真实节点、采集/播放峰值与帧数、操作错误；主操作闭环：**开始/暂停广播**（真实 `start_send`/`stop_send` 与采集管线）、**本机回环**（真实双 Engine WASAPI 链路）、对端断开与发现设备连接；接收页展示真实入站流与 WASAPI 输出状态。M0 的 mock 设备/指标已全部从 UI 移除。
- **Android 依赖图**：同一组 core crates 在 `cargo check --target aarch64-linux-android` 下通过（见 §6）；Android 运行时/页面迁移不属 M1，未做。
- **两个必须知道的坑（均已在 `nsh/` 内规避，未改产品配置）**：
  1. `nsh/ext/` 独立 Cargo 工作区首次解析到 `rcgen 0.14.12`，其默认自签密钥是 **P-384**，而 `audiolink-identity` 只接受 **P-256**（报 `私钥不是合法的 P-256 PKCS#8 私钥：… OID: 1.2.840.10045.3.1.7`）。已在 `nsh/ext/audiolink-nsh-bridge/Cargo.toml` 固定 `rcgen = "=0.14.10"`（与根 `Cargo.lock` 一致）。**根工作区不要单独 `cargo update rcgen`；若升级需连同 `audiolink-identity` 的算法假设一起验证。**
  2. 本机正在运行已安装的旧 Tauri 桌面端（`audiolink-desktop` 占用 UDP `58290`/`58280`）时，NSH 应用的默认 QUIC 端口会冲突。服务会自动回退到临时端口并在界面显示真实提示（`默认端口 58290 不可用，已改用临时端口 …`）；发现信标携带实际端口，本机回环使用 `127.0.0.1:0` 不受影响。
- **未验/风险**：8 小时长跑、真机第二节点（Android）实网互通、NSH Android 打包链接真实 core、Windows 托盘/单实例/更新/安装器（M3 范围）、声音电平/系统音频内容质量评估、完整无障碍/大字号走查均未在 M1 完成；见 §8。

## 1. 背景与 M1 目标

M0 证明 NSH 工具链/模板/最小原型可行（`docs/79`），但主屏全部数据为 mock，真实内核仅链接 `audiolink-types` 常量。owner 选择继续 M1：通过 Go/No-Go 闸门，把真实 Rust core 接入 NSH Windows runner，并让 Windows NSH 壳显示/操作真实核心状态，延续 Apple 风格设计基线（`docs/79` §6）。Android 嵌入 `NshView` 属 M2；本阶段只做同组 core 的 Android 交叉 `cargo check`。

## 2. 变更范围与文件

未改动：`core/` 任何文件、`desktop/`、`android/`、根 `Cargo.toml`/`rust-toolchain.toml`/`.cargo/config.toml`、`.github/workflows/release.yml`、主题 `theme.json`（沿用 M0 的 Apple 基线 token）。**根 core 门禁未跑原因**：`core/` 为零改动；桥接侧通过 `cargo check/test`（Windows host 与 `aarch64-linux-android`）覆盖了同一组 core crates 的编译与既有语义，未触碰 wire schema/golden vectors。`nsh check` 报告的 2 条 warning 是 core 既有依赖弃用提示（`audiolink-net` 的 `rustls::crypto::ring::default_provider`、`audiolink-engine` 的 `AtomicUsize::fetch_update`），非本次改动引入。

`nsh/` 内变更：

| 文件 | 变更 |
|---|---|
| `ext/audiolink-nsh-bridge/Cargo.toml` | 新增对 `audiolink-engine/audio/net/discovery/identity/proto/types` 的 path 依赖、`tokio`/`serde`/`serde_json`；固定 `rcgen = "=0.14.10"` |
| `ext/audiolink-nsh-bridge/Cargo.lock` | 独立工作区依赖锁定（含上述 core path 依赖与 `rcgen 0.14.10`） |
| `ext/audiolink-nsh-bridge/src/lib.rs` | 保留 `Bridge`（协议常量）；新增 `Core` 模块：`start/snapshot/setBroadcast/connect/disconnect/startLoopback/stopLoopback` |
| `ext/audiolink-nsh-bridge/src/model.rs` | 导出给 TSX 的类型化 `JsObject` 快照（`CoreSnapshot`/`PeerSnapshot`/`MetricsSnapshot`/`DiscoveredSnapshot`/`LoopbackSnapshot`/`MeterSnapshot`） |
| `ext/audiolink-nsh-bridge/src/meter.rs` | 原子采集/播放计数与峰值窗口；`InstrumentedCapture`/`InstrumentedPlayout` 包装真实 WASAPI 源/输出（仅桥接侧仪表，不改 core） |
| `ext/audiolink-nsh-bridge/src/service.rs` | 独立服务线程 + Tokio 运行时：启动真实 Engine、发现/广播、对端连接/收发协调、本机回环对端生命周期、快照合并、证据日志与自测环境变量、单元测试 |
| `App.tsx` | 主 Console/接收页接真实快照与命令；空态/错误/提示；本机回环区；Signal Ribbon 由真实流状态与峰值驱动 |
| `src/format.ts` | 真实读数格式化（缺失显示 `—`） |
| `src/ui/SignalRibbon.tsx` | 增加真实 `level` 输入；无流或静音时静止/平坦；保留 `reduceMotion` |
| `locales/app.yml` | 中英双语文案更新（真实状态、空态、错误、回环、接收） |
| `App.test.tsx` | headless UI 用例：桌面真实内核状态/指纹/广播开关；手机切换与诚实空态；Rust 单测随 `nsh test` 运行 |
| `README.md` | M1 架构、环境变量、运行/打包/Android 交叉检查说明、`rcgen` 固定说明 |

## 3. 架构落点与线程模型

```text
TSX（App.tsx，NSH UI 线程 / Win32 主线程）
  │  每 250 ms 调 Core.snapshot()（同步、只拷一份小快照）
  │  操作调 Core.setBroadcast/connect/disconnect/startLoopback/stopLoopback（只投递命令）
  ▼
audiolink-nsh-bridge（Rust nshm，与 UI 同进程）
  ├─ ServiceHandle：全局命令 channel + Arc<Mutex<CoreSnapshot>>
  ├─ 服务线程 `audiolink-nsh-service`：Tokio 多线程运行时（4 worker）
  │    ├─ Engine::start（真实身份/QUIC 端点）、accept loop、Advertiser、Browser
  │    ├─ 命令/事件协调：start_send/stop_send、connect/disconnect、发送失败隔离
  │    ├─ 本机回环：第二个 Engine（127.0.0.1:0，仅 playout=WASAPI RenderSink）
  │    └─ 每 200 ms：合并 engine 遥测 + 对端 1 Hz STREAM_STATS → 更新快照；可选写 JSONL 证据
  ├─ 采集线程（engine 内 `audiolink-capture-hub`）：WASAPI loopback（COM MTA 在本线程）
  │    └─ InstrumentedCapture：读缓冲/统计/峰值 → 原子计数
  ├─ 编码线程（engine 内 `audiolink-encode`）
  └─ 播放线程（engine 内 `audiolink-playout`）：WASAPI RenderSink（COM MTA 在本线程）
       └─ InstrumentedPlayout：计数/峰值；回环对端 sink 额外 2% 线性衰减防自激
```

- **COM/WASAPI 与 NSH Win32 主线程解耦**：`LoopbackCapture::open` / `RenderSink::open` 只在 engine 自己创建的采集/播放线程里调用（沿用 `audiolink-audio::wasapi` 的 COM MTA 线程模型）；服务线程与 NSH UI 主线程从不触碰 COM 对象。实测在 NSH Windows runner 内无冲突/死锁/崩溃（见 §4）。
- **为什么 UI 轮询快照而不是高频信号**：遥测是 1 Hz/低频，快照只有几十个标量；250 ms 轮询跨 Rust/QuickJS 只产生小对象，避免把音频/网络回调搬进 JS。命令全部非阻塞投递，连接/开流在服务运行时异步执行，完成后更新快照或错误。
- **不伪造读数**：无活动流时 `hasStream=false`、指标显示 `—`、状态行用空心圆点 + “尚无活动流/已暂停”；等待对端时明确显示“已开启广播 · 等待对端”；错误来自引擎/OS 原始错误文本；端口回退/发现服务失败写入 `notice`。
- **遥测合并口径**：发送侧使用本机 `Engine::telemetry`（RTT/码率）与对端 5 s 内新鲜的 1 Hz `STREAM_STATS`（接收侧真实 playout 水位、欠载、丢包、抖动、PLC、迟到丢弃、e2e）；接收侧以本机 telemetry 为主，对端报告仅补缺。`depthDrops`/`underrunBreakdown` 走 engine 进程内独立出口，未改任何 wire schema。
- **本机回环验证**：同一进程第二 Engine 使用独立身份（`<data>/loopback-peer`）、`127.0.0.1:0`、仅 WASAPI RenderSink；主 Engine 通过真实 QUIC `connect` + `start_send` 向它推流。播放侧以 2% 线性衰减写入，防止默认端点自激啸叫；回环仅用于单机验证真实链路，不冒充远端设备（UI 标为“本机回环对端/本机回环验证”）。

## 4. 真实音频路径与测量

### 4.1 独立 Rust 探针（先于打包，验证实现）

- 命令：`cargo +1.99.1 test --manifest-path nsh/ext/audiolink-nsh-bridge/Cargo.toml loopback_real_wasapi -- --ignored --nocapture`（`#[ignore]` 手动测试，不进默认 `nsh test`；需要真实 Windows WASAPI 端点）。
- 结果：通过（3.42 s 测试内含 3 s 活跃采样）；真实链路数据（`target/evidence/nsh-m1/cargo-loopback-probe.log`）：
  - 采集：默认渲染端点 `扬声器 (Realtek(R) Audio) · 48000 Hz / 2 ch / 32-bit store (valid 32) / float`，`wasapi-loopback`；3.016 s 内采集 **145,440 帧 / 303 包**，峰值 **0.4430**，`discontinuities=1`（启动首个包），`silent_packets=0`，`read_timeouts=0`，`overruns=0`，`gaps=0`。
  - 回环对端播放：真实 WASAPI render `扬声器 (Realtek(R) Audio) · 48000 Hz / 2 ch / 32-bit …`，**141,120 帧**写入，播放前峰值 **0.6426**。
  - 引擎遥测（对端 1 Hz 报告合并）：流 `streaming`，`rtt_us=439`（0.44 ms），`jitter_us=1290`（P95 7296），`bitrate_bps=320800`（≈320.8 kbps；VBR/冗余路径实际统计值），`buffer_level_us=40000`（40 ms），`loss=0`，`underruns=0`，`plc_count=0`，`late_drops=0`，帧长 20 ms / 2 ch。
  - 停止：`stop_send` → `disconnect` → `loopback_engine.shutdown()` 返回 `lastStopMs>0`（具体打包运行数字见 §4.2）。

### 4.2 NSH Windows 打包 runner 内实测（Go/No-Go 主证据）

构建：`pwsh nsh/tools/nsh.ps1 package --target windows`；产物 `nsh/.nsh/out/AudioLink NSH/AudioLink NSH.exe` 与 `AudioLink NSH.zip`（`target/evidence/nsh-m1/windows-package.log`、`windows-package-summary.json`）。

- 打包总耗时：**644,721 ms（644.7 s / 10m44.7s）**，其中 release runner 构建 **10m40s**、打包 **1.7s**、App.tsx bundle 33 ms；仅改 TSX/文案后的增量重打包 **7,114 ms（7.1s）**（bundle 51 ms、repackage 2.1s）。日志：`windows-package.log`、`windows-package-incremental.log`、`windows-package-summary.json`、`windows-package-incremental-summary.json`。
- 产物大小：`AudioLink NSH.exe` **35,844,096 B（34.18 MiB / 35.84 MB）**；`AudioLink NSH.zip` **25,388,335 B（24.21 MiB / 25.39 MB）**（首次全量 zip 25,388,299 B；增量仅变 TSX 后 25,388,335 B）。（对比 M0：exe 32,400,384 B / zip 23,887,089 B；差值来自新增真实内核依赖。）
- 启动：打包 exe 独立进程启动（`AUDIOLINK_NSH_LISTEN_PORT=0`、干净数据目录）：空闲运行窗口出现 **697 ms**（`idle-metrics.json`）；回环自测运行（`active-metrics.json`，复用已有身份目录）窗口 **521 ms**、引擎就绪（证据首条 `phase=running`）**645 ms**、本机回环开始流动（`audio_flowing=true`）**646 ms**。
- 资源（回环持续传输时 4 s 采样，单进程）：CPU **9.75% of one core**（`cpu_delta_ms`=391 ms / `cpu_sample_ms`=4005 ms）；WorkingSet **78,258,176 B（74.6 MiB）**，Private **73,064,448 B（69.7 MiB）**，线程 **35**，句柄 **540**。口径：PowerShell `Get-Process`（`TotalProcessorTime`/`WorkingSet64`/`PrivateMemorySize64`），短采样、单机回环场景，不代表长跑峰值。
- 真实链路数据（`target/evidence/nsh-m1/active-evidence.jsonl`，打包 exe 以 `AUDIOLINK_NSH_SELFTEST=loopback:15` 自动运行回环；采样摘要见 `active-evidence-summary.json`）：
  - 采集/播放设备：`扬声器 (Realtek(R) Audio) · 48000 Hz / 2 ch / 32-bit store (valid 32) / float` / 同一端点（回环对端 WASAPI render 真实打开；`capture_device` 与 `loopback.playout_device` 一致）。
  - 活跃窗口：**14.983 s**（76 个 `loopback.phase=running` 快照，约 200 ms 刷新）；采集 **719,040 帧**（末值；停止后 729,120 帧）/ **1,498 包**（停止后 1,519 包）/ 峰值 **0.987** / `silent=0` / `discontinuities=1`（启动首个包）/ `read_timeouts=0` / `overruns=0` / `gaps=0`；回环对端真实 render 写入 **717,120 帧**（末值；停止后 726,720 帧）、峰值 **0.8896**。
  - 遥测读数范围/末值：RTT **120–808 µs**（末值 146 µs），抖动 P50 最大 **754 µs** / P95 最大 **2,372 µs**（末值 P50 659 / P95 2,137 µs），丢包 **0.00%**，码率 **311,816–357,464 bps**（末值 353,128 bps），播放缓冲水位 **20,000 µs（20 ms）** 全程稳定，欠载 **0**、PLC **0**、迟到丢弃 **0**，`e2e_latency_us` **恒为 0**（本机回环短采样下未产出有效 e2e 估计，不当作已测端到端延迟），本端/协商帧长 20 ms / 2 ch。
  - 停止时：回环停止收尾 `last_stop_ms=81` ms（`active-evidence.jsonl` 末段 `loopback.phase=off`、`last_stop_ms=81`）；随后主引擎保持运行直至截图后强制结束进程（无残留回环音频线程；独立探针测试同样验证了 `stop_loopback -> phase off`）。**诚实说明**：未单独实现主 Engine 的桌面退出钩子；进程退出由 OS 回收，回环/停止发送路径的线程收尾已实测。
- 界面截图（真实运行，非合成）：`target/evidence/nsh-m1/proto-win-idle.png`（空闲/真实发现节点与空态）、`proto-win-active.png`（回环活跃：真实状态、指标与对端）、`proto-win-stopped.png`（回环停止后状态）。UI 细节与设计基线见 §5。

## 5. Windows NSH 壳接入与设计基线

- **状态来源**：桌面 TitleBar/侧栏显示真实节点名、LAN 地址/监听地址、节点指纹短码；主标题副行显示真实节点名 + 真实 codec 摘要（`48 kHz · 2 ch · Opus 160 kbps · 20 ms`）。广播状态行来源：`broadcasting/broadcastTargets/receiving/loopback/audioFlowing/phase`。
- **指标网格**：四格 `网络往返 / 丢包 / 缓冲水位 / 欠载` 显示当前主活动流（优先真实广播目标、其次接收流、回环）的真实值；无流时显示 `—` 并注明“尚无活动流”；有流时下方显示当前对端/回环、真实码率与帧长。`buffer_level_us` 来自接收侧 1 Hz 报告合并后的真实水位。
- **设备/对端列表**：`已连接设备` 显示真实 `Engine::peers()`（名称、短指纹、地址、真实状态译名、实时码率、信号/危险/警告色圆点 + 文字双通道），非回环对端可“断开”（真实 `Engine::disconnect`）；无设备显示诚实空态。`发现的设备` 显示真实 `audiolink-discovery::Browser` 结果（真实 IP/端口/平台/协议兼容性）并可“连接”（真实 `Engine::connect`）；本机实测收到已安装桌面端在同一主机多网卡上的真实信标（5 条不同地址），证明发现链路工作。
- **主操作闭环**：`开始广播/暂停广播` 只切换真实广播意图（`Core.setBroadcast`），服务对已连接且进入 streaming/degraded 的对端调用真实 `start_send`；无对端时保持“已开启广播 · 等待对端”（不启动采集、伪报帧数）；有对端后真正打开 WASAPI 采集/编码/发送；失败显示真实错误并隔离重试。`本机回环验证` 提供一键真实链路（开始/停止、运行时间、采集/播放帧数、停止耗时、错误/设备）。
- **接收页**：无入站流时显示“未在接收/等待主机开始广播”的诚实空态与 WASAPI 自动播放说明；有入站 streaming 对端时列出对端、地址、状态、码率、缓冲水位，并显示真实 WASAPI 输出设备与已播放帧数。
- **设计基线（`docs/79` §6）**：保留 `theme.json` 6 核心色/语义别名与 Apple 类型阶梯；不新增玻璃/渐变/阴影/卡片嵌套；`signal` 绿只用于“音频在流动/接收/回环传输”，`accent` 蓝只用于主操作/选中/焦点，`warn`/`danger` 只用于降级/失败；状态始终圆点形状 + 文字；主操作唯一实心按钮；控件全部来自 `nsh/base` `Button`/`TitleBar`；焦点环 `focus-visible:ring-2 focus-visible:ring-ring`；中英双语 `locales/app.yml`；手机底部 tab bar 不变。`SignalRibbon` 仍是唯一签名元素与唯一主动效：振幅与是否运动由**真实**采集/播放峰值（`capture.peak`/`playout.peak`/`loopback.playoutPeak`）驱动，暂停/静音/`reduceMotion` 时静止平坦。
- **测试**：`pwsh nsh/tools/nsh.ps1 check` 通过（`check-final.json`: ok=true, errors=0, warnings=0；Rust 侧仅依赖原有的 core 弃用警告）；`pwsh nsh/tools/nsh.ps1 test` **10 tests: 9 passed, 0 failed, 1 skipped（18.5 s）**（含 7 个通过的 Rust 单元测试：接线地址解析、自测时长解析、codec 摘要、仪表峰值窗口/计数映射、初始诚实快照；1 个 `#[ignore]` 真实 WASAPI 回环探针被跳过）。UI 用例断言真实引擎指纹出现在界面、广播可开启/暂停并显示“等待对端”、空态文案、手机切页。

## 6. Android 依赖图交叉检查

- 命令（按 M0 §4.1 环境）：
  ```powershell
  $env:ANDROID_NDK_HOME = $env:NDK_HOME
  $env:PATH = "$env:NDK_HOME\toolchains\llvm\prebuilt\windows-x86_64\bin;$env:PATH"
  $env:CC_aarch64_linux_android = "aarch64-linux-android26-clang.cmd"
  $env:AR_aarch64_linux_android = "llvm-ar.exe"
  $env:LIBCLANG_PATH = "C:\Program Files\IDA Professional 9.2"
  Push-Location $env:TEMP
  cargo +1.99.1 check --target aarch64-linux-android --manifest-path <repo>\nsh\ext\audiolink-nsh-bridge\Cargo.toml
  Pop-Location
  ```
- 结果：**通过**（exit 0；`target/evidence/nsh-m1/android-cargo-check-bridge.log`；首次冷编译约 **1m42s**）；`audiolink-types/proto/discovery/identity/audio/net/engine` 与 `audiolink-nsh-bridge` 均 `Checking` 通过；非 Windows 平台无 WASAPI 依赖，采集/播放工厂返回 `None`（本机回环会给出“仅在 Windows 可用”的诚实错误）。
- **未做**：未在 M1 运行 `nsh package --target android`、未在真机安装/运行 M1 壳、未迁移 Android 产品页面。M0 曾用仅依赖 `audiolink-types` 的 nshm 打出 Android APK 13.4 MB（`com.gotkicry.audiolink.nsh`），但**链接完整 core 的 NSH Android runner 尚未实测**，列入未验清单。

## 7. Go/No-Go 结论与依据

**Go**（仅代表 Windows M1 范围可继续投入 M2/M3）：

1. **链接与运行时共存通过**：`wasapi 0.24` / `windows 0.62` / `token`/QUIC/`ring`/`opus-rs` 依赖全部编入 NSH Windows runner 并真实运行；WASAPI COM 线程模型与 NSH Win32 运行时解耦，未见死锁/崩溃。
2. **真实音频链路通过**：打包 exe 内跑通真实 WASAPI loopback → Opus → QUIC → 第二 Engine → WASAPI RenderSink，采集/播放帧数、峰值与非零遥测均来自真实链路，停止回环线程收尾有量化读数。
3. **壳已接真实核心**：主 Console 不再显示 mock 数据；开始/暂停广播与回环可操作真实 engine；发现/对端/遥测/错误均为真实来源。
4. **Android 依赖图通过**：同一组 core crates 的 `aarch64-linux-android` `cargo check` 通过。

**Go 的边界/条件（M2 前需处理或接受）**：

- **`rcgen` 版本敏感性**：`ext/` 独立 lock 必须固定 0.14.10；建议后续在根工作区或 `audiolink-identity` 代码中显式指定 P-256 生成算法/增加回归测试，避免任何一次 `cargo update` 生成 P-384 身份导致既有身份无法加载。
- **默认端口并存**：旧 Tauri 桌面与 NSH 壳同时运行时 58290 冲突；已自动回退并提示，但 M3 切换/并存策略仍需明确（数据库/身份目录/AppId 并存与迁移）。
- **构建成本**：独立 nshm 首次 release runner 构建耗时仍以分钟计（见 §4.2）；需要 CI 缓存/独立 job。
- **Android 仅依赖图已验**：M2 的 `NshView` 嵌入与真实 Android 运行时仍需专项验证；独立 NSH Android app 仍不建议作为产品形态。

## 8. 未验清单（CONTRIBUTING §6 风格）

- [ ] 8 h soak、长时间内存/CPU/句柄趋势与音频漂移（M1 只做 4 s 资源采样和短时回环）。
- [ ] 真实第二节点（Android/另一台 PC）跨机实网推流/接收；本机只验证了同进程第二 Engine 的环回 QUIC（局域网发现已看到真实桌面信标）。
- [ ] NSH Android runner 链接完整 core 并运行（M1 仅 `cargo check --target aarch64-linux-android`；未跑 `nsh package --target android`）。
- [ ] 主 Engine 的接收播放路径在真实第二发送端下的表现（回环使用了同一 WASAPI RenderSink 工厂的第二个 Engine，但主 Engine 自身未作为接收端播放外部流）。
- [ ] WASAPI 设备热插拔/切换默认端点、非 48 kHz 端点系统重采样、静音/无播放时的 loopback 行为（本次默认端点 48 kHz 且系统有音频输出，采集峰值非零）。
- [ ] 完整无障碍走查（键盘全流程、Narrator/UI Automation、最大 `fontScale`、深浅色截图、`reduceMotion` 像素级验收、中英切换截图）；M1 未新增主题 token，沿用 M0 对比度基线。
- [ ] Windows 托盘/后台/单实例/自启/更新/安装器/日志导出/窗口状态持久化（按计划属 M3）。
- [ ] `nsh` 许可/安全审计（新增 core crates 与 `rcgen` 固定、capabilities 收紧、签名/更新密钥流程）仍待合规收口。
- [ ] 真实音频内容质量/电平表与系统音量的交互（Signal Ribbon 使用真实峰值，但未做主观听感与长时电平统计）。
- [ ] 主 Engine 退出显式钩子：当前进程退出由 OS 回收；仅回环/停止发送的线程收尾被实测。建议 M2 在应用退出事件里调用引擎 shutdown 并记录耗时。

## 9. M2 建议

1. Android 嵌入：按 `docs/79` §5 在 `android/` 引入 `nsh.aar` + `NshView`，保留现有 Kotlin `AudioLinkService`/低延迟采集播放/自更新；用 host 通道暴露状态与命令，先用独立 debug applicationId 真机验证，不改产品包。
2. 真实跨机验证：NSH Windows 壳 ↔ 现有 Android 产品/独立 debug 包互连，采集 PC/Android 真实链路数据（RTT/水位/欠载/丢包）并与旧 Tauri 对比。
3. 长跑与资源：把本机回环纳入 8 h soak（可复用 `AUDIOLINK_NSH_SELFTEST`），采集内存/CPU/句柄/线程/漂移曲线与停止耗时。
4. CI：新增旁路 job 跑 `nsh check`/`nsh test`/`package --target windows`（带 Cargo cache）与 Android `cargo check`；固化 NDK/libclang/rcgen 固定注意事项。
5. 身份/数据目录：定义 NSH 壳与旧 Tauri 的配置/身份迁移策略；评估是否在 `nsh.json` 配 `dataDir` 指向现有目录。
6. 安全与合规：收紧 nshm 能力面、审计新增依赖许可、记录构建可复现性（`nsh.lock` + `ext/Cargo.lock`）。

## 10. 证据索引（`target/evidence/nsh-m1/`，gitignored）

| 文件 | 内容 |
|---|---|
| `windows-package.log` / `windows-package-summary.json` | Windows 全量打包原始日志、耗时/产物大小 |
| `windows-package-incremental.log` / `windows-package-incremental-summary.json` | 仅改 TSX/文案后的增量重打包 |
| `check-final.log` / `check-final.json` | `nsh check`（Rust/TS 检查，0 errors/0 warnings） |
| `test.log` | `nsh test` 最终日志（Rust 单测 + headless UI 用例） |
| `android-cargo-check-bridge.log` | Android `cargo check --target aarch64-linux-android` 日志 |
| `cargo-check-host.log` / `cargo-check-bridge.log` / `cargo-test-bridge.log` | 桥接 crate 独立 cargo 检查/单测日志 |
| `cargo-loopback-probe.log` | 手动 `#[ignore]` 真实 WASAPI 回环探针输出 |
| `active-evidence.jsonl` / `active-evidence-summary.json` / `active-metrics.json` | 打包 exe 自测回环的逐帧快照、摘要、启动/CPU/内存测量 |
| `idle-evidence.jsonl` / `idle-metrics.json` | 打包 exe 空闲状态快照与启动测量 |
| `proto-win-idle.png` / `proto-win-active.png` / `proto-win-stopped.png` | 真实状态截图（1116×729，系统深色） |
| `capture.ps1` / `package.ps1` / `run-selftest.ps1` / `summarize.mjs` | 截图/打包/自测/摘要复现脚本 |
| `contrast-out.txt` | 主题 token 对比度复算（沿用 M0 基线） |

## 附录：复现命令

```powershell
# 检查与测试（repo 根通过 wrapper）
pwsh nsh/tools/nsh.ps1 check
pwsh nsh/tools/nsh.ps1 test

# Windows 打包（记录耗时/大小）
pwsh nsh/tools/nsh.ps1 package --target windows

# 打包产物真实回环自测（写 JSONL 证据与截图由 capture.ps1 辅助）
$env:AUDIOLINK_NSH_SELFTEST = "loopback:15"
$env:AUDIOLINK_NSH_EVIDENCE = "<repo>\target\evidence\nsh-m1\active-evidence.jsonl"
$env:AUDIOLINK_NSH_DATA_DIR = "<repo>\target\evidence\nsh-m1\active-data"
$env:AUDIOLINK_NSH_LISTEN_PORT = "0"
& "nsh\.nsh\out\AudioLink NSH\AudioLink NSH.exe"
# 或：pwsh -File target/evidence/nsh-m1/capture.ps1 -Mode active -Seconds 15

# 独立 Rust 真实 WASAPI 探针（手动）
Push-Location $env:TEMP
cargo +1.99.1 test --manifest-path <repo>\nsh\ext\audiolink-nsh-bridge\Cargo.toml loopback_real_wasapi -- --ignored --nocapture
Pop-Location
```
