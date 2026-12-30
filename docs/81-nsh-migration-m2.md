# 81 · Native Shell（NSH）迁移 M2：Android 嵌入 NshView 与宿主通道

> **2026-12-30 多设备广播**　宿主与内嵌 bundle 使用 `api: 4`，`role.select` 沿用 `send` 和 `receive`。每个 `peers[]` 提供 `broadcasting` 和 `broadcastFailed`，`sender.sending` 汇总是否有正在广播的会话。`sender.toggleMute` 作用于共享音源。旧的单目标字段及 `sender.startSend/stopSend` 命令已移除。Android 服务按 UniFFI `PeerView.inboundSession` 识别入站会话，采集就绪后调用 `startBroadcast`，重连获得新代次。代次仅用于本地调度，网络沿用 ALP/2 的 `OPEN_STREAM`。

> **2026-12-30 角色切换**　宿主和内嵌 bundle 使用 `api: 3`。`role.select` 的 `role` 取 `send` 或 `receive`，`service.sendMode` 反映服务当前角色。发送端选源后通过已有采集工厂启动公告，关闭源或切到接收时停止公告并释放采集。接收端在前台搜索，`sender.connect` 只用于接收，`receive` 缺省为 true，显式 false 返回 `E_INVALID_ARGS`。进入设置或重建 Activity 时沿用服务角色。

> **2026-12-29 Android 优化稿补充**　`audiolink.v1.state` 和 `audiolink.v1.command` 沿用通道名，请求与响应的 `api` 升为 **2**。Kotlin 宿主与 NSH bundle 随同一 APK 交付。
>
> - `sender.connect` 接受布尔参数 `receive`（默认 false）。接收页传 true，连接成功后按短指纹去重并置顶，缺少指纹时按地址去重。本地保存最近五项，在 `history[]` 提供 `id/name/addr/lastConnectedAt`（Unix 毫秒）。`history.clear` 清空记录。
> - `settings.setDeviceName` 接受去除首尾空白后 1–24 字符的 `name`。持久化后 `host.deviceName` 立即更新。空闲时重启引擎刷新广播，使用中的会话沿用已有握手，`engine.name` 反映当前引擎的实际名称。
> - `sender.toggleMute` 控制发送的 PCM 静音，`sender.muted` 反映实际状态。`sender.receiveRequest/connectFailure` 标记连接入口和结果（空串、`timeout`、`address`、`service`、`limit`、`failed`）。`capture.loopbackSupported/projectionDenied` 用于内录入口和重新授权。
> - `peers[]` 增加 `bufferLevelUs/jitterP95Us/plcCount/lateDrops`，来自该路的 UniFFI 遥测。各路的音量、静音、延迟策略和断开命令使用完整指纹。

> **2026-12-17 后续更新（历史事实保留）**：M2 记录的 `ShellPreference` 回退、`BuildConfig.NSH_SHELL_DEFAULT`、`shell.useLegacy` 与旧 Compose UI 已在同日删除，NSH 成为 Android 唯一 UI；host v1 通道其余命令与 `host.shell: "nsh"` 只读字段保留。详见 [`docs/86-android-ui-redesign.md`](86-android-ui-redesign.md)。
>
> 日期：2026-12-17　|　状态：M2（嵌入壳 + host v1 通道 + 真机验证）　|　范围：`android/`、`nsh/` 与本文；不改 `core/` 协议与 `desktop/`，不改根 `Cargo.toml`/`rust-toolchain.toml`/`.cargo/config.toml` 与现有 CI
> 关联：M0 见 [`79-nsh-migration-m0.md`](79-nsh-migration-m0.md)；M1 见 [`80-nsh-migration-m1.md`](80-nsh-migration-m1.md)；原始真机证据在 `target/evidence/nsh-m2/`（按 `docs/AGENTS.md` 不入库）

## 0. 结论摘要

- **NSH 以 `nsh.aar` + `NshView` 成功嵌入现有 `com.gotkicry.audiolink` Kotlin 宿主**，默认界面已切换为 `assets/nsh/bundle.nshc`（`nsh/AndroidApp.tsx`，Apple 风格移动端壳）。旧 Compose 界面完整保留，可通过设置双向切换（默认值 `BuildConfig.NSH_SHELL_DEFAULT=true`，可用 `-PnshShellDefault=false` 构建默认旧界面的回退包）。
- **没有另起引擎或替代音频路径**：NSH 只通过 `host` 通道（`audiolink.v1.state` / `audiolink.v1.command`，协议版本 1）读写现有 `AudioLinkService.state`、UniFFI `telemetry()`、`LanDiscovery`、`LowLatencyPreference` 与 `UpdateController`；命令全部转成现有 Service Intent / Activity 权限入口。四类前台服务、通知、AudioRecord、AudioTrack、MediaProjection、自更新逻辑均沿用原 Kotlin 实现。
- **PJZ110 真机（Android 16 / API 36）实测通过的核心闭环**：
  - NSH UI 打开即展示真实状态与诚实空态；真实局域网发现到桌面端 `GOTKICRY_WORK 192.168.3.200:58290`；设备节点 `PHK110`、指纹 `ad1dbf940fdca2b9`、监听地址 `0.0.0.0:58290` 均来自现有引擎。
  - `开始接收`/`停止接收` 驱动真实 `AudioLinkService`：`isForeground=true foregroundId=4097 types=0x12`（mediaPlayback|connectedDevice），常驻通知（channel `playback`、动作「停止」）仍在；停止后服务记录消失。
  - `发送`页：**系统内录授权页打开**（选择「整个屏幕」+「开始」后 `types=0x32`，含 mediaProjection；系统日志确认 `AudioRecord` 以 `REMOTE_SUBMIX` 打开）；**麦克风权限请求**（授权后 `types=0x92`，含 microphone，采集环出现真实数据）；**真实连接桌面端并推流**：`peers=1`、`bitrate=321232 bps`、`rtt=7111 µs`、`frame=10 ms`（低延迟档开启时）、`trackUnderruns=0`、`lateDrops=0`，日志有连续 `tx_primary`/`supply sealed` 帧计数；停止推流后码率归零、断开后 `peers=0`。
  - **MediaProjection「单个应用」路径**在 NSH 与旧 Compose 上表现一致：设备/Oplus 的应用选择器返回后未拿到投影（`capture=SystemLoopback/Idle`）；选择「整个屏幕」则正常授权。该行为不是 NSH 引入，已如实记录（见 §7/§9）。
  - `设置`页低延迟开关、更新检查（真实请求 GitHub Releases 返回「已是最新版本（1.0.2-alpha.2）」）、`切换到经典界面` 与旧 Compose 设置页 `切换到新版 NSH 界面` 双向回退均正常且不崩；返回键从设置页回主屏不退出应用；横屏旋转不重建 Activity（同一 `ActivityRecord`），前台服务/引擎/采集保持；HOME 后台后 FGS 仍在前台，回到应用状态延续。
  - `adb install -r` 覆盖安装保留数据：`firstInstallTime=2026-11-06 17:01:59` 不变，`lastUpdateTime=2026-12-17 13:06:06`；安装包与设备原包证书一致（SHA-256 `593b7766db0956fe073c251df36c81915a253a6a7c08173a40e6a36fea349c3c`）。
