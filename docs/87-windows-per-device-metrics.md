# Windows NSH 已连接设备按设备显示遥测（2026-12-17）

## 背景

Owner 看 Windows NSH 广播页截图后反馈：「延迟 丢包 缓冲帧 设备信息 应该按照设备单独显示」。

此前主屏顶部只有一组 4 格全屏指标（网络往返 / 丢包 / 缓冲水位 / 欠载），数据来自 `CoreSnapshot.metrics`（`MetricsSnapshot`，只代表当前选中的一个 primary peer）；`已连接设备` 每行只显示名称、短指纹、地址、状态、码率和断开操作。多设备时所有数值看起来混在一起，无法判断哪台设备真正有丢包、缓冲不足或欠载。

本次改为：**每个已连接设备在自己行内显示属于自己的真实遥测与设备信息**，移除顶部单一「当前流」4 格指标带。仅 Windows NSH 外壳与桥接快照字段变化；不改 Android UI，不触碰 core 协议/wire schema。

## 做法

### 1. 桥接数据模型与数据来源

`PeerSnapshot`（`nsh/ext/audiolink-nsh-bridge/src/model.rs`）补齐 3 个字段，全部按 `status.id` 从该 peer 自己的数据计算：

| 字段 | 来源/语义 |
|---|---|
| `frame_ms` | 该 peer 流的有效 Opus 帧长：流未激活（`streaming == false`）恒为 `0`；接收方向优先 `Engine::negotiated_frame_ms(peer)`（对端 `OPEN_STREAM` 协商帧长），否则用合并后 `StreamStats.codec.frame_ms`；发送方向 `negotiated_frame_ms` 为 0，用对端 `STREAM_STATS` 里回报的 `codec.frame_ms`（缺失时才回退本地 codec）。`0` 表示未知，不硬猜成 20 ms。 |
| `metrics_available` | `streaming && (!sending || 对端 STREAM_STATS 新鲜)`。接收方向本机 telemetry 就是播放反馈；发送方向的丢包/缓冲/欠载来自对端 1 Hz `STREAM_STATS`，5 秒内没收到（与 `fresh_peer_stats` 同一 TTL）视为无反馈，UI 显示 `—` 而不是把本地零值当真实读数。 |
| `buffer_frames` | 由该 peer 的 `buffer_level_us` 与该流 `frame_ms` 换算：`round(buffer_level_us / (frame_ms * 1000))`（整数实现 `(level_us + frame_us/2) / frame_us`）；`metrics_available == false` 或 `frame_ms == 0` 时为 `0` 且 UI 不读取。 |

每 peer 遥测合并重构成纯函数（`service.rs`，便于单测）：

- `effective_stats(local, remote: Option<StreamStats>, sending)`：
  - 发送方向有新鲜对端报告：以对端报告为底（播放缓冲、欠载、丢包、端到端等来自接收端真实播放视图），本机 telemetry 补 RTT（>0 时覆盖）、码率（对端为 0 时）、stream id、codec（对端 `frame_ms == 0` 时）。
  - 接收方向：以本机 telemetry 为底（本机播放视图），对端报告只在 RTT/码率/codec 缺失时补齐。
  - `remote == None`（过期/从未收到）：直接返回本机 telemetry；`metrics_available` 在发送方向为 false。
- 每个 peer 独立调用 `engine.telemetry(status.id)`、`engine.fresh_peer_stats(status.id, 5s)`、`engine.negotiated_frame_ms(status.id)`、`engine.underrun_breakdown(status.id)`，不共享可变中间状态，避免 A peer 的指标串到 B peer。
- `CoreSnapshot.metrics` / `MetricsSnapshot` 字段保留不删（NSH 内部 API 兼容/其它消费者），但 UI 不再渲染顶部 4 格。

### 2. UI（`nsh/App.tsx`、`nsh/src/peerMetrics.ts`、`nsh/src/ui/PeerMetrics.tsx`、`nsh/locales/app.yml`）

