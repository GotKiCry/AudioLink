# 低延迟抖动修复：Hold 预算封顶 + 10 ms 单调映射 + 快升慢降

日期：2026-12-18。基线 `f23c7c0`，分支 `GotKiCry/audio-name`。

## 问题现象（Codex 只读评审，基于 `f23c7c0`）

Codex 对 Android 10 ms 低延迟接收流补采 104 s / 103 个秒窗，仍观察到两类故障：

1. **收包突发/停顿**：103 秒里 33 秒出现 >50 ms 到达停顿、4 秒 >100 ms，窗内峰值 117.5 ms，窗外峰值 121.2 ms；`rx_unique` 与 `rx_queued` 峰值同序号、峰差 ≤0.754 ms，说明队列水位被到达停顿同步击穿。
2. **播放线程调度长尾**：11 次欠载中 7 次伴随 `scheduleSlips`，`pcmFeed` 最大 84.8 ms，播放环补零 3840 采样帧 = 80 ms。窗口增量：`underruns` 203→214、`lateDrops` 167→178、`ringUnderruns` 48→56、`trackUnderruns=3`、PLC / 序号洞 0。

两类故障叠加下，10 ms 档暴露了三个内核侧缺陷：

- **重复 Hold 预算（核心）**：`DueFrame::Missing` 升档（`jitter_depth +1`、`refill_after_underrun=true`）后再回包，`PlayoutDepthState::refill_after_underrun()` 会重置 Hold 预算；同时 `requested_frames != planned_frames` 又会重算 `holds_remaining`。10 ms 档 6→7 帧、空队 80 ms 后回包时，可能出现 **1 次 Missing + 13 次 Hold ≈ 140 ms 掩盖**，一次欠载计数对应很长静音。
- **10 ms 映射倒挂**：`map_jitter` 在 10 ms 帧下 `10 ms → ceil(10/10)+1 = 4 帧 = 40 ms`，而 `11 ms → ceil(11/10)+1 = 3 帧 = 30 ms`，抖动更大目标反而更小。
- **快升慢降不足**：1 Hz P95/arrival peak 要等下一次 1 Hz 窗口；`DueFrame::Missing` 每次缺口只 `+1` 帧，回升靠稳定窗口逐档回落。

已排除项（owner 决定）：不改 5 ms（协议白名单 10/20/40/60、`FRAME_10MS` 语义、旧节点兼容、包率翻倍）；暂缓 150–200 ms 扩容与自动切 20 ms；不动 wire schema / ALP/2 / golden vectors / 冻结 `StreamStats`。

## 实现设计

改动集中在 `core/crates/audiolink-engine/src/runtime/jitter.rs` 与 `src/runtime.rs`：

### 1. Hold 预算合并并封顶 20 ms

- 新增 `HOLD_BUDGET_MS = 20`：单次缺口 / 补水恢复最多 Hold 的帧数为 `frames_for_ms(20, frame_ms)` —— 10 ms 档 2 帧、20/40/60 ms 档 1 帧。
- `PlayoutDepthState` 增加 `recovering: bool` 明确状态机：
  - **允许 Hold**：新恢复期开始（`requested > active` 升档，或 `refill_after_underrun` 发现可播放连续水位低于当前档位）时，按 `目标 − 可播放水位` 计算缺口，但取 `min(缺口, Hold 预算)`；每次 `Hold` 扣一帧预算并写一拍掩盖静音、不推进播放游标。
  - **只 Play / DropOldest**：预算耗尽后接受未达目标的事实恢复时钟推进；稳态水位达到目标只 Play；降档 `requested < active` 只允许按真实积压 `DropOldest` 或 Play。
  - **不重复累计**：同一恢复期内，`refill_after_underrun`、1 Hz 目标变化（`planned_frames` 变化）只保留剩余预算，不重新填满 `holds_remaining`；单个恢复（Ready）节拍也不会重置恢复期。
  - **何时重置**：可播放水位重新达到当前目标、降档 `DropOldest`、或稳态水位结算 `DropOldest` 才结束恢复期；下一次独立缺口才重新获得预算。