- **未验/风险**：PC→手机方向的真实入站流听感/AudioTrack 播放未验证（只验证了低延迟 AudioTrack 初始化与计数器，因缺少可控 PC 发送端）；MediaProjection 单应用选择器问题与采集状态停在 `Starting`（数据已流动）的既有现象待查；release/R8 包大小与裁剪未验（debug arm64 APK 73,006,975 B，`libnsh.so` 53,707,160 B）；许可合规 `docs/compliance/` 尚未纳入 NSH AAR 与其内嵌第三方；Android 8/9 返回键路径、TalkBack/大字号/浅色截图、自更新下载安装未验。详见 §9。

## 1. 范围与改动文件

| 文件 | 变更 |
|---|---|
| `android/app/libs/nsh.aar` | 官方 v0.10.0 `nsh-embed-android.zip` 的 release AAR（81,543,765 B，SHA-256 `9fc0b6373dbbbbeab8941216e7a612663763fe2611647b791c57dc67acd41af7`） |
| `android/app/build.gradle.kts` | `implementation(files("libs/nsh.aar"))`；`BuildConfig.NSH_SHELL_DEFAULT`（默认 `true`，`-PnshShellDefault=false` 可改） |
| `android/app/src/main/AndroidManifest.xml` | `application android:enableOnBackInvokedCallback="true"`；`MainActivity` 的 `configChanges` 扩为 NSH 文档建议集合（含 `screenLayout|smallestScreenSize|keyboard|navigation|density|fontScale|locale|layoutDirection`）+ `windowSoftInputMode="adjustResize"` |
| `android/app/src/main/kotlin/.../MainActivity.kt` | NSH / 旧 Compose 分支；`NshView` 生命周期、错误监听、`loadAssetBundle("nsh")`、`handleNotificationIntent`、`onBackPressed`、Activity 级通知/麦克风权限 launcher |
| `…/shell/ShellPreference.kt` | `audiolink_shell` SharedPreferences 开关 |
| `…/shell/NshHostProtocol.kt` | 纯 Kotlin 协议 v1：信封/错误码/命令校验/状态快照映射（无 Android/FFI 依赖，可 JVM 单测） |
| `…/shell/NshHostBridge.kt` | `NshView.handle` 两个函数实现；Service Intent/权限/投影/更新/发现协程；1 s 聚合遥测缓存 |
| `…/ui/screens/AudioLinkRoot.kt`、`SettingsScreen.kt`、`…/ui/i18n/UiStrings.kt` | 旧 Compose 设置页新增「界面外壳」卡片与「切换到新版 NSH 界面」入口（中英双语） |
| `android/app/src/main/assets/nsh/*` | `nsh/tools/build-android-bundle.ps1` 生成的嵌入 bundle（`bundle.nshc` 108,200 B、`bundle.js` 78,580 B、`bundle.js.map` 136,058 B、`app.json`、`capabilities.json`） |
| `android/app/src/test/kotlin/.../shell/NshHostProtocolTest.kt` | 6 个 JVM 单测：版本校验、命令解析/参数拒绝、信封、真实状态映射、空态哨兵与「无 null/Double」纪律 |
| `nsh/AndroidApp.tsx`、`nsh/src/host.ts` | 嵌入壳 UI 与类型化 host 客户端；复用 `theme.json`/`src/design.ts`/`src/ui/SignalRibbon.tsx`；新增 `m.*` 中英双语文案 |
| `nsh/AndroidApp.test.tsx` | 5 个 headless host mock 用例：真实状态渲染与服务开关、发送页采集/连接/推流命令、错误显式展示、协议版本不匹配、设置页低延迟/更新/回退命令 |
| `nsh/nsh.json` | 增加 `capabilities`：`host: ["audiolink.*"]`（最小授权）与 `windows: true`（保持 M1 桌面 App 可用；显式声明后其余能力按 NSH 规则被拒） |
| `nsh/tools/build-android-bundle.ps1` | 从仓库外调用 NSH 检查并构建 `AndroidApp.tsx` 到 `android/app/src/main/assets/nsh` |
| `nsh/README.md`、`android/AGENTS.md` | M2 说明、命令、AAR/bundle 流程与回退说明 |

