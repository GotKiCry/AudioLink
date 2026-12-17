# 低延迟模式热切换：切换即自动重启引擎（2026-12-17）

> **2026-12-17 后续更新（历史事实保留）**：本文 Android 一节提到的旧 Compose `UiStrings.kt` / `SettingsScreen` 已随旧 Compose UI 删除；低延迟热切换行为、`AudioLinkService.setLowLatency`、`NshHostBridge` 命令与 NSH 最新文案（“切换后自动重启音频引擎立即生效，当前发送/接收会短暂中断。”）全部保留，NSH 是 Android 唯一 UI。详见 [`docs/86-android-ui-redesign.md`](86-android-ui-redesign.md)。

实现并验证了「低延迟模式」开关从“只写偏好、下次启动引擎生效”改为**切换后自动重启音频引擎/内核，立即以新帧长生效**（不重启整个应用）。旧文档 `docs/81-nsh-migration-m2.md`、`docs/82-nsh-migration-m3.md` 中“下次启动引擎生效”的描述是当时的历史事实，由本文档更新现行行为。

## 背景与目标

- Windows NSH 桥接（`Core.set_low_latency`）此前只写 `core/settings.json`，`Service::new` 启动时读一次；运行中切换要重开应用/引擎。
- Android `AudioLinkService.setLowLatency` 此前只落盘 `LowLatencyPreference` 并更新水位默认值，引擎帧长要等下次 `engineStart`。
- Owner 要求：低延迟应直接应用；自动重启**引擎/内核**（不是重启整个应用）。引擎未运行时只保存偏好，下次启动自然生效。

## Windows（NSH Rust service + TSX）

### 行为

1. `Core.set_low_latency(enabled)`（`nsh/ext/audiolink-nsh-bridge/src/lib.rs`）：
   - 沿用 `settings::set_low_latency` 原子写 `core/settings.json`（保留未知键）；
   - 通过 `service::request_low_latency(enabled)` 向**已存活**的 service 线程发送 `Command::SetLowLatency(enabled)`（`send_if_alive`，不会为保存偏好而启动已停止的服务）；
   - 立即返回设置快照，不阻塞 UI 线程。
2. service 线程 `Service::apply_low_latency`（`service.rs`）：
   - 纯判定 `low_latency_action`：同值 → 不重启；引擎未运行 → 只更新内存值/`codec_summary` 并写快照 notice；引擎运行 → 热重启；
   - 重启前先把快照 `phase` 置为 `restarting`、`notice` 置为“正在重启音频引擎…”，并递增 `engine_generation`，使旧引擎在途的 async 完成事件（connect/send/disconnect/loopback）全部作废；
   - 复用既有优雅收尾路径 `shutdown_service`：停止本机回环、丢弃 advertiser/browser、对所有 sending 调 `stop_send`、对已有 peer 调 `disconnect`，最后 `engine.shutdown().await` 等待音频线程退出；
   - `reset_after_restart` 一致清空 `sending` / `send_pending` / `stop_pending` / `send_failed` / `connect_pending` / `disconnect_pending` / `loopback*` 及旧设备描述，旧 loopback 任务若在重启后才成功返回，会被识别为过期并关闭其独立 peer engine；
   - 用新 `low_latency` 重新计算 `codec_summary`，重新执行 `start_engine()`（新 `codec_config` → 10 ms / 20 ms Opus 帧）、accept loop、advertiser、browser；
   - 成功：`phase = running`，notice 追加“低延迟模式已生效…/已切回标准模式…；原有连接与音频流已中断，请重新连接”，记录日志；失败：保留真实 `start_engine` 错误并加前缀“低延迟重启失败：…”，notice 提示重启失败，不让 UI 误报成功；
   - `wants_broadcast`（用户的广播意图）保留：重启后不会凭空保留旧 peer 对象；重新连接/发现后若广播仍处于开启且对端在推流，沿用既有 reconcile 策略自动开流；
   - 本机回环（loopback）在重启时按策略停止，重启后**不自动继续**，UI 显示为关闭（`loopback.phase = off`），用户可手动重新开启。
