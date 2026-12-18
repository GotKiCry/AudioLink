# 抖动策略按设备/通道设置并双端双向同步

日期：2026-12-18。分支 `GotKiCry/audio-name`，基线提交 `b30ca07`。承接
[`docs/90-jitter-priority.md`](90-jitter-priority.md)（每端全局的延迟优先 / 稳定优先选项与
低延迟开关移除）；本文件记录 Owner 最新反馈后的按通道设计与实现。

## 1. Owner 反馈

> 我觉得当前模式有问题，Android 上设置了为什么 PC 还要设置延迟模式，这个设置应该是双向的，
> 并且应该按照通道设置。假设有多个设备，应该每个设备都可以单独设置。

`docs/90` 的全局模型有两个问题：

1. Windows 与 Android 各自需要设置一次；两端选择不一致时以哪端为准没有定义。
2. 切换全局设置需要重启整个引擎，导致其他已连接设备一并中断；多设备同时连接时无法给每台设备
   单独选择延迟优先 / 稳定优先。

本轮改为：**每个已连接对端（peer / 连接通道）各自一份抖动策略**，任一端修改后经控制面双向
同步，两端应用并显示同一状态；实时更新只影响目标通道，不重启引擎。

## 2. 语义与默认值

| 选项 | 新通道默认 | 接收端抖动上限 | 说明 |
|---|---|---:|---|
| 延迟优先 `latency` | 是 | 120 ms | 与 `docs/90` / 既有行为一致 |
| 稳定优先 `stability` | 否 | 250 ms | 覆盖实测 218 ms 到达停顿峰值并留余量 |

- 低延迟模式开关保持移除：发送始终为 10 ms Opus 帧（`CodecConfig::m1_low_delay_tight()`），
  各通道只调整接收端抖动上限。
- 合法上限范围仍为 `60..=500`（`MIN_JITTER_MAX_MS..=MAX_JITTER_MAX_MS`）；UI 只产生 120 / 250 两档。
- 新对端通道从 `EngineConfig.jitter_max_ms`（默认 120）起算，`rev = 0`、`origin = None`；
  离线/未连接时不显示设置入口，已保存设置在下一次连接时恢复并同步。

## 3. 协议：`SET_JITTER_POLICY`（`0x23`）

改动文件：`core/crates/audiolink-types/src/lib.rs`、`core/crates/audiolink-engine/src/{payload.rs,dispatch.rs}`、
`core/crates/audiolink-proto/tests/roundtrip.rs`、`core/crates/audiolink-net/tests/quic_pair.rs`、
`docs/03-protocol.md`。

- 新增 `OpCode::SetJitterPolicy = 0x23`（名称 `SET_JITTER_POLICY`），加入 `OpCode::ALL` /
  `from_u8` / `name`；既有 opcode 与 golden vectors / 既有消息 schema 不变。
- postcard 载荷 `SetJitterPolicyPayload { jitter_max_ms: u16, rev: u64 }`。
  - `jitter_max_ms` 必须在 `60..=500`；越界由 L2 分发层按 `IgnoredBadPayload` 忽略并计数
    （不把非法值传进引擎）。
  - origin 不放进载荷，由已认证连接的对端 `NodeId` 推断，避免伪造来源。
- 未知 opcode 在旧节点由 net 层返回 `op = None`、L2 按 §1.1 `IgnoredUnknownOp` 忽略且不断流；
  因此新旧版本互通不崩溃：旧对端忽略同步，新端本地设置与实时生效仍成立（对端重启后不会学到该设置）。
- `ControlRequest::SetJitterPolicy` 加入分发往返样本与覆盖测试、越界载荷测试。

## 4. 核心引擎：按通道策略记录与实时生效

改动文件：`core/crates/audiolink-engine/src/{runtime.rs,runtime/jitter.rs,lib.rs}`、
`tests/engine/{jitter_policy_sync.rs,jitter_priority.rs,main.rs}`。

### 4.1 记录与 LWW 规则

