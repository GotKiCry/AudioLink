# 延迟优先 / 稳定优先选项 + 移除低延迟模式开关

日期：2026-12-18。分支 `GotKiCry/audio-name`，基线提交 `d1ea0cd`。承接
[docs/85](85-low-latency-hot-apply.md)（热切换机制）与
[docs/89](89-low-latency-hold-budget.md)（Hold 预算封顶、10 ms 单调映射、快升慢降）。

## 1. Owner 决定

> 应该增加选项，延迟优先就保持当前上限，如果是稳定优先就提高上限。并且低延迟模式开关去掉，
> 只用当前低延迟模式，只靠调整上限去确保稳定性。

落地口径：

- **低延迟模式恒开**：不再有用户开关；引擎始终使用当前低延迟配置
  `CodecConfig::m1_low_delay_tight()`（10 ms Opus 帧、10 ms 发送节奏）。
- **只调抖动上限**：延迟优先保持 120 ms；稳定优先提高到 250 ms。不自动切 20 ms 帧，
  不改 10 ms 低延迟发送。
- 旧配置 `lowLatency`（NSH `settings.json`）与 `low_latency`（Android SharedPreferences）
  直接忽略，不做迁移 UI、不保留回退开关。

## 2. 选项语义与上限数值

| 选项 | 默认 | 接收端抖动上限 | 说明 |
|---|---|---:|---|
| 延迟优先 `latency` | 是 | 120 ms | 与既有行为/原 `MAX_TARGET_MS` 完全一致 |
| 稳定优先 `stability` | 否 | 250 ms | 覆盖实测到达停顿峰值 218 ms 并留余量；网络抖动时更稳，但延迟更高 |

- 250 ms 覆盖 Owner 提供的当前实测到达停顿峰值 218 ms 并留余量（`docs/89` 记录的 Android
  10 ms 现场 103 个采样窗内已有 33 次 >50 ms、4 次 >100 ms 停顿，峰值 117.5/121.2 ms）；
  队列容量随上限公式自动放大。
- 切换选项只影响接收侧的抖动深度上限及其派生量（队列容量、掩盖上限、重排 target 边界、
  1 Hz / 相对迟到 / 实测缺口映射与快升慢降边界），不改变发送帧长或 10 ms 发送节奏。
- 保留 `docs/89` 的 Hold 预算封顶 20 ms（10 ms 档 2 帧、20/40/60 ms 档 1 帧）、单调 10 ms
  映射与快升慢降（5 个稳定窗口降一档）。

## 3. 核心引擎：可配置抖动上限

改动文件：`core/crates/audiolink-engine/src/runtime.rs`、
`src/runtime/jitter.rs`、`src/runtime/playout_tests.rs`、`src/lib.rs`。

- `EngineConfig` 新增 `jitter_max_ms: u32`，默认 `DEFAULT_JITTER_MAX_MS = 120`
  （`EngineConfig::new` 与 `with_jitter_max_ms()` builder）；公开常量：
  `DEFAULT_JITTER_MAX_MS = 120`、`STABLE_JITTER_MAX_MS = 250`、
  `MIN_JITTER_MAX_MS = 60`、`MAX_JITTER_MAX_MS = 500`。
- `Engine::start` 校验合法范围 `60..=500`，越界返回 `BadRequest` 并在 context 点名
  `jitter_max_ms`，不做静默夹取。
- 原编译期 `MAX_TARGET_MS = 120` 不再作为运行时上限；`jitter.rs` 中的所有相关函数改为
  显式接收 `max_target_ms`（或由控制器持有该配置）：
  `playback_queue_frames`、`rescale_depth_frames`、`map_jitter_frames`、
  `rise_target_for_measured_gap`、`publish_target`、`AdaptiveJitterDepth::new/observe* /
  raise_to / set_frame_ms`、`PlayoutDepthState::new/action`、`PacketReorderBuffer::new /
  set_target_frames`。
- `run_session` 从 `EngineConfig.jitter_max_ms` 取值并传入接收态、控制器、重排窗口、
  掩盖上限、重排 target、流协商换档 `retarget/rescale_depth_frames`、队列容量、
  `playout_main` 与按实测缺口升档；所有 clamp/容量/掩盖/重排都使用同一配置值。
  模块内仅在测试里保留 `DEFAULT_MAX_TARGET_MS` / `STABLE_MAX_TARGET_MS` 常量，不再有
  运行期硬编码 120。