3. `CoreSnapshot.phase` 新增 `restarting`；`SettingsSnapshot.low_latency` 文档更新为持久偏好（运行中热应用）。
4. TSX（`nsh/App.tsx`、`nsh/locales/app.yml`）：
   - 文案改为“低延迟模式”，说明“切换后会自动重启音频引擎立即生效；当前连接与音频流会短暂中断，重启后需重新连接”；
   - 状态徽标/托盘/状态文本支持“正在重启引擎…”；设置页低延迟行显示重启中/成功 notice/失败错误，重启中禁用开关与广播按钮；
   - 日志文字更新为 `low latency set to <bool> (requesting engine hot-apply)` 等。

### 失败与边界

- 重启失败（例如端口/身份/音频线程启动失败）时快照 `phase` 为 `error`、`error` 含真实根因；设置页行内显示“重启音频引擎失败：<error>”。
- 重启期间尝试退出/停止：`Core.shutdown(grace_ms)` 的超时语义不变；service 线程完成当前重启后处理后续命令。
- 重启只重建引擎，不退出 NSH 应用/窗口，不重启托盘与窗口状态。
- 当前连接与流会短暂中断；重启后需重新连接（或等对端主动重连）。

## Android（Kotlin service + NSH host + classic Compose）

### 行为

1. `AudioLinkService.setLowLatency(context, enabled)`（`AudioLinkService.kt`）：
   - 先读旧持久值，再 `LowLatencyPreference.setEnabled` 落盘（沿用 `apply()`）；
   - 同步更新 companion 会话镜像 `lowLatencyEnabled` 与水位默认值 `requestedQueueTargetFrames = LowLatencyDefaults.queueTargetForSwitch(enabled)`；
   - 同值（`previous == enabled`）直接返回，不重启；
   - 通过 `activeInstance`（`onCreate` 登记当前实例、`onDestroy` 先摘除并置 `destroyed = true`）把重启动作 `mainHandler.post` 到该 Service 主线程；执行时再次检查实例未销毁且仍是 `activeInstance`，避免对旧实例/销毁中的实例操作；
   - 引擎正在运行或启动中（`EngineLifecycle.isActive = requested && !closed`）且本次引擎实际使用的 `engineLowLatency != 当前期望值` 时，执行 `stopEngine(); startEngine()`；`startEngine` 在 `engineOperations` 队列里排在同实例 stop 之后，执行时重新读取新的 `lowLatencyEnabled` 传给 `EngineStartConfig.lowLatency`；
   - `engineLowLatency` 在每次 `engineStart` 实际执行时记录，用于合并快速连点/重复请求，避免对同一个最终值重复重启；
   - 引擎未运行（或服务实例不存在）时只保存偏好并更新镜像/水位，下次启动自然使用新值；
   - 不停止前台服务、不重建 Activity/应用；`AudioTrack` 播放器保持运行。重启只重建引擎，当前连接/音频流短暂中断：`stopEngine` 清空 `peersState`/对端查询 generation，`syncSenderWithPeers` 会收敛会话与 `localSendStarted`，重启后需要重新连接/重新推流（与现有发送源跨态切换重启同一策略）；接收端新流建立后继续按帧长联动/协商调整水位。
2. 纯判定 `LowLatencyHotApply.shouldRestartEngine(valueChanged, engineActive)`（新文件 `LowLatencyHotApply.kt`）负责“值变了且引擎活跃才重启”，并有 JVM 单测 `LowLatencyHotApplyTest`。
3. `NshHostBridge` 的 `settings.setLowLatency` 与旧 Compose `SettingsScreen` 开关都调用上述 `AudioLinkService.setLowLatency`；`NshHostProtocol.SettingsSnapshot.lowLatencyEnabled` 仍从 `LowLatencyPreference.isEnabled` 读取，写入后立即反映新值。
4. 文案：
   - NSH Android `nsh/locales/app.yml`：`m.low_latency_setting` 改为“低延迟模式 / Low latency mode”，新增 `m.low_latency_setting_hint`（自动重启立即生效、当前发送/接收短暂中断），`AndroidApp.tsx` 设置卡显示提示；
   - 旧 Compose `UiStrings.kt` 中英文 `lowLatencyHint` 去掉“下次启动引擎生效”，改为自动重启引擎立即生效并提示中断；
   - `LowLatencyPreference`、`SettingsScreen`、`AudioLinkService` 注释同步现状。