- 每个 `PeerSession` 持有：
  - `jitter_policy: Mutex<PeerJitterPolicy>`，记录 `(jitter_max_ms, rev, origin: Option<NodeId>)`；
  - `jitter_max_ms: Arc<AtomicU32>`：本通道运行的接收抖动上限，会话循环与播放线程每拍/每分支读取。
- 公开结构 `PeerJitterPolicy` 与 `Engine` API：
  - `peer_jitter_policy(peer) -> Option<PeerJitterPolicy>`（读取当前通道记录）；
  - `set_peer_jitter_max_ms(peer, ms) -> Result<PeerJitterPolicy, AudioLinkError>`：本地修改。
    校验范围；值未变幂等返回；变化时 `rev = 旧 rev + 1`、`origin = Some(本机 NodeId)`，
    立即更新共享原子量并发送 `SET_JITTER_POLICY`。peer 未连接返回 `NoPeer` 明确错误。
  - `apply_peer_jitter_policy(peer, saved) -> Result<PeerJitterPolicy, AudioLinkError>`：
    宿主在连接后恢复持久化记录。不改 `rev`；只有 `saved` 按 LWW 严格新于会话当前记录时才采纳、
    应用到通道并发送一次同步帧；相等不重发、更旧保持当前记录并返回当前记录供宿主覆盖旧盘，
    避免每次轮询形成消息风暴。
- 冲突规则（LWW）：比较 `(rev, origin)`：
  1. `rev` 高者胜；
  2. 相同 `rev` 时 `origin` 的 `NodeId` 大者胜（`Some` 大于 `None`）。
- 接收处理（`handle_control`）：
  - 远端记录严格新于本地 → 采纳、更新共享原子量、夹取目标深度、发送 `PeerUpdated` 快照事件；
    不回发（避免风暴）。
  - 本地记录严格新于远端 → 回发一次本地当前状态，帮助对端收敛。
  - 相等 → 忽略。
- 连接建立后若本通道记录 `rev > 0` 主动发送一次；新会话默认 `rev = 0` 不发送。
  宿主恢复持久化记录时由 `apply_peer_jitter_policy` 发送；重连会创建新会话，宿主再次 apply 后恢复。
- `PeerStatus` 快照新增 `jitter_max_ms`、`jitter_policy_rev`、`jitter_policy_origin`。

### 4.2 实时应用（不重启、不影响其他会话）

- `run_session` 与 `playout_main` 每拍读取本通道 `jitter_max_ms` 原子量：
  - `AdaptiveJitterDepth::set_max_target_ms`：下调时立即把控制器目标夹到新上限，上调保留目标；
  - `PlayoutDepthState::set_max_target_ms` + `action`：上限下调时把请求目标夹到新上限，按既有
    `DropOldest` 语义收缩积压；
  - `PacketReorderBuffer::set_max_target_ms`：同步夹取重排目标边界；
  - `publish_target` / `rise_target_for_measured_gap` / `conceal_ceiling_frames` / `retarget` /
    `rescale_depth_frames` 均使用本拍读取的当前上限。
- 队列与混音器容量在流开始时按允许的最大上限 `MAX_JITTER_MAX_MS = 500` 一次分配
  （`playback_queue_frames(frame_ms, 500)`；混音器 `mixer_slot_for_frame` 同样用 500），
  运行中 120 ↔ 250 调整不重建队列。
- 其他通道的 `PeerSession` / 原子量 / 播放线程完全独立；不触发引擎 restart、不重连、不断流。

## 5. FFI（Android）与 Kotlin 宿主

改动文件：`core/crates/audiolink-ffi/src/{engine_bridge.rs,lib.rs,kotlin_guard.rs}`、
`bindings/kotlin/com/gotkicry/audiolink/core/audiolink_ffi.kt`、
`android/app/src/main/kotlin/com/gotkicry/audiolink/service/{JitterPriority.kt,PeerJitterPolicyPreference.kt,PeerUiState.kt,AudioLinkService.kt}`、
`android/app/src/main/kotlin/com/gotkicry/audiolink/shell/{NshHostProtocol.kt,NshHostBridge.kt}`。

### 5.1 FFI 导出面