- 未改动 wire / ALP2 / golden vectors / 冻结 `StreamStats` 字段。
- 保持 `playback_queue_frames` 公式：
  `上限 + REORDER_CAPACITY_MS(60) + QUEUE_BATCH_HEADROOM_MS(120)`，下限 16 帧：
  - 延迟优先 120 ms：10 ms 档 `300 ms → 30 帧`；20 ms 档 `15 → 下限 16 帧`（行为不变）。
  - 稳定优先 250 ms：10 ms 档 `430 ms → 43 帧`；20 ms 档 `430 ms → 22 帧`。
  - 250 ms 下 10 ms 档最大目标 25 帧，掩盖让位线 `25 + 6 = 31 帧`，仍低于容量 43 帧；
    218 ms 停顿后成批回包约 22 帧，落在余量内，因此不调整原有的 120 ms 档 burst headroom
    常量；新增单元测试钉住容量/掩盖线/映射。
- 新增集成测试 `tests/engine/jitter_priority.rs`：默认 120、越界 59/501 被拒绝、
  稳定优先 250 ms 下真实 10 ms 回环 15 拍正常交付且 `plc_count = 0`。

## 4. FFI / UniFFI 绑定

改动文件：`core/crates/audiolink-ffi/src/engine_bridge.rs`、
`src/kotlin_guard.rs`、`bindings/kotlin/com/gotkicry/audiolink/core/audiolink_ffi.kt`、
相关 FFI 测试与 example。

- `EngineStartConfig` 移除 `low_latency`，新增 `jitter_max_ms: u32`（`#[uniffi(default = 120)]`）。
- `engine_start` 始终设置 `engine_config.codec = CodecConfig::m1_low_delay_tight()`，
  并把 `config.jitter_max_ms` 传给 `EngineConfig.jitter_max_ms`。
- 按 `bindings/README.md` 用 `uniffi-bindgen` 重新生成 Kotlin 绑定并入库：
  `EngineStartConfig.jitterMaxMs: UInt = 120u`，转换器 read/allocationSize/write 同步。
- `kotlin_guard.rs` 新增护栏：生成物必须含 `jitterMaxMs` 默认 120 且不再出现
  `lowLatency` 字段；原有 record 字段一致性/三处写全字段/块注释护栏继续覆盖。
- 引擎生命周期单测补充：`jitter_max_ms=10` 被内核 `BadRequest` 拒绝（证明字段透传）、
  250 ms 可启动且同配置幂等、仅上限不同按配置冲突返回 `Busy`（热切换由上层重启引擎）。

## 5. 移除低延迟模式开关与旧配置忽略

### 5.1 Windows NSH（Rust bridge + TSX）

改动文件：`nsh/ext/audiolink-nsh-bridge/src/{settings.rs,model.rs,service.rs,lib.rs}`、
`nsh/App.tsx`、`nsh/locales/app.yml`、`nsh/App.test.tsx`、`nsh/src/host.ts`（Android 宿主侧）、
`nsh/README.md`。

- `settings.json` 新键 `jitterPriority: "latency" | "stability"`，默认 `latency`；
  未知/损坏值回落默认并标 `source = "default"`；写入时保留其它未知键。
  旧 `lowLatency` 键被 serde 当作未知字段忽略，不读取、不迁移。
- `Core.set_jitter_priority(String) -> SettingsSnapshot` 替代 `Core.set_low_latency(bool)`；
  `SettingsSnapshot` 暴露 `jitterPriority` / `jitterPrioritySource` / `jitterMaxMs`；
  `CoreSnapshot` 暴露当前生效的 `jitterMaxMs`。
- Service：`codec_config()` 恒返回 `CodecConfig::m1_low_delay_tight()`；主引擎与回环对端
  启动配置都传 `jitter_max_ms = priority.jitter_max_ms()`（120 / 250）。
  运行中切换通过 `Command::SetJitterPriority` 触发与原低延迟热切换同一套
  `restarting → shutdown_service → reset_after_restart → start_engine` 流程：
  重启后旧连接/音频流中断需重新连接，回环对端停止不自动重启；引擎未运行时只保存并在
  下次启动生效。
- 热切换判定 `jitter_priority_action` 矩阵单测覆盖 Unchanged / SaveOnly / RestartEngine。

