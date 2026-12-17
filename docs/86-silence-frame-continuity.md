# 静音期间保持音频帧节奏（连续无声 Opus 帧）

日期：2026-12-17。承接 owner 反馈的「断断续续没声音但无法知道是什么问题」：原提议是静音时插入 1 Hz 稀疏音频帧，经分析后改为**按正常 10/20 ms 帧节奏发送标准的无声 Opus 帧**，保持 `seq` / `sample_index` 连续，让接收端能区分「发送端静音」与「网络丢包/延迟」。

## 背景与根因

- `core/crates/audiolink-engine/src/runtime.rs` 的 `hub_main` 原来用 `capture.read(&mut samples, 200 ms)` 读采集源，只有 `Ok(Some(packet))` 才 `chunker.push(&samples)`；`Ok(None)` 只刷新 `CaptureMeter` 的 `read_timeouts` / `empty_wakeups`，不产帧。
- Windows WASAPI loopback（`audiolink-audio/src/wasapi/capture.rs`）在渲染端点没有活动音频时，`wait_for_event` 超时返回 `Ok(None)`；采集源持续无 PCM，`FrameChunker` 无帧可出，`HubClock::next` 不推进 —— 发送端完全静默，`seq` / `sample_index` 冻结。
- 接收端只能看到「一直没有新包」：无法判断是发送端没在产帧（真静音），还是网络丢包/延迟/中断；恢复播放时还可能出现播放队列被掏空后的重新对齐。
- `session_encoder_main` 在 `written == 0` 时 `continue`；默认档位关闭 DTX，但行为上静音输入本就没有帧可编码，同样导致序号停住。

## 方案与落点

在**引擎级采集枢纽**补静音判定的节拍与零 PCM（而不是只在 WASAPI 源里改），这样 Windows loopback、Android 采集源、合成源和测试源共用同一条共享时间轴，多会话共享的 `seq` / `sample_index` 仍由 `HubClock` 统一分配。

### 1. 帧节拍器（`SilencePacer`，`runtime.rs`）

`fill_due` 表示「下一帧必须由零 PCM 补齐的判定时刻」：

- 初始 / 采集源重建后：`now + frame_period + grace`，其中 `grace = frame_period`（一整帧宽限）。
- **真实 PCM 到达**：按 `FrameChunker::buffered_samples()` 计算当前未满帧还缺的样本数，把判定点设为 `now + 剩余样本按 48 kHz 实时补齐所需时间 + grace`。设备事件/调度迟到在宽限内到达就不算静音，不插入虚假零帧。
- **读取超时**：`capture.read` 的 timeout 跟 `fill_due` 走（最多一帧周期 + 一帧宽限），不再固定 200 ms；停止标志最迟在一个判定窗口内被看到（10 ms 档 ≤ 20 ms、20 ms 档 ≤ 40 ms 的等待上界，叠加线程调度）。
- **到点无数据**：向 `FrameChunker` 补入**恰好当前帧缺的零样本数** `frame_len - buffered_samples`，只补齐当前帧、不预填下一帧；随后 `fill_due` 沿原网格加一帧周期。真实→静音→真实切换不夹带多余样本。
- **长停顿防突发**：若线程被抢占到落后超过一帧，`fill_due` 重置为 `now + 一帧周期`，最多每个帧周期补一帧，不批量追赶（避免接收端成批到达）。
- **无订阅者**：`frames.receiver_count() == 0` 时（枢纽刚建、编码器尚未订阅或会话收尾瞬态）只按周期等待，不补静音帧、不推进编号；有订阅者后下一帧恢复节奏。
- 采集源返回 `Ok(None)` 但**不按 timeout 阻塞**（立即返回空/停止态）时，枢纽用小步（≤ 5 ms）睡到判定时刻，不忙等且能及时响应停止标志。
- 静音帧的 `sealed_at` 取 `fill_due - grace`，即该帧按帧网格应封口的时刻，不是补帧实际执行时刻。

### 2. 组帧器与编码路径