- 删除顶部 4 格指标带及 `metrics`/`metricDetail` 计算；主屏广播页布局恢复为：标题/Signal Ribbon/状态 -> 错误/notice ->（窄屏主按钮）-> 已连接设备 -> 本机回环验证卡 -> 发现的设备 -> 页脚。
- 每个已连接设备项（广播页含回环对端、接收页 incoming peers、回环验证卡内回环 peer）：
  - 主行：名称 + 状态圆点/文字 + 断开按钮（回环无断开）；次级设备信息行：`短指纹 · 地址 · 方向(发送/接收，仅流激活时) · 码率 · 帧长`，无流时码率/帧长显示 `—`。
  - 遥测区（直接置于设备项内，不再嵌套卡片/阴影）：4 格 `延迟` / `丢包` / `缓冲帧` / `欠载`，桌面 4 列、手机 2×2；缓冲帧值为 `9 帧 · 90.0 ms` 形式（0 帧时只显示 `0 帧`，无流/无反馈/帧长未知时 `—`）。下方一行紧凑补充 `抖动 P95 · 端到端 · 丢包隐藏 · 迟到丢弃`，同样缺失显示 `—`。数值使用 `tabular-nums`，占位 `—` 用次要文字色。
  - 无障碍：设备项 `role="group"` + `accessibilityLabel` 汇总该设备自己的名称/延迟/丢包/缓冲/欠载；设备列表容器 `role="list"`，分区标题 `role="header"`；可见文字保留，测试可按 `testID` 定位每个设备项与指标单元。
- 回环验证卡：原有说明/状态/按钮不变；当 `peers` 中存在 `isLoopback` 对端时，卡片内追加该回环 peer 的设备信息与遥测块（`loopback-metrics-*`），不替换「已连接设备」列表结构。
- 接收页：incoming peer 行改为同样的设备信息 + 遥测块（`receive-metrics-*`）；顶部重建为与广播页一致的设备归属结构。
- 中英文 locale 同步新增 `devices.metric_*`、`devices.meta_*`、`devices.direction_*`、`a11y.device_summary`；删除不再使用的旧 `metric.*` 单流指标键。
- 纯格式化模块 `src/peerMetrics.ts`：只读 peer 自身字段，`streaming == false` 或 `metricsAvailable == false` 时返回 `—`/`null`；RTT 在发送方向无对端反馈时仍可显示本机 QUIC RTT（本地真实读数），但丢包/缓冲/欠载不显示假零。

### 3. 取舍

- 发送方向的丢包/缓冲/欠载必须以对端新鲜 `STREAM_STATS` 为准：宁可显示 `—`，也不把本机 telemetry 里未填充的 0 当作真实 0.00%/0 帧/0 欠载。
- 缓冲帧数由桥接统一换算并暴露，避免 UI 与桥接各算一套；帧长未知（`frame_ms == 0`）时不给不出帧数，不默认套 20 ms。
- 保留 `MetricsSnapshot` 不做 breaking 删除；如后续确认无其它消费者可再另立任务清理。

## 验证（本机 2026-12-17）

命令与结果（原始日志在 `target/evidence/per-device-metrics/`，不入库）：