### 5.2 Android（Kotlin 宿主 + NSH 页面）

改动文件：`android/app/src/main/kotlin/com/gotkicry/audiolink/service/` 与 `shell/`：

- 新增 `JitterPriority.kt`：`Latency("latency", 120)`、`Stability("stability", 250)`，
  `DEFAULT = Latency`，未知值 `fromWire` 回落默认。
- 新增 `JitterPriorityPreference.kt`：SharedPreferences 键 `jitter_priority`（与白名单共用
  `audiolink_power` 文件）；只解码字符串，旧 `low_latency` 布尔键从不读取、直接忽略；
  读写异常 / 类型损坏回落 `Latency`。单测 `JitterPriorityTest` 覆盖默认值、120/250、
  旧布尔值忽略与热切换判定。
- 删除 `LowLatencyPreference.kt`、`LowLatencyHotApply.kt` 及旧测试；新增
  `JitterPriorityHotApply.kt`（同 `shouldRestartEngine(valueChanged, engineActive)` 语义）。
- `AudioLinkService`：
  - 移除 `lowLatencyEnabled` 会话镜像 / `setLowLatency` / 旧档位水位默认值；
  - `jitterPriority` 会话镜像在 `onCreate` 从偏好读入，`setJitterPriority(context, priority)`
    落盘 + 更新镜像 + 引擎运行中时经主线程 `stopEngine(); startEngine()` 热重启；
  - `engineStart` 传 `jitterMaxMs = priority.jitterMaxMs.toUInt()`，内核恒以 10 ms 帧启动；
  - 初始输出水位固定为 20 ms（960 帧）；`applyNegotiatedFrameWatermark` 保持既有规则：
    协商 10 ms → 960 帧（20 ms），旧对端 20 ms → 1440 帧（30 ms），同值幂等、断流不重置；
  - `dump` 输出 `jitterPriority` / `jitterMaxMs` 便于真机取证；
  - `PlaybackUiState.lowLatency` 保留为 AudioTrack 性能模式只读状态（不是开关）。
- Host 协议（`NshHostProtocol.kt` / `NshHostBridge.kt` / `nsh/src/host.ts`）：
  - 状态 `settings.lowLatencyEnabled` 替换为 `settings.jitterPriority`（`"latency" | "stability"`）；
  - 命令 `settings.setLowLatency` 替换为 `settings.setJitterPriority`（参数 `priority`，
    协议层校验取值），旧命令按 `E_UNKNOWN_CMD` 拒绝；
  - 按 `docs/86` 先例保留 host 协议 `API_VERSION = 1`（两端同版本发布、就地替换旧设置字段/
    命令，文档在此说明；如需保留旧字段兼容性需走后续 API 版本升级）；
  - 只读的 `service.lowLatency`（AudioTrack 性能模式实测状态）保留。
- `LowLatencyDefaults.kt` 精简为固定的初始水位 `initialQueueTargetFrames()` 与既有
  `queueTargetForNegotiatedFrame` / `shouldResetForNegotiatedFrame`；`LowLatencyDefaultsTest`
  更新为 8 项（覆盖初始 960 与协商水位真值表）。

## 6. UI 与中英文文案

- Windows `nsh/App.tsx` 设置页与 Android `nsh/AndroidApp.tsx` 设置页：
  - 删除低延迟开关控件与相关说明/状态；
  - 新增「延迟优先（120 ms） / 稳定优先（250 ms）」二选一分段控件：
    - Windows 使用 `role="group"` + `role="radio"` + `selected` /
      `accessibilityState.checked` + `accessibilityLabel` + `testID="jitter-priority-{latency,stability}"`；
    - Android 使用既有 `ToggleGroup` + `Toggle`（`pressed`、`disabled`、
      `accessibilityLabel`、`testID="jitter-priority-{latency,stability}"`）；
  - 说明文案：延迟优先保持低延迟 / 120 ms 上限；稳定优先放宽到 250 ms 抖动缓冲，网络抖动时
    更稳但延迟更高；切换后自动重启音频引擎立即生效，当前连接/音频流短暂中断需重新连接。
- `nsh/locales/app.yml` 同步中英文：删除 `m.low_latency_setting*` 与
  `settings.low_latency_*`；新增 `m.jitter_priority_*` 与 `settings.jitter_priority_*`；
  保留只读 AudioTrack 状态文案 `m.metric_low_latency` / `m.low_latency_on/off`。