- `FrameChunker` 新增只读方法 `buffered_samples()`（当前未满帧的已写入交错样本数，`0..frame_len`），供枢纽计算缺失样本数；既有读写行为不变。
- 静音帧仍走正常路径：组帧 → `HubClock::next(frame_samples)` 推进 `seq` / `sample_index` → 各会话 `session_encoder_main` 用 `OpusEncoder::encode_into` 正常编码。
- **不启用 DTX**。实测全零 PCM（10 ms / 20 ms 档）经现有编码器产出 **3 B 的主载荷**（非空、可被对应帧长解码器正常解出整帧，解码峰值 < 0.02、`plc_count == 0`），因此静音帧不会被 `written == 0` 分支跳过。`session_encoder_main` 保留该分支并补充注释：未来若启用 DTX，不能静默跳过帧号，否则接收端会把静音期当成序号黑洞。
- 线协议零改动：ALP/2 版本、数据报头、golden vectors、`StreamStats` 冻结字段全部未动；旧客户端按普通音频包正常解码静音帧。
- 进程内诊断口径：`CaptureMeter` 新增 `real_frames` / `filled_frames`（真实采集完成帧数 / 补零完成帧数），随既有 `audiolink_supply` 日志输出；不进入冻结的 wire schema。
- Windows 采集枢纽线程与编码/播放线程一致，加 `TimerResolutionGuard`（1 ms 定时器粒度，`docs/70`），避免默认 15.6 ms 粒度把 10 ms 节拍拖歪。

## 取舍

- **一整帧宽限 vs 首帧静音延迟**：宽限只把「进入静音后的第一帧补帧与判定点」推后最多一个帧周期（稳态静音仍严格每 `frame_ms` 一帧），换取设备事件/调度晚到一帧时不误插零帧。首帧静音在源空闲后约 2 个帧周期（10 ms 档约 20 ms、20 ms 档约 40 ms）发出；稳态帧间隔保持 10/20 ms。
- **停止响应**：读取超时从固定 200 ms 缩到判定窗口（≤ 帧周期 + 宽限），停流不再卡 200 ms；`wait_until` 以小步睡眠检查停止标志。
- **CPU**：正常路径阻塞在 `capture.read` 的 timeout 上；不忙等；全零缓冲开局分配一次，稳态不新增分配（既有每帧广播 `Arc<Vec<f32>>` 形状不变）。
- **带宽（计算值，未做 on-wire 抓包实测）**：
  - 单份静音音频数据报 = 24 B `AudioDatagramHeader` + 3 B Opus 载荷 = **27 B**（与帧长无关）。
  - 现有协议每帧还会延迟一帧发一份 `FEC_REDUNDANT` 副本，故静音期每帧 2 份音频数据报 = **54 B** 应用层载荷：
    - 20 ms 档：50 帧/s → 2 700 B/s ≈ **21.6 kbps**（纯 Opus 载荷 1.2 kbps）；
    - 10 ms 档：100 帧/s → 5 400 B/s ≈ **43.2 kbps**（纯 Opus 载荷 2.4 kbps）。
  - 另加 QUIC 短包头 + AEAD 标签 + UDP/IP 头（典型合计约 50–60 B/包）估算：20 ms 档约 60–65 kbps、10 ms 档约 120–130 kbps 量级。实际值受 QUIC 合包/路径 MTU 等影响，未单独测量。
  - 静音期从此前「0 音频数据报」变为持续低码率正常帧；这是让序号连续性可观测的代价，且 10 ms 档包率翻倍故带宽更高。

## 真实数据切换语义

- 真实数据到达时立即按真实样本组装帧；只有当前未满帧缺的样本在超时后以零补齐，**不预填后续帧**。
- 中途半帧真实 + 超时零补齐得到一帧完整混合帧，随后真实恢复的数据紧接下一帧，`seq` 与 `sample_index` 每帧严格推进 `frame_samples`，无跳变/重复/丢失；编码器状态连续，不重建。
- 采集源报错重开时组帧器与节拍器一起重置，重开后从下一帧恢复正常节拍。

## 测试与实测

新增/补充：

- `audiolink-audio`：`chunker::tests::缓冲样本数随写入与出帧正确变化`、`codec::tests::全零_pcm_编码为非空有效静音包`（10/20 ms，全零编码非空且可解码为近零 PCM）。
- `audiolink-engine` 单元（`src/runtime/silence_tests.rs`，5 条）：
  - 10 ms / 20 ms 阻塞型空闲源按帧周期补零，`seq` 连续、`sample_index` 每帧 +`frame_samples`、负载全零、封口间隔在帧周期附近、`filled_frames` 计数一致、停止后 300 ms 内退出；
  - 立即返回 `Ok(None)` 的源在 10/20 ms 下同样按周期产帧不忙等；
  - `SilencePacer` 网格、整帧宽限、半帧真实数据重排、长停顿重置与防突发；
  - 真实↔静音↔真实 10/20 ms 交替：两段真实帧之间只出现补零帧，段内无零帧，总帧数恰为真实帧 + 零帧，`real_frames` / `filled_frames` 相符。