- 启动 priming 逻辑未动；scheduled 模式仍直接走 `PlayoutDepthAction::Play`、不 Hold；Hold 路径仍经 `apply_playout_gain` 应用增益/静音，不记欠载。
- `Hold` 与主动补水仍不触发 `underrun` / 升档反馈（`note_playout_beat(..., synthetic=true)` 只走静音账），不会把自己的掩盖静音算成真实网络欠载。

### 2. 10 ms / 20 ms 单调抖动映射

抽取纯函数 `map_jitter_frames(jitter_us, frame_us, frame_ms)`：

```text
jitter <= frame/4              → 20 ms 起步档（10 ms 档 2 帧 / 20 ms 档 1 帧）
frame/4 < jitter <= frame      → 40 ms 中等抖动档（4 帧 / 2 帧）
jitter > frame                 → max(40 ms 中档, ceil((jitter + frame) / frame))，上限 120 ms
```

- 对 20 ms 帧，`ceil((jitter + frame) / frame) = ceil(jitter / frame) + 1` 恒等，标准档既有映射完全不变。
- 对 10 ms 帧，`> frame` 分支不低于 40 ms 中档，消除 `10 ms → 4 帧 / 11 ms → 3 帧` 倒挂。
- `observe_with_peak`、到达侧即时快升均复用该映射。

映射表（帧数 / 毫秒）：

| 抖动 jitter | 10 ms 帧 | 20 ms 帧 |
|---|---|---|
| `0 ~ frame/4`（≤2.5 ms / ≤5 ms） | 2 / 20 ms | 1 / 20 ms |
| `frame/4 ~ frame`（≤10 ms / ≤20 ms） | 4 / 40 ms | 2 / 40 ms |
| `frame+1`（10.001 ms / 20.001 ms） | 4 / 40 ms（旧 3 / 30 ms） | 3 / 60 ms |
| `2×frame`（20 ms / 40 ms） | 4 / 40 ms | 3 / 60 ms |
| `3×frame`（30 ms / 60 ms） | 4 / 40 ms | 4 / 80 ms |
| `3×frame+1`（30.001 ms / 60.001 ms） | 5 / 50 ms | 5 / 100 ms |
| 100 ms | 11 / 110 ms | 6 / 120 ms |
| ≥110 ms 或 `u32::MAX` | 12 / 120 ms | 6 / 120 ms |

### 3. 快升慢降

- **到达侧相对迟到量即时快升**：`runtime.rs` 每个 `accepted_new_seq` 记录唯一到达间隔后，取其正向偏差 `late_us = interval - nominal`；>0 时立即调用 `AdaptiveJitterDepth::observe_relative_lateness(late_us, frame_us)`，按上述同一单调映射抬升并用 `publish_target` 合并到共享 `jitter_depth`（CAS 失败或播放线程已抬得更高时只同步控制器，不回写旧值）。不再只能等下一次 1 Hz tick。
- **播放侧实测缺口恢复快升**：`PlayoutGapState` 记录本次连续缺口的缺失拍数 `missing_beats`；进入缺口首拍仍保留原有 `+1` 即时升档与 `raise_depth` 语义；恢复 `DueFrame::Ready` 时按 `rise_target_for_measured_gap(base_target, missing_beats, frame_ms)` 立即把共享目标抬到 `base + 缺拍`（夹到 20–120 ms 上限，原子 `max` 不回压更高值）。`ReadyAfterRejectedGap` 属队列满拒收恢复，不参与抖动升档；scheduled 模式不参与。
- **慢降**：保留 `AdaptiveJitterDepth` 原有 5 个稳定 1 Hz 窗口才降 1 帧的滞回；期间任何一次到达迟到/播放侧抬升都会经 `raise_to` 重置稳定窗口。Hold/主动掩盖不参与 `underruns` 反馈，不会触发假升档。