未改动：`core/` 全部、`desktop/`、根 `Cargo.toml`/`rust-toolchain.toml`/`.cargo/config.toml`、`.github/workflows/release.yml`。`android/local.properties`、`keystore.properties`、`*.jks`、`jniLibs/*.so` 从本机主工作树复制并以 gitignore 排除，未入库。

## 2. NSH AAR 与 bundle：来源、获取与复现

### 2.1 `nsh.aar`

- 官方发行资产：`https://github.com/longbridge/nsh/releases/download/v0.10.0/nsh-embed-android.zip`（168,085,059 B，SHA-256 `d9d15c5fa2893718b47f308d44467ffa748c3b20a48a2e730219576ea9372db8`，与随附 `.sha256` 一致）。
- 解压得到 `nsh-embed-android/nsh.aar` 与 `nsh-dev.aar`；本阶段只取 release `nsh.aar`（`nsh-dev.aar` 会连接 `nsh dev` 且声明明文流量，不引入）。
- AAR 内含 `classes.jar`、`AndroidManifest.xml`（`minSdk 26`、`INTERNET`、`ACCESS_NETWORK_STATE`、`${applicationId}.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION`）、`proguard.txt`（keep `com.longbridge.nsh.**` 与 `org.rustls.platformverifier.**`）以及 `arm64-v8a`/`armeabi-v7a`/`x86_64` 三份 `libnsh.so`（构建随 APK 分 ABI 只打前两个 ABI）。没有从源码自行构建 AAR；直接使用官方匹配 v0.10.0 的产物并随仓库提交以便离线复现（不是 `nsh-dev.aar`）。
- 引入方式：`implementation(files("libs/nsh.aar"))`（官方文档的本地文件依赖形式；release/debug 共用 release AAR；`nsh-dev` 开发连接未接入）。`android/app/libs/README.md` 记录来源/校验值/许可。

### 2.2 嵌入 bundle

```powershell
# 仓库根执行；脚本切换 %TEMP% 调 NSH，避免根 .cargo/config.toml 的 build.target 影响 describe
pwsh nsh/tools/build-android-bundle.ps1            # 检查 + 构建到 android/app/src/main/assets/nsh
pwsh nsh/tools/build-android-bundle.ps1 -CheckOnly # 只做 nsh check nsh/AndroidApp.tsx
```

- 入口 `nsh/AndroidApp.tsx`；使用 `nsh 0.10.0 (138a434)` 本地 CLI。产物 5 个文件已随 APK 提交（`bundle.nshc` 由 `NshView.loadAssetBundle("nsh")` 读取，`bundle.js` 为源码便于审计/崩溃定位，`capabilities.json` 由 `nsh.json` 的 capabilities 生成）。
- 为什么不在 Gradle 里自动跑 `nsh build`：Android 构建机不要求安装 NSH；bundle 与 UniFFI 绑定一样作为可审计交付物入库，脚本保证可复现（改 TSX/文案后重跑脚本并提交资产）。
- `nsh check` / `nsh test` 结果见 §8。

## 3. 架构与宿主接入

```text
MainActivity（ComponentActivity）
├─ ShellPreference.isNshEnabled == true（默认 BuildConfig.NSH_SHELL_DEFAULT=true）
│    ├─ setContentView(NshView)              ← 不经 Compose AndroidView，避免 insets/重组干扰
│    ├─ NshView.setErrorListener / setParams({bridgeApi:1, shell:"android-host"})
│    ├─ NshHostBridge(activity, view)        ← 安装 host handlers、遥测轮询、发现协程
│    │    ├─ AudioLinkService.state (StateFlow) / start/stop/connect/startSend/stopSend/...
│    │    ├─ com.gotkicry.audiolink.core.telemetry() 1 Hz IO 缓存（引擎运行时）
│    │    ├─ discoverLanHosts(appContext)（onResume 启动 / onPause 取消）
│    │    ├─ LowLatencyPreference（设置项真相）
│    │    └─ UpdateController（检查/下载/安装，复用 UI 层更新逻辑）
│    └─ loadAssetBundle("nsh") → assets/nsh/bundle.nshc（TSX 轮询 host + 命令）
│         失败则写回 classic UI 并 recreate，不白屏
└─ false → 旧 Compose setContent { AudioLinkRoot(...) }（完整保留，设置页可切回 NSH）
```

- **权限/投影入口**：Activity 级 `registerForActivityResult` 负责 `POST_NOTIFICATIONS` 与 `RECORD_AUDIO`（拿到权限才切源）；`系统内录` 严格复用旧顺序：`AudioLinkService.setCaptureSource(SystemLoopback)` → `startActivity(MediaProjectionRequestActivity)`（先登记意图/补 FGS 位，再进系统授权页；授权回执仍由原 Activity 送回 Service）。
- **生命周期**：`NshView.destroy()` 在 `MainActivity.onDestroy()`；`NshHostBridge.close()` 取消协程、释放 `UpdateController`；`onResume/onPause` 启停局域网发现（离开前台释放 MulticastLock 与 UDP 资源）；`onNewIntent` 转发 `NshView.handleNotificationIntent`。
- **返回键**：Manifest 开 `enableOnBackInvokedCallback="true"`（Android 13+ NshView 注册回调、预测性返回；Android 9–12 NshView 在 `onBackPressed` 前拦截）；Android 8 由 `MainActivity.onBackPressed` 先调 `nshView.handleBack()`；TSX 侧用 `BackHandler.on("press")` 在设置页消费返回，主屏返回 false 交给系统退出。
- **配置变更**：Manifest 扩展 `configChanges`，旋转/字号/深浅/密度/语言时 Activity 不重建；`NshView` 自行跟随尺寸/主题并保持状态；NshView 读取 window insets（Activity 仍 `enableEdgeToEdge` + 透明系统栏，TSX 使用 `env(safe-area-inset-top/bottom)`）。
- **线程模型**：`NshView.handle` 回调在 UI 线程；状态请求只拼装不可变 Map（不阻塞）；FFI `telemetry()` 在 IO 协程采样缓存；发现流在 IO（`LanDiscovery` 自带 `flowOn(Dispatchers.IO)`）；命令全部转成现有 Service Intent/Activity 调用（它们本来就是异步请求式）。
- **不伪造**：无数据时状态显示 `—`/「未连接主机」/「尚无活动流」；错误来自 host 错误码与 Service/FFI 原始错误文本；无任何 mock 设备或指标。