- `PeerView` 新增只读字段：
  - `jitter_max_ms: u32`（当前通道上限，120/250）；
  - `jitter_policy_rev: u64`；
  - `jitter_policy_origin: Option<String>`（完整 hex）。
- 新增导出函数（UniFFI Kotlin 绑定为 `setPeerJitterPolicy(peerId, jitterMaxMs)` /
  `applyPeerJitterPolicy(peerId, jitterMaxMs, rev, originHex)`）：
  - `set_peer_jitter_policy`：按设备标识（完整/短指纹）本地修改并同步，返回更新后的 `PeerView`；
  - `apply_peer_jitter_policy`：恢复宿主持久化记录，返回采纳后的 `PeerView`（LWW 相等/更旧返回当前）。
- 重新生成 Kotlin 绑定（`bindings/README.md` 流程）；`kotlin_guard.rs` 的导出面与 record 字段
  一致性护栏继续覆盖新字段与新函数。`EngineStartConfig.jitter_max_ms` 保留（默认 120）作为新对端默认值。
- `EngineStartConfig.low_latency` 仍不存在。

### 5.2 Android 持久化与恢复

- 删除 `JitterPriorityPreference.kt` / `JitterPriorityHotApply.kt` 与旧全局热重启路径。
- 新增 `PeerJitterPolicyPreference.kt`：SharedPreferences 文件仍为 `audiolink_power`，按对端分键
  `jitter_peer_policy.<完整指纹小写>`，值为 `"<maxMs>:<rev>:<originHex>"`；纯编解码校验范围
  60..=500、非负 rev、空或 hex origin。旧全局 `jitter_priority` / `low_latency` 键从不读取、直接忽略。
- `AudioLinkService`：
  - `engineStart` 恒传默认 120 ms（新对端默认；低延迟帧长配置恒为 10 ms）；全局设置/重启逻辑移除；
  - 新增 `ACTION_SET_PEER_JITTER_PRIORITY` / `setPeerJitterPriority(context, peerIdHex, priority)`：
    IO 线程调 FFI `setPeerJitterPolicy` → 用返回的 `jitterMaxMs / rev / origin` 落盘；失败写入
    `lastError`（例如对端刚断开）；
  - `refreshPeersAsync` 每拍在 IO 线程执行 `restoreAndPersistPeerPolicies`：盘上有记录 →
    调 `applyPeerJitterPolicy`（仅严格更新时采纳并同步）；内核当前记录 `rev > 0` 且与盘上不同 →
    落盘（覆盖收到远端同步后的值）；对端断开重连后自动重新 apply；
  - `dump` 去掉全局 `jitterPriority/jitterMaxMs` 行，在 `kernel.bc` 行追加当前 peer 的
    `jitterMaxMs` / `jitterRev` 便于取证；
  - `PeerUi` / `PeerSnapshot` 末尾追加 `jitterMaxMs: Int = 0`，由 `PeerView.jitterMaxMs` 映射。

### 5.3 Android host 协议（v1 就地替换）

- `NshHostProtocol`：
  - `peers[]` 新增 `jitterMaxMs` 与 `jitterPriority`（`latency` / `stability`，由 `jitterMaxMs` 推导）；
  - 移除全局 `settings` 对象与 `SettingsSnapshot`（`settings.jitterPriority` 不再存在）；
  - 命令 `settings.setJitterPriority` 替换为 `settings.setPeerJitterPriority { peerIdHex, priority }`；
    协议层校验 `peerIdHex` 非空与 `priority ∈ {latency, stability}`；
  - 旧全局命令 `settings.setJitterPriority` / `settings.setLowLatency` 均按 `E_UNKNOWN_CMD` 拒绝；
  - `API_VERSION = 1` 保持（两端口径同版本发布、就地替换旧字段/命令，同 `docs/86` 先例；
    只读 `host.shell: "nsh"` 与 `service.lowLatency` 保留）。
- `NshHostBridge` 删除全局偏好读取，改为命令转 `AudioLinkService.setPeerJitterPriority`。
- `nsh/src/host.ts` 同步 `PeerState` 字段、命令名与移除 `settings`。