- 测试更新：
  - `nsh/App.test.tsx`：设置页显示新分段控件与无障碍 radio 角色、旧开关文案/Core 方法不存在、
    默认配置属性存在；切换稳定/延迟优先时持久化、内置真实 core 热重启、`jitterMaxMs`
    120↔250、`codecSummary` 恒为 10 ms，并在测试末尾恢复初始偏好。
  - `nsh/AndroidApp.test.tsx`：设置页无低延迟模式文案/无 `settings.setLowLatency` 命令，
    点击两个分段发送 `settings.setJitterPriority` 并更新状态。
  - `NshHostProtocolTest`：新状态字段、命令参数校验、非法值拒绝、旧命令拒绝、
    `service.lowLatency` 只读字段保留。
- 同步更新 `docs/manual/troubleshooting.{zh-CN,en-US}.md` 与
  `docs/manual/user-guide.{zh-CN,en-US}.md` 中的上限/水位/设置说明。

## 7. 验证与本地构建结果

| 命令 | 结果 |
|---|---|
| `cargo fmt --all --check` | 通过 |
| `cargo clippy --workspace --exclude audiolink-desktop --all-targets --all-features -- -D warnings` | 通过（0 警告） |
| `cargo test -p audiolink-audio` | **69 passed** |
| `cargo test -p audiolink-engine --lib` | **234 passed**（含新增稳定优先容量/映射/250 上限测试） |
| `cargo test -p audiolink-proto` | **15 + 9 passed**（golden/roundtrip 无回归） |
| `cargo test -p audiolink-ffi` | **30 unit + 1 capability + 1 engine_restart + 1 frame_length_negotiation passed**（含 kotlin_guard 新护栏） |
| `cargo test -p audiolink-engine --test engine` | **69 tests：66 passed / 3 failed**（详见下） |
| `pwsh nsh/tools/nsh.ps1 check` | 通过 |
| `pwsh nsh/tools/nsh.ps1 test` | **48 tests：47 passed / 0 failed / 1 skipped**（`loopback_real_wasapi` 需真实 WASAPI 端点） |
| `pwsh nsh/tools/build-android-bundle.ps1` | 通过；`bundle.js` 93,800 B / `bundle.nshc` 128,138 B |
| `pwsh tools/gradlew.ps1 -JavaHome 'C:\Users\liuzh\scoop\apps\corretto17-jdk\current' testDebugUnitTest assembleDebug` | **BUILD SUCCESSFUL**；29 suites / **245 tests / 0 failures / 0 errors**；`buildRustCore` 重建双 ABI release `.so` |
| `pwsh nsh/tools/package-windows.ps1` | 通过；重建 bridge、runner、NSH bundle、zip 与安装器 |

`cargo test -p audiolink-engine --test engine` 全量并行运行时的 3 个失败：

- `queue_reject_burst::queue_rejects_under_wifi_style_bursts`：B=8（单跑复测 B=10）；
  `docs/76/78/84/88/89` 已记录的负载敏感既有 flaky，本轮未改 120 ms 档 headroom/阈值，
  未掩盖。
- `silence_frame_continuity::tone_to_silence_transition_stays_continuous_without_plc`：
  20 ms 分支偶发 `underruns=1`；单跑复测通过。`docs/89` 已记录为既有计时/负载 flake。
- `multi_session::one_capture_feeds_eight_receivers`：全量并行下 8 路中有 2 路少约 42%；
  单跑复测 8 路样本量全部 470400 通过。属并行负载敏感，与本改动无逻辑交集，本轮未改其阈值。
- 新增的 `jitter_priority::*` 3 项在两次全量/单跑中均通过。

本地构建产物（未提交、未上传）：