## 4. Host 通道协议 v1（`nsh/host` ↔ `NshHostBridge`）

- **能力与函数名**：`nsh.json` 只授予 `capabilities.host = ["audiolink.*"]`；两个函数 `audiolink.v1.state`（全量快照）与 `audiolink.v1.command`（离散命令）。`nsh/host` 的调用都带 `{api:1}`；TSX 侧 4 s `timeout`，失败分档为 `E_TIMEOUT` / `E_UNAVAILABLE` / `E_API_VERSION` / `E_DENIED` / `E_HOST`，宿主业务错误码见下；UI 用错误卡片显式展示（不静默回退到假数据）。
- **响应信封**：成功 `{ok:true, api:1, state:{...}}` 或 `{ok:true, api:1, result:{accepted:true, command, message}}`；失败 `{ok:false, api:1, error:{code, message}}`。缺 `api` 或 ≠1 一律 `E_API_VERSION`。值只含 String/Boolean/Int/Long/List/Map：**无 null、无 Double**（缺省用 `""`/`-1`/`0` 哨兵），由 JVM 单测 `noNulls` 守护。
- **命令**（`NshHostProtocol.parseCommand` 校验参数；错误码 `E_INVALID_ARGS` / `E_UNKNOWN_CMD` / `E_BUSY` / `E_NOT_AVAILABLE` / `E_API_VERSION` / `E_INTERNAL`）：

| 命令 | 参数 | 宿主动作 |
|---|---|---|
| `service.start` / `service.stop` | — | 请求通知权限（如需）→ `AudioLinkService.start/stop` |
| `sender.connect` | `addr` 非空 | `connecting` 时拒绝 `E_BUSY`；请求通知权限 → `AudioLinkService.connect` |
| `sender.startSend` / `sender.stopSend` | — | `AudioLinkService.startSend/stopSend`（Service 内仍做门禁） |
| `capture.select` | `source`: `off`/`microphone`/`systemLoopback` | 关闭；麦克风走权限请求→拿到才 `setCaptureSource`；内录登记后启动 `MediaProjectionRequestActivity` |
| `peer.disconnect` / `peer.toggleMute` / `peer.setGain` | `peerIdHex`（+ `gainPermille` 0–2000 整数） | `AudioLinkService.disconnectPeer/toggleMute/setLocalGain` |
| `settings.setLowLatency` | `enabled` bool | `AudioLinkService.setLowLatency`（落盘，下次启动引擎生效） |
| `update.check` / `update.download` / `update.install` | — | 现有 `UpdateController`；后两者状态不满足拒绝 `E_NOT_AVAILABLE` |
| `discovery.refresh` | — | 重启 `discoverLanHosts` 协程 |
| `shell.useLegacy` | — | 写 `ShellPreference=false`，先送达回复再 `Activity.recreate()` |

- **状态快照**（`state`）：`api`、`host{platform,versionName,debug,shell}`、`service{...21 个现有 PlaybackUiState 字段}`、`engine{running,name,idShort,addr,canReceive,canSend,error}`、`peers[{idHex,idShort,name,addr,state,stateLabel,streaming,e2eLatencyUs,bitrateBps,lossPctX100,rttUs,localGainPermille,negotiatedFrameMs}]`、`peersNote`、`capture{selection,state,attempts,note,ringOverflowFrames,ringAvailableFrames}`、`sender{targetAddr,connecting,peerIdShort,peerState,peerStateLabel,sending,note,error,sessionDropped,sessionInbound,manualStopFor,autoStartedFor,hasSession}`、`telemetry{available,...14 个 FFI TelemetryView 标量，lossPctX100 整数化}`、`discovery{hosts[{id,name,addr,compatible}],failed,scanning}`、`settings{lowLatencyEnabled}`、`update{state,currentVersion,version,percent,message,notes,publishedAt}`、`hostNotice{code,message}`。
- **传输方式**：TSX 每 500 ms 调 `audiolink.v1.state`（单飞），命令后立即刷新；未使用 host event 推送（状态量小、实现简单；`host.on` 留作后续优化项）。
- 字段/命令变化必须同时改 `NshHostProtocol.kt`、`nsh/src/host.ts` 与本节，并递增 `API_VERSION`（两端都检查）。

## 5. Feature flag、回退与升级