## 6. Windows NSH bridge 与 UI

改动文件：`nsh/ext/audiolink-nsh-bridge/src/{settings.rs,model.rs,service.rs,lib.rs}`、
`nsh/App.tsx`、`nsh/src/ui/PeerMetrics.tsx`、`nsh/locales/app.yml`、`nsh/README.md`。

### 6.1 持久化与桥接

- `settings.json` 新表 `peerJitterPolicies: { "<peerIdHex>": { jitterMaxMs, rev, origin } }`：
  - 读取时逐个条目容错解析，损坏/越界/非法指纹条目单独忽略，不影响其他对端；
  - 旧全局 `jitterPriority` / `lowLatency` 字段被 serde 忽略且不迁移；写入保留其他未知键；
  - 键归一化为小写完整指纹。
- `Service`：
  - 删除全局 `jitter_priority`、`restarting` 状态与重启引擎路径；`start_engine` 恒用默认 120 ms；
    `phase` 不再返回 `restarting`；
  - `Service::new` 启动时加载 `peerJitterPolicies` 缓存；
  - `reconcile` 每个连接会话首次出现时（对端断开消失后重新计入）把缓存记录经
    `Engine::apply_peer_jitter_policy` 应用到引擎并同步对端；循环回环对端同样适用；
  - 新增 `Command::SetPeerJitterPriority { peer_id, priority }` 与 async `set_peer_jitter_priority`：
    在已连接 peer 列表按完整/短指纹查找（未找到写入明确错误）、调引擎 `set_peer_jitter_max_ms`、
    成功用返回的 `rev/origin` 写回 `settings.json` 并更新缓存；失败写入 `last_error`；
  - `refresh_snapshot` 观察到引擎记录 `rev > 0` 且与缓存不同（例如收到远端同步）时落盘；
    每个 `PeerSnapshot` 输出 `jitter_max_ms`、`jitter_priority`、`jitter_policy_rev`、
    `jitter_policy_origin`；移除 `CoreSnapshot.jitterMaxMs` 与 `SettingsSnapshot` 的全局抖动字段；
  - 回环任务不再接收全局 `jitter_max_ms` 参数，固定默认新通道值 120 ms。
- `Core.set_peer_jitter_priority(peer_id_hex, priority) -> SettingsSnapshot` 替代
  `Core.set_jitter_priority`；未知 priority / 空 peer id 写日志拒绝；不阻塞 UI 线程，错误经快照 `error` 展示。
- 桥接单测：per-peer 表往返、多 peer 独立、旧全局字段忽略、损坏条目容错、仅写 NSH 目录、
  优先级映射。

### 6.2 Windows UI

- 设置页删除全局「抖动缓冲策略」区块与相关 computed/文案 key（`settings.jitter_priority_*` 移除）；
  设置页副标题不再提抖动缓冲。
- `nsh/src/ui/PeerMetrics.tsx` 新增 `PeerJitterPolicyPicker`：`role="group"` + 内层
  `role="radiogroup"` + 两个 `role="radio"` 按钮，`selected` / `accessibilityState.checked` /
  `accessibilityLabel`，`testID="peer-jitter-policy-{idShort}-{latency|stability}"`（接收页前缀
  `receive-jitter-policy-`），只读取该 peer 自身快照的 `jitterPriority` 并显示双端同步提示。
- `nsh/App.tsx` 在已连接设备行（广播页设备列表、接收页设备卡片）各放独立选择器；点击调用
  `Core.setPeerJitterPriority(peer.idHex, priority)`，只更新目标 peer；循环回环卡片的设备行也
  带选择器（回环详情区不重复放控件，避免同一 peer 两组 testID）。
- 中英文文案同步：新增 `devices.jitter_policy_label` / `devices.jitter_policy_synced_hint` /
  `devices.jitter_priority_{latency,stability}`，提示只影响此设备并自动同步到对端。

## 7. Android NSH UI

改动文件：`nsh/AndroidApp.tsx`、`nsh/src/host.ts`、`nsh/locales/app.yml`。