| 产物 | 大小（字节） | SHA-256 |
|---|---:|---|
| `android/app/build/outputs/apk/debug/app-arm64-v8a-debug.apk` | 68,389,355 | `D25FF8A4A6A0C22CFF76FD58897C36D94429565B890DE351E9E7B85C8BF9EDAB` |
| `android/app/build/outputs/apk/debug/app-armeabi-v7a-debug.apk` | 48,254,901 | `02127035BFDE6753EF26CFB4CBF3891A29C7438DF948A6184CFAEA67ABCFA0D4` |
| `nsh/.nsh/out/AudioLink/AudioLink.exe` | 37,139,456 | `42A0AC5A84C98542A62A436BD952FFB233A5E51445440C064E9943F2CDEEDBE4` |
| `nsh/.nsh/out/AudioLink-setup.exe` | 19,123,057 | `2E429A139FCA874A2ED851146F97127A2F90B15AB5E9CB3AB6919B4D5BFF241A` |
| `nsh/.nsh/out/AudioLink.zip` | 25,953,870 | `220C84C0BC347587769EC1D0C4D7C953717C4A1DDE9AE61D7D64DEEBF46CA875` |

## 8. 真机验证状态（PJZ110 `3B1F56E5MS136TVV`）

- 设备在线。未卸载、未清数据、未改系统设置：
  `adb -s 3B1F56E5MS136TVV install -r android/app/build/outputs/apk/debug/app-arm64-v8a-debug.apk`
  成功；`firstInstallTime` 仍为 `2026-09-22 14:33:07`，`lastUpdateTime` 更新为
  `2026-12-18 12:02:56`。
- 安装前读取旧 `shared_prefs/audiolink_power.xml` 确认存在旧布尔键
  `<boolean name="low_latency" value="true" />`；新版本启动后不读取/不迁移该键。
- 冷启动 `MainActivity` 成功（`Status: ok` / `LaunchState: COLD`，进程存活，logcat 无
  `AndroidRuntime:E` 崩溃），说明新绑定 checksum 与 NSH bundle 可用。
- **未做 `dumpsys activity service com.gotkicry.audiolink/.service.AudioLinkService` 的引擎运行读数**：
  前台服务需由界面点击启动，而本任务禁用宿主鼠标/键盘自动化，未用设备输入代点；因此
  真机上未采集 `jitterMaxMs`/`jitterPriority` dump 行。可在 owner 点按「开始接收」后复跑
  dumpsys 核对。

## 9. 未验 / 风险清单

- **真机 Wi-Fi / 声学延迟未验**：无目标设备上的 10 ms 真实 Wi-Fi 到达停顿/成批回包抓包，
  未测 250 ms 上限下真实流量的队列水位/欠载/`queueRejects`，也未测声学端到端延迟
  P50/P95；本轮仅用内核单测 + 回环集成验证结构与 10 ms 链路。
- **250 ms 下的主观听感/延迟未验**：稳定优先放宽缓冲会显著增加最坏延迟，未在真实房间/
  蓝牙/扬声器条件下试听，未知用户是否接受；默认仍为延迟优先 120 ms。
- **Android 播放线程 / JNA 调度长尾未验**：`docs/89` 记录的 `scheduleSlips`、`pcmFeed`
  最大 84.8 ms 属 Android 线程调度/JNA 尾部延迟，本改动只调整内核接收抖动上限与开关，
  不改变这部分；需真机复采确认稳定优先是否缓解/掩盖了相应听感问题。
- **旧 SharedPreferences 存在但引擎未在真机启动**：已用 JVM 单测证明旧布尔值被忽略、旧键
  从不读取，但未在真机实跑引擎后再核对 `dumpsys`（原因见 §8）。
- **Host 协议 v1 字段/命令就地替换**：未保留 `lowLatencyEnabled` / `settings.setLowLatency`
  兼容层；两端同版本发布。若未来要恢复双向兼容需按 `docs/81` 升 `API_VERSION=2`。
- `queue_reject_burst`、`tone_to_silence`、`multi_session` 八路测试的负载敏感 flake 仍在，
  本轮未通过改阈值掩盖。

## 10. 后续变更（2026-12-18，按设备/通道双向同步）

> 本文记录的是当时的「每端全局」抖动策略（`jitterPriority` / 全局上限 / 切换重启引擎）。
> Owner 随后指出该模型要求两端分别设置且不能按设备独立配置，已由
> [`docs/91-per-peer-jitter-policy.md`](91-per-peer-jitter-policy.md) 取代：策略改为按连接
> 通道/设备独立设置、经 `SET_JITTER_POLICY`（`0x23`）双向 LWW 同步并实时生效（不重启引擎），
> 全局设置页区块/命令与 `jitterPriority` 持久化字段已移除。本文保留为历史记录。