- **默认值**：`BuildConfig.NSH_SHELL_DEFAULT` 由 Gradle 属性 `nshShellDefault` 生成，默认 `true`（保证 NSH 壳被默认真机测试）；`pwsh tools/gradlew.ps1 ... assembleDebug -PnshShellDefault=false` 可构建默认旧 Compose 的包（未在真机安装验证，只验证了默认路径与运行时切换）。
- **运行时开关**：`ShellPreference`（SharedPreferences 文件 `audiolink_shell`，key `nsh_shell_enabled`）优先于默认值。NSH 设置页「切换到经典界面」写 false + `recreate()`；旧 Compose 设置页「界面外壳」卡片「切换到新版 NSH 界面」写 true + `recreate()`。切换不停止 Service（实测前台服务、引擎、采集状态延续）。
- **失败回退**：`loadAssetBundle("nsh")` 返回 false 时记录 logcat、写 classic 并重建，避免资源损坏导致白屏；运行时致命 JS 错误由 `setErrorListener` 记录（`AudioLink` tag），未做自动回退（保守，避免掩盖问题）。
- **升级/回滚**：沿用同一 `applicationId=com.gotkicry.audiolink`、同一 release 签名（debug/release 共用 `keystore.properties`）、`allowBackup=false` 不变；实测 `adb install -r` 升级保留应用数据且证书一致，旧 Compose 回退只重建 UI 不改数据。

## 6. 界面与 Apple 风格基线（`docs/79` §6）

- 移动端单列布局：LargeTitle（「接收」/「发送」/「设置」）+ Callout 副标题 + 右上「设置」；底部 2 tab（接收/发送，48 dp 高 + safe-area bottom）；`Scroll` 内容随尺寸变化；控件来自 `nsh/base` `Button`/`Input`；无玻璃/渐变/阴影堆叠，内容层只用 `canvas`/`surface` token。
- 状态语义：`signal` 绿只用于音频流动/接收中（圆点 + 文案双通道），`accent` 蓝只用于主操作/选中/焦点，`warn`/`danger` 仅用于异常；每屏唯一实心主按钮（接收页开始/停止接收；发送页开始/停止推流）；采集源三选一用选中态（`bg-accent`）与 `selected` 语义。
- **Signal Ribbon**：接收页由真实播放环水位（`ringBufferedFrames / ringCapacityFrames`）驱动；发送页在 `sender.sending && capture.state=="Running"` 时以 0.45 活动指示电平流动——**不是**经校准的实时峰值表（Android 端 `PlaybackUiState` 目前没有峰值字段，已在 §9 记为诚实限制，不冒充真实电平）；`reduceMotion()` 时静止。
- 可访问性：Canvas 有 `role="image"` + 中英 label；tab bar `role="tablist"` + 按钮 `role="tab"`/`selected`；禁用态 `disabled:opacity-50`；电话/地址输入带 `accessibility` 原生输入与 `returnKeyType="go"`；状态不只靠颜色。
- 中英双语：`nsh/locales/app.yml` 新增 `m.*` 键（en + zh-CN），由 `t()` 按系统语言选择；旧 Compose 的 `UiStrings` 同步新增「界面外壳」三字段。iOS/Android 系统字体与字号缩放由 NshView 自动跟随。
- 已知外观细节：edge-to-edge 下滚动内容会从透明状态栏下穿过（截图 `21-after-start-send.png` 中停止推流按钮顶部与状态栏重叠）；M2 未加状态栏模糊/底色，列入后续打磨。

## 7. 真机验证（PJZ110，Android 16 / API 36，保留数据）

环境：`b82634a`；设备当前安装 `com.gotkicry.audiolink`（升级前 `1.0.2-alpha.1` / versionCode 10002，签名证书 SHA-256 `593b7766...493c3c`）；构建为 `app-arm64-v8a-debug.apk`（73,006,975 B，versionName `1.0.2-alpha.2`/10002，同签名）。升级用 `adb install -r`，**未卸载、未清数据**；`firstInstallTime=2026-11-06 17:01:59` 保持不变，`lastUpdateTime=2026-12-17 13:06:06`。