- 设置页删除全局抖动缓冲策略区块与相关 computed；设置页只保留软件更新与关于；副标题改为与更新/关于一致。
- 接收页/发送页共用的 `DeviceList` 在每个已连接设备项内新增独立分段控件
  （`ToggleGroup` + `Toggle`，`pressed` / `disabled` / `accessibilityLabel` /
  `testID="peer-jitter-policy-{idShort}-{latency|stability}"`），显示该设备 `jitterPriority`；
  修改发送 `settings.setPeerJitterPriority { peerIdHex, priority }`，只针对目标指纹。
- 文案：`m.peer_jitter_policy_label` / `m.peer_jitter_policy_hint` 为中英文同步提示；
  移除旧 `m.jitter_priority_setting` / `m.jitter_priority_hint`。

## 8. 测试与本地构建结果

| 命令 | 结果 |
|---|---|
| `cargo fmt --all --check` | 通过 |
| `cargo clippy --workspace --exclude audiolink-desktop --all-targets --all-features -- -D warnings` | 通过（0 警告） |
| `cargo test -p audiolink-audio` | **69 passed** |
| `cargo test -p audiolink-engine --lib` | **236 passed**（含动态 `set_max_target_ms` 上下调/收缩单测） |
| `cargo test -p audiolink-proto` | **15 + 9 passed**（golden / roundtrip 无回归；opcode 表 21 项） |
| `cargo test -p audiolink-engine --test engine` | **73 passed / 0 failed**（新增 3 项 `jitter_policy_sync` + 1 项 `jitter_priority::per_peer_jitter_cap_hot_updates_without_restarting_engine`；本轮 `queue_reject_burst`、`tone_to_silence`、`multi_session` 均通过） |
| `cargo test -p audiolink-ffi` | **30 unit + 1 capability + 1 engine_restart + 1 frame_length_negotiation passed**（含新导出面 / record 字段护栏） |
| `pwsh core/crates/audiolink-ffi/bindings/check-so-symbols.ps1` | 绑定↔源码、双 ABI `jniLibs`、`target`、最新 debug APK 四环同源（22/22 checksum 符号） |
| `pwsh nsh/tools/nsh.ps1 check` | 通过 |
| `pwsh nsh/tools/nsh.ps1 test` | **49 tests：48 passed / 0 failed / 1 skipped**（`loopback_real_wasapi` 需要真实 WASAPI 端点）；含 Android host 多 peer 独立选择与命令、Windows 多 peer 不同策略显示与 loopback 实流热更新用例（无 WASAPI 端点时该用例按环境条件提前返回） |
| `pwsh nsh/tools/build-android-bundle.ps1` | 通过；`bundle.js` 92,253 B / `bundle.nshc` 126,316 B |
| `pwsh tools/gradlew.ps1 -JavaHome 'C:\Users\liuzh\scoop\apps\corretto17-jdk\current' testDebugUnitTest assembleDebug` | **BUILD SUCCESSFUL**；29 suites / **246 tests / 0 failures / 0 errors / 0 skipped**；`buildRustCore` 重建双 ABI release `.so` |
| `pwsh nsh/tools/package-windows.ps1` | 通过；重建 bridge、release runner、NSH bundle、zip 与安装器 |

新增/更新的关键测试覆盖：

- `tests/engine/jitter_policy_sync.rs`：
  - 三端（center 连 left/right）各自独立策略、修改只影响目标通道、双向同步（包括反向同步与
    `origin/rev` 快照）、越界拒绝、未知 peer `NoPeer`；
  - 同一对端两端并发修改（均 `rev=1`）按 `(rev, origin NodeId)` LWW 收敛，后续 `rev=2` 覆盖；
  - 断开重连后宿主 `apply_peer_jitter_policy` 恢复 250/rev1 并同步；旧盘记录（rev0）与重复 apply
    不会回退或造成重复同步。
- `jitter_priority::per_peer_jitter_cap_hot_updates_without_restarting_engine`：运行中 10 ms 流上先
  120 ms 收 5 拍，再热调 250 ms 收 10 拍并检查对端同步、会话世代不变、无 PLC、`codec.frame_ms=10`，
  再下调回 120 ms；证明不重启、不断流且对端收到同步。