- `audiolink-engine` 集成（`tests/engine/silence_frame_continuity.rs`，3 条）：
  - 始终空闲采集源 → 双 Engine + 真实 QUIC/Opus，10/20 ms 档接收端各连续写入 30 帧，帧长正确、解码为静音、`plc_count == 0`、`underruns == 0`、`late_drops == 0`、`loss_pct_x100 == 0`；
  - 真实音调先到 12 帧再静音，10/20 ms 档接收端持续收到 ≥20 个静音帧、播放不中断、无 PLC/欠载/丢包；
  - 静音流经中继人为丢弃两个方向数据报（并暂挡 NACK 方向）后：接收端 `plc_count` 增加，1 Hz 遥测窗口出现 `loss_pct_x100 > 0`，证明静音期帧的序号缺口/丢包可被接收端观测。

本轮命令与结果：

| 命令 | 结果 |
|---|---|
| `cargo fmt --all --check` | 通过 |
| `cargo clippy --workspace --exclude audiolink-desktop --all-targets --all-features -- -D warnings` | 通过（0 告警） |
| `cargo test -p audiolink-audio` | **69 passed** |
| `cargo test -p audiolink-engine --lib` | **224 passed**（含新增 5 条） |
| `cargo test -p audiolink-engine --test engine silence_frame_continuity` | **3 passed** |
| `cargo test -p audiolink-engine --test engine` | 65 passed / 1 failed：`queue_reject_burst::queue_rejects_under_wifi_style_bursts`（见下） |

已知 flaky：`queue_reject_burst::queue_rejects_under_wifi_style_bursts` 在本机本轮多次失败（B 线满队列拒收 3 / 5 / 11 / 17 次），单独重跑也失败；`docs/76`、`docs/78`、`docs/84` 已记录该用例是负载敏感的既有 flaky，且 `docs/84` 记录了在同一环境的 main 上单独复跑仍失败。本次未修改该测试或阈值，也没有把它记为通过；新增静音路径在 `SyntheticCapture` 正常按周期供数时不会触发（等待时间 ≤ 宽限窗口，且 5 条 hub 单测验证真实数据段不插零）。是否叠加了本改动的微小调度影响，单凭这几次运行无法完全排除。

## 对「间歇无声」的定位意义与边界

**能回答的**：静音期间接收端若看到连续 `seq` / `sample_index` 且解码为静音帧，说明帧没有丢、链路没有把帧吃掉，是发送端确实没在产生非静音音频；若同期出现序号缺口、`plc_count` 增长或 `loss_pct_x100 > 0`，则应归因于网络/传输丢包或迟到，而不是「源没声音」。静音不再表现为发送端单方面停流。

**仍不能覆盖的**：

- 采集源本身持续输出零/静音 PCM（系统音量静音、应用播放静音内容、设备选择错误、麦克风/loopback 源故障但仍返回静音数据）—— 帧连续但无声，属于「源真的静音」而非丢包；
- 网络延迟/抖动在接收重排窗口内的变化，以及迟到但未丢的帧；
- 接收端播放设备/音量/混音器/系统策略导致的无声（帧按序到达并被解码，但听不到）；
- 发送端进程或采集枢纽线程完全卡死/被杀（此时再次没有帧产出，表现为接收端欠载/掩盖，而非正常静音帧节奏）；
- 未来启用 DTX 时的行为（当前默认关闭，仅以注释和单测钉住全零输入产出非空包；未实现 DTX 帧的序号占位方案）。

## 未验清单

- 未在真实 Windows WASAPI loopback（渲染端点无播放 / 播放器暂停 / 恢复）上验证静音补帧的节拍、切换与 CPU；本次仅用合成/模拟采集源。
- 未在 Android `AudioPlaybackCapture` / `AudioRecord` 真机上验证空闲源行为及本补偿的节拍/停止响应。
- 未做真机/弱网长跑下的静音期带宽、抖动、丢包与多会话并发静音测试（多会话共享枢纽由既有 `multi_session` 真实数据测试覆盖，未单列纯静音多会话场景）。
- 未对静音帧做声学/听感验证（单测验证全零编码可解码且峰值 < 0.02；真实设备重叠尾部等听感未验）。
- 未做 on-wire 抓包实测，带宽为按协议常量与实测载荷长度的估算；10 ms 档包率翻倍的具体网络开销未实测。
- `queue_reject_burst` 的既有负载敏感 flaky 未解决（不在本任务范围）。