| 项目 | 结果 | 关键观察 / 证据（`target/evidence/nsh-m2/`） |
|---|---|---|
| 默认 NSH 界面启动 | ✅ 真机 | 初始显示「接收 / 前台服务未启动 / 开始接收」、引擎「引擎未启动」、指标 `—`、已连接设备 0 台；`01-launch-receive-top.png`、`uiautomator-launch.xml`、`ui-texts-launch.txt` |
| 真实局域网发现 | ✅ 真机 | 发现列表出现 `GOTKICRY_WORK 192.168.3.200:58290`（本机正在运行的旧 Tauri `audiolink-desktop`），来自 `discoverLanHosts`；`01-launch-receive.png`、`ui-texts-send-tab.txt` 等 |
| 开始/停止接收（Service + 通知 + FGS） | ✅ 真机 | 点「开始接收」→ 状态「正在监听 · 等待主机连接」，节点 `PHK110`/指纹 `ad1dbf940fdca2b9`/监听 `0.0.0.0:58290`，采样率 `48000 Hz`、输出缓冲 `3844 帧`、系统欠载 `0`、低延迟生效、队列 `1440/1440`；`dumpsys`：`isForeground=true foregroundId=4097 types=0x00000012`，通知 channel `playback`、`flags=ONGOING_EVENT|NO_CLEAR|FOREGROUND_SERVICE`、动作「停止」；点「停止接收」后 `dumpsys` 无服务记录。证据：`02-after-start-tap.png`、`dumpsys-service-after-start.txt`、`dumpsys-service-after-stop.txt`、`uiautomator-after-start.xml`、`uiautomator-after-stop.xml` |
| 发送页 / 采集源 / 连接主机 | ✅ 真机 | 发送页显示关闭/麦克风/系统内录三态与「开始推流」门禁；点击系统内录拉起系统授权页（`MediaProjectionPermissionActivity`），首屏文案与「下一步」/「取消」；证据：`03-send-tab.png`、`04-projection-consent.png`、`ui-texts-projection-consent.txt` |
| MediaProjection：整个屏幕授权 | ✅ 真机（授权与投影取得） | 首屏下拉选择「整个屏幕」→「开始」后回到应用；`dumpsys`：`types=0x32`（含 mediaProjection），`capture=SystemLoopback/Starting`；logcat 有 `AudioRecord.set ... inputSource 8 (REMOTE_SUBMIX)` 与 `RecordingActivityMonitor ... src:REMOTE_SUBMUX`；未启动引擎/未建会话，因此未验证真实系统音频内容采集与发送。证据：`12-projection-dropdown.png`、`13-projection-fullscreen.png`、`dumpsys-service-fullscreen-granted.txt`、`logcat-fullscreen-granted.txt` |
| MediaProjection：单个应用选择器 | ⚠️ 未取得投影（旧 Compose 同现象） | 选「单个应用」→ 系统应用选择器选 AudioLink 返回后，NSH 与旧 Compose 均 `capture=SystemLoopback/Idle`、`types=0x12`（未获投影）；系统日志显示选择器返回后 `MediaProjectionRequestActivity` 销毁但服务未收到 capture 结果。判断为设备/Oplus 选择器与现有 `MediaProjectionRequestActivity` 交互的既有行为，非 NSH 引入（旧 Compose 复测一致）；尚未定位根因。证据：`06-projection-consent3.png`、`10-legacy-send.png`、`logcat-projection-attempt.txt`、`logcat-legacy-projection.txt` |
| 麦克风权限 + AudioRecord 采集 | ✅ 真机 | 点「麦克风」弹出系统录音权限页（「使用应用时允许」等）；授权后 `RECORD_AUDIO granted=true`，`types=0x92`（含 microphone），采集源切到麦克风，采集环出现真实数据（授权后立即 `采集环溢出 3970688 · 采集环可读 9600`），状态由 Starting → 连接主机并启动引擎后 `capture=Microphone/Running`；证据：`17-mic-permission.png`、`18-after-mic-grant.png`、`ui-texts-after-mic-grant.txt` |
| Android → PC 真实连接与推流（低延迟档） | ✅ 真机 | 在 NSH 发送页输入 `192.168.3.200` 并「连接主机」→ 与旧 Tauri `GOTKICRY_WORK` 握手成功（`peers=1`、`engine=true`、`playing=true`）；点「开始推流」后 FFI `telemetry`: `peers=1 rtt=7111us bitrate=321232bps frame=10ms underruns=0 plc=0 lateDrops=0`，UI 显示 `网络往返 4.81–9.16 ms / 丢包 0.00% / 码率 323 kbps`、`queue=768/960`、`ring=0/2880`、`capture=Microphone/Running`；logcat 持续 `engine start: begin/done`、`captureRead n=256 p50≈1 ms p95≈20.4 ms`、`supply ... sealed frames` 与 `tx_primary frames` 递增。点「停止推流」码率归 0、按钮回「开始推流」；点「断开」后 `peers=0`、列表「0 台 / 尚未连接设备」。证据：`20-after-connect-tap.png`、`21-after-start-send.png`、`22-after-stop-send.png`、`23-after-disconnect.png`、`dumpsys-service-after-start-send.txt`、`logcat-after-start-send.txt`、`ui-texts-after-*.txt` |
| AudioTrack 低延迟播放 | ⚠️ 仅初始化/计数器验证，未验证真实入站音频 | 开始接收时播放器启动：`sampleRate=48000`、`channelCount=2`、`live` 生效、`actualBufferFrames=3844`、`trackUnderruns=0`、`queuedFrames=1248–1440/1440`；但未能组织可控的 PC→手机推流（旧 Tauri 为交互式运行，未自动广播），因此未验证真实入站 PCM 播放与听感。 |
| 设置：低延迟开关 | ✅ 真机 | 设置页显示 `v1 · 外壳 nsh`、`1.0.2-alpha.2 · debug`；点「已关闭」→「已开启」持久化生效（后续连接时 FFI 报 `frame=10ms`，引擎日志低延迟生效）；测试后已切回「已关闭」恢复原偏好；证据：`07-settings-top.png`、`ui-texts-lowlatency-on.txt`、`lowlatency-final.txt` |
| 设置：自更新检查入口 | ✅ 真机（检查逻辑） | 点「检查更新」真实请求 GitHub Releases，3 s 内显示「已是最新版本（1.0.2-alpha.2）」，无崩溃；未测试下载与安装（避免覆盖/额外安装包）；证据：`08-settings-update-check.png`、`ui-texts-settings-update.txt` |
| 旧 Compose 回退与切回 | ✅ 真机 | NSH 设置页「切换到经典界面」→ Activity 重建为旧 Compose 主页，前台服务/引擎/采集状态延续（`dumpsys` 仍 `isForeground=true types=0x92`）；旧 Compose 设置页显示「界面外壳 / 切换到新版 NSH 界面」，点击后回到 NSH 壳并显示同一服务状态（「已暂停 · 连接保持」「麦克风：正在采集」）。证据：`09-legacy-ui.png`、`ui-texts-legacy.txt`、`ui-texts-legacy-settings.txt`、`16-back-to-nsh.png` |
| 返回键 | ✅ 真机 | 在 NSH 设置页按系统返回键回到主屏（`BackHandler.on("press")` 消费），Activity 保持前台；主屏返回未测（留给系统退出）；证据：`uiautomator-after-back.xml`、`ui-texts-after-back.txt` |
| 旋转 / 配置变更 | ✅ 真机 | 锁定横屏后同一 `ActivityRecord{131246486 ... MainActivity}` 未重建；服务/采集继续 `capture=Microphone/Running`；截图 `24-rotated-landscape.png`、`uiautomator-rotated.xml`；测试后已恢复竖屏与自动旋转（`accelerometer_rotation=1, user_rotation=0, mCurrentOrientation=0`） |
| 前后台切换 | ✅ 真机 | HOME 后 2 s `dumpsys` 仍 `isForeground=true types=0x92`，回到应用为同一 top Activity，状态持续（`playing=true engine=true capture=Microphone/Running`） |
| 数据保留 / 签名 / 升级 | ✅ 真机 | `adb install -r` success；`firstInstallTime` 未变；安装包与设备原包证书 SHA-256 均为 `593b7766...`；见 `package-before.txt`、`package-after.txt`、`install.log`、`install-final.log` |
| 清理 | ✅ | 测试结束已 `am force-stop com.gotkicry.audiolink`（服务与发现协程停止），低延迟偏好恢复「已关闭」，旋转设置恢复；未卸载产品包、未清数据；未安装其它无关包。 |