- `jitter.rs::runtime_limit_updates_clamp_or_allow_without_rebuilding`：控制器/重排窗/播放深度状态
  在上下限更新时夹取与 `DropOldest` 收缩。
- Android：`JitterPriorityTest`（枚举/每 peer 编解码严格校验、旧全局值不解码）、
  `NshHostProtocolTest`（peers 字段、新命令校验、旧全局命令拒绝、state 无 `settings`）、
  `PeerStateMapperTest`（`jitterMaxMs` 透传）、`AndroidApp.test.tsx`（设置页无全局块；两个 peer
  各自不同 `jitterPriority`，点击只发目标 `peerIdHex + priority`，状态更新只改目标设备）。
- Windows：`App.test.tsx`（设置页无全局块与 `setJitterPriority`；多 peer 各自不同策略选中态；
  loopback peer 通过选择器热更新快照到 250/120 且引擎保持运行、10 ms 摘要不变）。
- nsh bridge：`settings.rs` 多 peer 往返/容错/目录隔离；service 既有单测更新。

本地构建产物（未提交、未上传）：

| 产物 | 大小（字节） | SHA-256 |
|---|---:|---|
| `android/app/build/outputs/apk/debug/app-arm64-v8a-debug.apk` | 68,444,859 | `B0D778BCB94F4E4877C7169ED04E41821E9894026BA44B1ED6FD6B65C168AA2C` |
| `android/app/build/outputs/apk/debug/app-armeabi-v7a-debug.apk` | 48,293,789 | `B76555179E125E8791B02A79E9C22BDA371B76E44C2B48C82190A81BC00D2FF8` |
| `nsh/.nsh/out/AudioLink/AudioLink.exe` | 37,228,032 | `3FB069C63D8A70235E0BABC8384DCA1C835FB8FAA08DB74FAA8D05767AC447B2` |
| `nsh/.nsh/out/AudioLink-setup.exe` | 19,151,636 | `BF6EAE4DAEC68073384A16B3C3BBF8ADEB4B418642A0C828D2511AE21CB402E8` |
| `nsh/.nsh/out/AudioLink.zip` | 25,982,392 | `9A2D6358F3F3ED5ACA69EF620694B02ED98B83E2B1D07BAC0A37BB1F67D11F43` |

## 9. 真机验证状态

- `adb devices` 本次未列出任何设备（PJZ110 `3B1F56E5MS136TVV` 不在线），因此**未安装、未做真机
  双端同步/UI 验证**；没有改动系统或手机设置，也没有使用宿主 GUI 自动化。

## 10. 未验 / 风险清单

- **真机多设备双端同步未验**：本次只有 Rust 引擎三端集成测试 + Android JVM/host mock + Windows
  headless/loopback 测试；Android↔Windows 真实双端同时连接多台设备、任一端切换后另一端 UI
  显示与听感、离线重连/重启后持久化恢复均需真机复验。
- **并发修改冲突真机未验**：LWW `(rev, origin NodeId)` 仅由 Rust 集成测试并发调用验证；真实弱网
  下 `SET_JITTER_POLICY` 与断连/重连竞态、宿主轮询 apply 与远端同步竞态未做长跑。
- **250 ms 稳定优先听感/端到端延迟未验**：本改动只调整上限并热更新；真实 Wi-Fi 停顿下的队列水位、
  欠载、声学延迟与主观听感未在设备上测量。
- **Android 播放线程/JNA 调度长尾未验**：`docs/89` 记录的播放线程调度/JNA 尾部延迟不由本改动改变；
  稳定优先是否改善真实听感需真机复采。
- **Windows UI loopback 测试的环境条件分支**：无真实 WASAPI 端点的 headless 环境会提前返回；
  本次运行环境是否真正启动 WASAPI 回环未单独取证；真机 Windows 仍应手动切换并核对两端状态。