## 测试与结果

新增/更新的自动化：

- `jitter.rs` 单测：
  - `jitter_mapping_is_monotonic_for_ten_and_twenty_ms_frames`：10/20 ms 边界值 `0 / frame/4 / frame / frame+1 / 2×frame / 30 ms+1 / 100 ms / 110 ms / u32::MAX` 单调不降且逐项校验；10 ms `10.001 ms → 4 帧`、`30.001 ms → 5 帧`。
  - `observe_with_peak_is_monotonic_across_jitter_range`：两档帧长从 0 到 120 ms 每 1 ms 采样单调性。
  - `relative_lateness_raises_immediately_and_recovers_slowly`、`measured_gap_rise_covers_deficit_and_caps_at_max`：快升、慢降、封顶。
  - `ten_ms_gap_raise_and_refill_never_exceeds_hold_budget`：直接复现 Codex 场景（10 ms 档 6→7 帧空队 → 80 ms 回包 refill），断言空队 + 回包后总 Hold ≤ 2 帧（20 ms）、回包后第二轮 Hold = 0（修复前为 7 + 6 = 13 帧）。
  - `refill_and_target_changes_cannot_refill_the_same_hold_budget`、`full_recovery_or_downshift_resets_the_hold_episode`、`playout_rebuffer_holds_only_the_bounded_depth_deficit`、`max_depth_underrun_can_refill_without_another_depth_raise`：同一恢复期 refill / 1 Hz 升档不补预算；水位恢复或降档后才重置；20 ms 档 1 帧 Hold；正常降档 `DropOldest` 不回归。
- `runtime/playout_tests.rs` 模拟测试 `ten_ms_periodic_stall_bursts_keep_underruns_and_hold_bounded`：直接驱动真实 `playout_main`（10 ms 帧、初始水位 6 帧、每 10 拍=100 ms 停顿后整批 10 帧到达，共 80 拍）。本轮实测（连续 3 次一致）：`underruns = 5`、`late_drops = 5`、`conceal_beats = 14 / 80`（其中真实帧 66 拍仍持续输出）；断言满足结构上界「真实 Missing + 每缺口 ≤2 帧 Hold」且掩盖 ≤ 1/3、真实帧 ≥ 1/2。修复前同场景首缺口即可出现 13 Hold 量级（见上单测复现）。
- 既有 `wifi_gap_and_refill_are_concealed_at_the_playback_deadline` 仍断言 `underruns == 1`（Hold/补水不计新欠载）、恢复交叉淡入与静音增益语义不变。

本轮命令与结果：

| 命令 | 结果 |
|---|---|
| `cargo fmt --all --check` | 通过 |
| `cargo clippy --workspace --exclude audiolink-desktop --all-targets --all-features -- -D warnings` | 通过（0 告警） |
| `cargo test -p audiolink-audio` | **69 passed** |
| `cargo test -p audiolink-engine --lib` | **232 passed**（含新增 8 条 jitter/playout 单测与模拟） |
| `cargo test -p audiolink-engine --test engine` | **64 passed / 2 failed**：`queue_reject_burst::queue_rejects_under_wifi_style_bursts`、`silence_frame_continuity::tone_to_silence_transition_stays_continuous_without_plc`（均见下） |

已知 flaky 如实记录：

- `queue_reject_burst::queue_rejects_under_wifi_style_bursts`（B 线硬零）在本机本轮全量并发时 B=15、单独重跑 B=35，水位 P50 120 ms / 峰值 300 ms。使用 `git worktree` 在基线 `HEAD=f23c7c0` 单独复跑同一用例仍失败（B=8、A=6、C=1、underruns 35、水位 P50 120 ms / 峰值 200 ms）；`docs/76/78/84/88` 已记录该用例是负载敏感的既有 flaky，且本轮任一单独 test 与 `cargo test --lib` 均绿。未修改其阈值。
- `silence_frame_continuity::tone_to_silence_transition_stays_continuous_without_plc` 在 20 ms 分支偶发 `underruns=1`：当前改动重复 10 次失败 2 次，基线 `f23c7c0` 同法重复 10 次失败 3 次（同一环境既有定时/调度 flake）；单次重跑可通过，非本改动引入的确定回归。未修改该测试。