## 8. 构建与测试

| 命令 | 结果 |
|---|---|
| `pwsh nsh/tools/nsh.ps1 check` | 通过（`Checked audiolink-nsh-bridge (784ms, 2 warnings)`，2 条为 core 既有依赖弃用警告）；`target/evidence-nsh-check.log` |
| `pwsh nsh/tools/build-android-bundle.ps1` | 通过；`nsh check nsh/AndroidApp.tsx` 通过，构建 36 ms，产物 5 文件（大小见 §1）；`target/evidence-nsh-build-android.log` |
| `pwsh nsh/tools/nsh.ps1 test` | **15 tests: 14 passed, 0 failed, 1 skipped**（4.0 s；含 7 个 Rust 单测、5 个 `AndroidApp.test.tsx` host mock UI 用例、2 个 M1 桌面 UI 用例；跳过的是 `#[ignore]` WASAPI 回环探针）；`target/evidence-nsh-test.log` |
| `pwsh tools/gradlew.ps1 -JavaHome 'C:\Users\liuzh\scoop\apps\corretto17-jdk\current' testDebugUnitTest -PskipRust=true` | 通过（原有 33 个 + 新增 `NshHostProtocolTest` 6 个；`-PskipRust=true` 因 core 零改动且从同一 HEAD 主工作树同步了既有 release `jniLibs/*.so`）；`target/evidence-gradle-test.log` |
| `… assembleDebug -PskipRust=true` | 通过（冷 Gradle 首次 2m05s，含测试编译；增量 17s → 1s）；产物 `app-arm64-v8a-debug.apk` 73,006,975 B / SHA-256 `f8e4e3ef...e9332`，`app-armeabi-v7a-debug.apk` 54,647,433 B；`target/evidence-gradle-assemble.log` |
| 未跑 | 根 `cargo fmt/clippy/nextest`（`core/`/`desktop/` 零改动，`Cargo` 配置未动）；`assembleRelease`/R8 未验证；Android Lint 未跑；`-PnshShellDefault=false` 包未构建/安装。 |

APK 体积说明：debug arm64 包内 `lib/arm64-v8a/libnsh.so` 为 53,707,160 B（官方 AAR 自带含符号的 `libnsh.so`，AGP `stripDebugDebugSymbols` 只提示无法 strip `libjnidispatch.so`，未剥离 `libnsh.so`；release 是否更小以及是否需要裁剪 ABI/符号未验）。这显著增大 debug 包，不阻塞 M2 功能验证，列入 §9。

> 2026-12-17 M4 更正（`docs/83-nsh-migration-m4.md` §5.1）：实测 APK 内 `libnsh.so` 的 `llvm-nm` 无符号，且大小从 AAR 内带符号版本 84,141,400 B 降为 53,707,160 B，说明 AGP 打包时实际已剥离 `libnsh.so` 符号/调试信息（并非“未剥离”）。另外 M4 已完成 release/R8 对照构建：arm64 release APK 61,018,701 B，其中 `libnsh.so` 仍占 88.0%；release 是否需 ABI 裁剪/精简仍属 M5 候选。

> 2026-12-17 M5 状态更新（`docs/84-nsh-migration-m5.md`）：M4 结论保持——Android 继续使用 `nsh.aar` + `NshView` + 现有 UniFFI/JNA 边界，不采用 nshm 直连（有触发条件再评估）；`libnsh.so` 剥离更正见上（AAR 内带符号 84.1 MB → APK 内 53.7 MB）。M5 已完成文档/设计收口、NSH 许可合规（`docs/compliance/nsh-aar-components.md` 等）与 updater 旧备份清理修复；代码签名证书、生产更新公钥/feed、8h soak 等外部条件项仍为 owner 待办（见 `docs/84`）。

## 9. 未验、已知问题与风险