- `pwsh nsh/tools/nsh.ps1 check`：通过（bridge check/build + TS 类型；日志 `nsh-check.log`）。
- `pwsh nsh/tools/nsh.ps1 test`：**47 tests，46 passed，0 failed，1 skipped**（skipped 为需要真实 WASAPI 端点的 `loopback_real_wasapi`；日志 `nsh-test.log`）。
  - Rust 单测新增：`effective_stats_keeps_per_peer_sending_feedback_isolated`、`effective_stats_receiving_uses_local_playout_and_fills_missing_rtt`、`missing_sending_feedback_does_not_show_fake_playout_zeros`、`frame_length_and_buffer_frames_are_per_stream`。
  - `App.test.tsx` 新增/更新：
    - 纯格式函数：两个不同 peer 的 RTT/丢包/缓冲帧/欠载/码率/帧长互不相同；无流/缺失全部 `—`；发送无反馈时本地 RTT/码率保留、对端播放指标 `—`。
    - `connected devices show their own RTT, loss, buffer frames and underruns without mixing`：headless 打开真实 `App.tsx`，通过 `modules` 同步值替身注入 3 个 peer（两个流方向不同 + 一个 idle），断言：
      - 每个设备显示自己的 `延迟/丢包/缓冲帧/欠载`，无障碍汇总中 A 含 `延迟 12.0 ms / 丢包 1.50% / 缓冲 9 帧 · 90.0 ms / 欠载 3` 且不含 B 的 `45.0 ms / 0.00% / 4 帧`；B 反之；
      - idle peer 四项全部 `—`，不出现 `0.00%` 或 `0 帧`；
      - 顶部旧 `网络往返`/`缓冲水位` 不再出现，旧单流 `metrics` 里的 `9.99%`、`123 ms` 不显示；
      - 桌面 4 列布局同行、无裁切，`clipped == false`。
    - `compact receive view shows the incoming peer's own telemetry in a 2x2 grid`：390 宽手机接收页，incoming peer 显示自己的遥测与设备信息，2×2 布局且不超出 390pt、未裁切。
    - `loopback card shows the loopback peer's own telemetry`：回环 peer 同时在自己的回环验证卡与设备行显示指标。
    - `per-device metrics render in English with the same ownership`：英文文案与无障碍汇总一致。
  - 原有广播/接收/设置/低延迟热重启/窗口放置测试全部不回归。
- `pwsh nsh/tools/package-windows.ps1`：通过，耗时约 404 s（release runner 5m36s、打包 2.0s、安装器 29.9s）。产物（`nsh/.nsh/out/`，日志 `package-windows.log`、`artifacts.txt`）：

| 产物 | 大小（字节） | SHA-256 |
|---|---:|---|
| `nsh/.nsh/out/AudioLink/AudioLink.exe` | 37,126,144 | `867F06038765673045EB542589C91D13068522F9917864D3C1F6A8F94A740738` |
| `nsh/.nsh/out/AudioLink-setup.exe` | 19,116,791 | `469BDD08AF57F9A45F060404A3E4E4CBA037419D0990CA312722FC2C30607502` |
| `nsh/.nsh/out/AudioLink.zip` | 25,949,000 | `4DF3D24CE905386EDF89810715AB40DD0F66822F120160C69E5A173B7554F1FE` |

## 未验 / 注意点

- 未在真实局域网两台以上设备同时连接/推流的情况下截图验证逐设备数值（遵守禁用鼠标/键盘注入与抢焦点约束，也未启动真实对端/占用真实端口）；多 peer 互不串线由 Rust 纯函数单测 + headless UI 值替身测试证明，非真实网络端到端采集。
- 未对打包后的 `AudioLink.exe` 做 Win32 PrintWindow 截图或人工 GUI 走查；页面布局与无障碍树由 headless 测试的 `layout()`/`accessibility()` 检查覆盖，实际渲染观感（尤其窄屏长设备名换行、超大字号 `fontScale`）未人工确认。
- 发送方向「无反馈」以 5 秒新鲜度判断；若真实对端 `STREAM_STATS` 发送间隔异常拉长超过 5 秒，会短暂显示 `—` 而非旧缓存值（符合诚实缺失原则，但未在真机长稳测试中观察）。
- `buffer_frames` 换算依赖 `STREAM_STATS.codec.frame_ms` 与 `buffer_level_us` 口径一致；若旧对端不回报 codec 帧长会回退本机 codec，未在跨版本旧对端上实测。
- 本次未改 Android UI/APK，未重新构建 Android 产物。