## 本地构建产物（未提交、未上传）

- Android debug APK：`pwsh tools/gradlew.ps1 -JavaHome 'C:\Users\liuzh\scoop\apps\corretto17-jdk\current' assembleDebug` 成功，`buildRustCore` 生效（release 重编 `audiolink-engine` / `audiolink-ffi`，拷贝 arm64-v8a 与 armeabi-v7a `libaudiolink_ffi.so`）。

| 产物 | 大小（字节） | SHA-256 |
|---|---:|---|
| `android/app/build/outputs/apk/debug/app-arm64-v8a-debug.apk` | 68,421,427 | `B606150DEC6CF54FF01DFA826D439303B3EA436CDE025A264BBC505A54364CF7` |
| `android/app/build/outputs/apk/debug/app-armeabi-v7a-debug.apk` | 48,286,349 | `5ED318EB3B4406716A5521AB96557CD8AA8ED2AC0B4A410F240967FD02612D5D` |
| `nsh/.nsh/out/AudioLink/AudioLink.exe` | 37,134,336 | `90A463FF459C71841FEE57773FB74864F555F8F369187193E45CA13EB360FCB3` |
| `nsh/.nsh/out/AudioLink-setup.exe` | 19,127,455 | `09E486647FCE66680286CE8FD50BD5C9B514E57FEDFBB83491F145E745E4EA18` |
| `nsh/.nsh/out/AudioLink.zip` | 25,951,996 | `F9121521BBC33024F4E8D4F609084BAC123AF118BD57B6E8C2CB111D307D31D9` |

- Windows 包：`pwsh nsh/tools/package-windows.ps1` 成功（重建 `audiolink-nsh-bridge`、runner、NSH bundle、zip、安装器），未安装到系统路径。

## 真机验证状态

- 本轮 `adb devices -l` 只列出 `b82634a`（PHK110），**任务指定的 `3B1F56E5MS136TVV`（PJZ110）未连接**；未对非指定设备安装/改设置，也未使用宿主鼠标键盘自动化。
- 因此本轮**未做真机安装与 `dumpsys activity service` / `adb logcat -s AudioLink` 修复后数据采集**；保留本地 APK 供 owner 在目标设备上验证。

## 未验清单

- **Android 播放线程 / JNA 调度长尾未验**：Codex 指出 11 次欠载中 7 次为 `scheduleSlips`、`pcmFeed` 最大 84.8 ms、播放环补零 80 ms；本改动只解决内核 Hold 预算、映射与快升慢降，不改变 Android 线程调度优先级/JNA 尾部延迟，需目标真机复采确认 `scheduleSlips` 是否仍存在。
- **真实 Wi-Fi / PC 同窗抓包未验**：本轮无设备，未对 10 ms 流做真实 Wi-Fi 到达停顿/突发与 `rx_unique`/`rx_queued` 同窗峰值对比。
- **声学延迟与真实掩盖时长未验**：`docs/88` 所述声学测量边界仍成立；本轮只验证内核写出的掩盖拍数上界，未做听感/声学 P50/P95 及真实可听掩盖时长测量。
- **150–200 ms 扩容与自动切 20 ms 未做**（owner 暂缓）。
- `queue_reject_burst` 既有负载敏感 flaky 与 `tone_to_silence` 偶发 1 拍欠载未解决（基线对照见上）；未通过修改阈值掩盖。

> 后续（2026-12-18）：抖动上限改为可配置（延迟优先 120 ms / 稳定优先 250 ms），低延迟开关移除，见 [docs/90](90-jitter-priority.md)。