- **PC→手机真实播放未验**：AudioTrack 低延迟初始化与计数器已验证，但未用可控 PC 发送端完成入站 PCM 播放与听感/端到端延迟测量；建议 M3 用 NSH Windows 壳或 `audiolink-tools` 构造自动化发送端。
- **MediaProjection「单个应用」选择器**：本机 Oplus/Android 16 上 NSH 与旧 Compose 均未拿到投影（见 §7）；「整个屏幕」可用；需定位 `MediaProjectionRequestActivity.onActivityResult`/结果回传或系统单应用会话配置差异。
- **采集状态显示 `Starting`**：系统内录授权后和麦克风授权初期 `CaptureUiState` 报 `Starting/Idle`（数据实际在采集环流动/引擎启动后变 `Running`）；属现有 `CaptureController` 状态机现象，NSH 如实展示；建议后续查状态推进与 UI 文案。
- **release/R8/包体**：未构建 release APK；AAR 自带 `proguard.txt` keep 规则但 R8 合并/资源裁剪、16 KB 对齐与 APK 体积未验；debug 包因 `libnsh.so` 达 73 MB。
- **权限/通知边界**：未测用户拒绝 `POST_NOTIFICATIONS`、拒绝 `RECORD_AUDIO` 后的界面提示（host 侧有 `mic_permission_denied` 提示与单测覆盖错误路径，但真机未逐一走）；系统通知折叠/点击动作只通过 `dumpsys` 验证。
- **返回/无障碍/主题**：未测 Android 8/9 的 `onBackPressed` 路径、预测性返回手势、主屏返回退出、TalkBack、最大字号、浅色模式截图；状态栏滚动穿透待样式打磨。
- **自更新**：只验证检查更新（真实网络）；下载、签名校验、安装未知应用授权与安装器流程未在 M2 重测（旧 Compose 逻辑原样保留；NSH 设置页调用同一 `UpdateController`）。
- **NSH 壳细节**：发送页 Signal Ribbon 电平是活动指示而非真实峰值；`capabilities.json` 的 `windows: true` 仅为保持 M1 桌面 App 可运行（Android 忽略）；未做主机事件推送（轮询 500 ms）；`nsh check` 主包装脚本只检查默认桌面入口，`AndroidApp.tsx` 由 `build-android-bundle.ps1 -CheckOnly` 检查。
- **许可合规**：NSH 为 Apache-2.0；`nsh.aar` 内嵌 `libnsh.so`（含 QuickJS 等运行库）与 Java 运行时代码。**未更新 `docs/compliance/THIRD-PARTY-NOTICES.md` / `license-report.md`**（它们是 `tools/license-audit.ps1` 生成物，本次未运行/未确认其覆盖本地 AAR 内嵌组件）；需合规补齐 NSH 及 AAR 内第三方声明（已列入 M3 前待办，未伪造为已完成）。仓库未新增任何密钥/签名文件。
- **其他**：`nsh/tools/nsh.ps1` 未改；`nsh.json` 显式 capabilities 后桌面 App 需 `windows: true`（已加，M1 桌面测试通过）；旧 Compose 的 `ThemePreference`（可手动浅/深）仍只作用于旧 UI，NSH 壳按基线跟随系统。

## 10. M3 建议

1. **Windows 桌面壳 M3**：托盘/后台、单实例、自启、`nsh/updater` 或保留自研更新、Inno Setup 安装/卸载、日志导出、窗口状态持久化；沿用本 PR 的 host 协议版本化与错误分档经验。
2. **真实双向音频回归**：自动化 PC 发送端 → Android 接收播放（验证 AudioTrack 低延迟/欠载/听感），并与 M2 已验证的 Android 麦克风→PC 通路组成真机回归脚本；补 8h soak。
3. **Android 嵌入收口**：定位单应用 MediaProjection 选择器与采集状态 `Starting`；评估裁剪 `nsh.aar`（仅 arm64-v8a/armeabi-v7a + 去符号）以缩小 APK；跑 release/R8 与 16KB 对齐验证；补浅色/TalkBack/大字号/Android 8 返回键走查。
4. **CI/合规**：在 Android job 或旁路 job 里加 `build-android-bundle.ps1 -CheckOnly` 与 `nsh test`；运行 `tools/license-audit.ps1` 并人工补 NSH AAR 内嵌组件声明；固定 `nsh.aar` 校验和检查脚本。

## 11. 证据索引（`target/evidence/nsh-m2/`，gitignored）

- 截图：`01-launch-receive-top.png`（默认 NSH 初始诚实空态）、`02-after-start-tap.png`（开始接收真实引擎/指标）、`03-send-tab.png`、`04-projection-consent.png`（系统授权页）、`06-projection-consent3.png`（单应用返回后）、`07-settings-top.png`、`08-settings-update-check.png`、`09-legacy-ui.png`（旧 Compose 回退）、`10-legacy-send.png`、`12/13-projection-*.png`、`16-back-to-nsh.png`、`17-mic-permission.png`、`18-after-mic-grant.png`、`21-after-start-send.png`（真实推流 323 kbps）、`22-after-stop-send.png`、`23-after-disconnect.png`、`24-rotated-landscape.png`、`25-final-launch.png`。
- `dumpsys` / logcat：`package-before.txt`/`package-after.txt`、`install.log`/`install-final.log`、`dumpsys-service-after-start.txt`、`dumpsys-service-after-stop.txt`、`dumpsys-service-after-start-send.txt`、`dumpsys-service-fullscreen-granted.txt`、`logcat-after-start-send.txt`、`logcat-projection-attempt.txt`、`logcat-legacy-projection.txt`（全量系统日志，约 530 KB）。
- UI 树：`uiautomator-*.xml` 与 `ui-texts-*.txt`（UTF-8 提取文本+坐标），对应每个阶段文案。

## 附录：复现命令

```powershell
# 1) 生成嵌入 bundle（需本机 NSH 0.10.0；脚本自动从 %TEMP% 调用）
pwsh nsh/tools/build-android-bundle.ps1

# 2) NSH 检查/测试
pwsh nsh/tools/nsh.ps1 check
pwsh nsh/tools/nsh.ps1 test

# 3) Android 单测与构建（core 未改时可用 -PskipRust=true 并确保 jniLibs 已有 release .so）
$env:GRADLE_USER_HOME = 'C:\_Project\AudioLink\.gradle-home'
pwsh tools/gradlew.ps1 -JavaHome 'C:\Users\liuzh\scoop\apps\corretto17-jdk\current' testDebugUnitTest -PskipRust=true
pwsh tools/gradlew.ps1 -JavaHome 'C:\Users\liuzh\scoop\apps\corretto17-jdk\current' assembleDebug -PskipRust=true

# 4) 保留数据的真机覆盖安装（同一签名/applicationId）
adb install -r android/app/build/outputs/apk/debug/app-arm64-v8a-debug.apk
adb shell am start -n com.gotkicry.audiolink/.MainActivity
```