- **Host 协议 v1 就地替换**：移除了全局 `settings` 对象/命令，未保留旧字段兼容层；两端需同版本
  配套发布（bundle 与 Kotlin 宿主已同步重建并入库）。若未来需要跨版本兼容，应按协议版本策略升
  `API_VERSION=2`。
- **旧对端只忽略不学习**：旧版本对端忽略 `0x23`，不会保存/应用新端下发的通道设置；其自身 UI
  也没有按通道入口，属于预期兼容降级。
- **`EngineConfig.jitter_max_ms` 作为新对端默认值保留**：FFI/旧测试仍可传不同默认值；正常应用
  （Windows bridge / Android）统一传 120。若未来彻底废弃需另行清理配置面。
- 既有负载敏感 flake（`queue_reject_burst`、`tone_to_silence`、`multi_session`）本轮全量通过，
  但历史记录仍在，未改阈值。

## 11. 追加需求（2026-12-18）：连接后默认自动广播，可手动暂停并记住

Owner 追加需求（item 35）：连接后应默认开始广播，不需要用户手动点开始；用户可以手动关闭暂停。

### 11.1 Windows NSH 服务（`nsh/ext/audiolink-nsh-bridge`）

- `settings.rs` 新增 `read_broadcast_paused(core_dir) -> bool` 与
  `set_broadcast_paused(core_dir, paused)`：持久化键为 `core/settings.json` 的
  `broadcastPaused`（JSON boolean），缺失/损坏/类型错误默认 `false`；写入保留文件里的其他键与
  `peerJitterPolicies`，只写 NSH 自己的 core 目录。
- `Service::new` 通过 `initial_wants_broadcast` 读取 `broadcastPaused`，
  `wants_broadcast = !broadcast_paused`：默认 `true`（已开启广播）。启动日志记录
  `broadcast_armed`。
- 既有 `reconcile`（200 ms 目标）在 `wants_broadcast && peer.state.is_streaming()` 时自动对
  streaming peer 发起 `start_send`，因此默认状态下对端一连上即自动推流，无需再点「开始广播」。
- `Command::SetBroadcast(on)`：
  - 更新 `wants_broadcast = on` 并持久化 `broadcastPaused = !on`（失败写 `last_error` 并记日志）；
  - 暂停（`on=false`）时 `reconcile` 对正在发送的对端调用 `stop_send`，之后新连接因
    `wants_broadcast=false` 不会自动恢复；恢复（`on=true`）后 streaming 对端重新自动 `start_send`；
  - 跨服务/应用重启保持：暂停后重启仍为暂停，恢复后重启仍为默认自动广播。
- `Core.setBroadcast` 桥接导出面不变，命令语义与快照 `broadcasting`（= `wants_broadcast`）不变。
- 新增 bridge 单测 `settings::tests::broadcast_paused_roundtrip_defaults_false_and_preserves_peer_policies`：
  默认 false、true/false 往返、损坏值回落 false、保留 per-peer 抖动策略表。

### 11.2 Windows NSH UI（`nsh/App.tsx` / `nsh/locales/app.yml`）

- 页面主按钮与托盘菜单：默认/已开启广播时显示 **暂停广播**（`Pause broadcast`）；用户暂停后显示
  **恢复广播**（`Resume broadcast`）。locale 键 `action.start` / `tray.start` 更名为
  `action.resume` / `tray.resume`，值为 `Resume broadcast` / `恢复广播`；`action.pause` /
  `tray.pause` 保持 `Pause broadcast` / `暂停广播`。
- `nsh/App.test.tsx` 更新真实 core 用例：默认/恢复到已开启状态显示「暂停广播」；点击后快照
  `broadcasting=false`、按钮/页面显示「恢复广播」与「未在广播」；再点「恢复广播」回到已开启状态，
  并在用例末尾恢复进入前的持久化暂停偏好（不污染本机设置）。

### 11.3 Android 侧确认

- Android 侧本次**未改代码**，保持既有 `SenderStateMapper.shouldAutoStartSend`（仅对
  `sessionInbound` 且连接+采集就绪时自动推流）与 `manualStopFor` / `autoStartedFor` 手动停止记忆；
  `SenderStateMapperTest` 继续覆盖「手动 stop 只阻止该设备」「同一设备只自动一次」等规则。