## 验证（本机 2026-12-17）

已跑命令与结果：

- `pwsh nsh/tools/nsh.ps1 check`：通过（Rust bridge check/build）。
- `pwsh nsh/tools/nsh.ps1 test`：34 tests，33 passed，0 failed，1 skipped（`loopback_real_wasapi` 需真实 WASAPI 端点，保持 ignored）。包含：
  - Rust `service::tests::low_latency_action_matrix`；
  - `App.test.tsx` 新增“toggling low latency restarts the running core engine and applies the new frame length”：在 headless 真实 core 上切换开关，验证 `phase` 回到 `running`、`codecSummary` 在 10 ms/20 ms 间切换、notice 表示生效，并切回初始值。
- `pwsh nsh/tools/build-android-bundle.ps1`：通过，重新生成 `android/app/src/main/assets/nsh/{app.json,bundle.js,bundle.js.map,bundle.nshc,capabilities.json}`。
- `pwsh tools/gradlew.ps1 -JavaHome 'C:\Users\liuzh\scoop\apps\corretto17-jdk\current' testDebugUnitTest`：通过（含新增 `LowLatencyHotApplyTest`）。
- `pwsh tools/gradlew.ps1 -JavaHome 'C:\Users\liuzh\scoop\apps\corretto17-jdk\current' assembleDebug`：通过。
- `pwsh nsh/tools/package-windows.ps1`：通过，生成 `AudioLink.exe`、`AudioLink-setup.exe`、`AudioLink.zip`（命名保持去 NSH 后缀）。

本地构建产物（未提交，供 owner 测试）：

| 产物 | 大小（字节） | SHA-256 |
|---|---:|---|
| `nsh/.nsh/out/AudioLink/AudioLink.exe` | 37,126,656 | `88CBCA6CB05A1F2DC35CDB3962564EACC8710E0450641BF338E25FF8173E37D5` |
| `nsh/.nsh/out/AudioLink-setup.exe` | 19,120,004 | `436491E193DB6FCD93574D85BB691DDC0BCB162FF7A0D0D6C05EBE1477F2763E` |
| `nsh/.nsh/out/AudioLink.zip` | 25,946,790 | `AEAD01FD8B28EB0DF67EBFC67A70BB421D95B4635D3F9CA5B197BC2479C031FF` |
| `android/app/build/outputs/apk/debug/app-arm64-v8a-debug.apk` | 78,172,334 | `7B2ED7CBEAE9348B88476B21F6120F5A32C6861C1A00DD8784FE7CE01ED0E570` |
| `android/app/build/outputs/apk/debug/app-armeabi-v7a-debug.apk` | 58,053,396 | `23F5844AC9D75B67DBDA522EB8E67D21F72FD6F2226EDB5B43591699C0FEEE39` |

## 未验 / 注意点

- 未做真实 GUI 鼠标/键盘交互验证（遵守禁鼠标/键盘约束）；Windows 热重启已在 headless `nsh test` 真实 core 上验证，未手工点选托盘/设置页观察真实音频流中断与重连。
- 未在真机 Android 上验证切换瞬间的听感中断、对端重连/重新协商与新帧长实际生效（仅 JVM 单测 + APK 构建通过）；Android 引擎重启沿用现有 `EngineLifecycle`/`peers`/状态清理路径。
- Windows 未在真实局域网对端连接/本机回环运行中执行低延迟切换；按代码路径会停止回环并断开现有 peer，UI 状态与 notice 如实反映，但实际对端重连时序未真机验证。
- 自动重启失败路径有单元/快照字段与 UI 显示代码，未在真机/打包 GUI 上人为注入启动失败验证。