- 本轮重新执行 Android 全量单测（29 suites / 246 tests / 0 failures / 0 errors）并确认
  `SenderStateMapperTest` 通过；既有 `peerState == idle` 口径/注释中的历史限制未改动。

### 11.4 本轮验证与构建产物

| 命令 | 结果 |
|---|---|
| `pwsh nsh/tools/nsh.ps1 check` | 通过 |
| `pwsh nsh/tools/nsh.ps1 test` | **51 tests：50 passed / 0 failed / 1 skipped**（新增 bridge `broadcast_paused_roundtrip...` 与 service `broadcast_defaults_to_armed_and_honors_persisted_pause` 单测；Windows App 广播默认/暂停/恢复用例通过；`loopback_real_wasapi` 需真实 WASAPI 端点） |
| `pwsh nsh/tools/build-android-bundle.ps1` | 通过；`bundle.js` 92,259 B / `bundle.nshc` 126,328 B |
| `pwsh tools/gradlew.ps1 -JavaHome 'C:\Users\liuzh\scoop\apps\corretto17-jdk\current' testDebugUnitTest`（单独复跑 `SenderStateMapperTest`） | **BUILD SUCCESSFUL**；全量结果 29 suites / 246 tests / 0 failures / 0 errors / 0 skipped |
| `pwsh tools/gradlew.ps1 -JavaHome 'C:\Users\liuzh\scoop\apps\corretto17-jdk\current' testDebugUnitTest assembleDebug` | **BUILD SUCCESSFUL**（重新打入 Android NSH bundle） |
| `pwsh nsh/tools/package-windows.ps1` | 通过；重建 release runner、NSH bundle、zip 与安装器 |

本轮最终产物（取代 §8 的中间构建哈希，未提交、未上传）：

| 产物 | 大小（字节） | SHA-256 |
|---|---:|---|
| `android/app/build/outputs/apk/debug/app-arm64-v8a-debug.apk` | 68,444,859 | `18DE2F761997C9FD39DF573C21C1D5F0415747002CAC1534BE2BFABF9D33E3B4` |
| `android/app/build/outputs/apk/debug/app-armeabi-v7a-debug.apk` | 48,293,789 | `EF885E19F90679A5A3DF02EF68DB93BE96AF9103E6F7EB8515BE723A160C903E` |
| `nsh/.nsh/out/AudioLink/AudioLink.exe` | 37,231,616 | `2E595650AC2A6110585BE84D51155BCF6357AC4B516737D69CE9B952DBE704A3` |
| `nsh/.nsh/out/AudioLink-setup.exe` | 19,147,372 | `05CF8471328D395D52DD7D7ED5CBCD09D9B3803A718A8F0B52A3EFB0D0B06F0A` |
| `nsh/.nsh/out/AudioLink.zip` | 25,983,733 | `2396D09FF6CF131F4087B0F7B38FF1FD64AFEC65AB081E2816AB40E460E78332` |

### 11.5 未验 / 风险（本轮追加）

- **真实双机自动开始广播未验**：默认 `wants_broadcast=true` → `reconcile` 自动 `start_send` 的逻辑
  由代码路径、设置单测与 UI 状态切换测试验证；未在真实 Windows + Android 对端连接上抓取
  `start_send` 后实际音频帧/日志，也未验证暂停后新设备接入确实保持暂停。
- **重启后暂停状态 UI 复现未单独做端到端取证**：`broadcastPaused` 读写往返由 bridge 单测覆盖；
  App.test 在末尾恢复原偏好，未在测试中显式重启服务验证跨进程恢复（服务重启读取同一
  `core/settings.json` 的路径较短）。
- **Android 自动推流沿用既有实现**：`shouldAutoStartSend` 的 `peerState == idle` 门槛及其历史
  局限未在本轮修改，需真机验收时留意；本轮只确认未回归。
- 其余未验项同 §10（真机多设备抖动同步、250 ms 听感、Android 播放线程长尾等）。
