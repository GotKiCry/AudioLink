# AudioLink 现状 UI 设计基线（Ardot）

> 第一轮为「现状基线复刻」，不是改版：按当前实现（`nsh/App.tsx`、`nsh/AndroidApp.tsx`）在 Ardot 中重建 PC（Windows）与 Android 的浅色/深色中文界面，作为后续优化设计的对照基线。
>
> 依据：仓库根 `DESIGN.md` 顶部「当前设计基线」、`docs/79-nsh-migration-m0.md` §6、`docs/86-android-ui-redesign.md`、`nsh/theme.json`、`nsh/src/design.ts`、`nsh/locales/app.yml`。实现与文档冲突处按实现绘制，并在「与文档/截图的偏差」一节记录。
>
> **第二轮设计优化稿**：见 [`optimized/README.md`](optimized/README.md)（同一 Ardot 文件内新增页面 `PC · 优化稿` 3:1 / `Android · 优化稿` 3:2，当前共 **26 张**画板：PC 9 + Android 17）；本页 13 张现状基线画板保持不变，供前后对照。2026-12-24 已完成优化稿全量文案精简（PC-O6 整页最初 1100×1040、A-O4 整页 412×1516）、Android 手动连接弹窗化 + 历史记录更新（新增 A-O10~A-O13，Android 画板 9→13）、刷新/连接图标化（刷新为 48×48 圆形图标、行尾为 chevron-right 48×48 命中区）、**Android 多路接收（多主机混音）**：A-O3 重画为深色 2 路、A-O4 重建为多路连接详情（音量步进/混合输出）、A-O8 改「正在接收 · 2 台主机 / 查看」，新增 A-O14（浅色 4 路混音）与 A-O15（深色部分失败），Android 画板 13→15、优化稿 21→23；同日另完成**术语统一（「发射端」→「主机」；PC-O8 同步「未连接主机 / 连接主机 / 选择主机」）**与**错误 UI 收紧**（A-O9 删除重复状态行与大错误卡，改「未连接主机」+ 单行紧凑错误条「无法连接到客厅 PC · 连接超时」+ 48dp 重试；A-O15 顶部合并单行黄点「正在接收 · 2 台主机 · 1 路失败」，失败行改「连接失败」+ 48dp 重试图标 + chevron，断开连接移入该路详情），以及**设备命名（PC + Android 设置页）**：Android A-O8 新增「设备」分区与「设备名称」行（客厅手机 + 48dp chevron），新增 A-O16/A-O17「设备名称」弹窗（372×192，浅/深；A-O16 浅色弹窗配同布局浅色设置页背景压暗 40%，A-O17 深色弹窗配深色 A-O8 背景压暗 55%）；PC-O6 通用卡顶部新增「设备名称」行（客厅台式机 + 32 高「编辑」按钮），整页高度 1040→**1100** 并更名 `PC-O6_settings-light_1100x1100.png`，新增 PC-O9「设备名称」弹窗（整页背景 + 居中 400×160，预填「客厅台式机」）；优化稿 23→**26 张**（PC 9 + Android 17），本轮重导 5 张 PNG（A-O8/A-O16/A-O17/PC-O6/PC-O9）。逐项文案对照、画板清单与规则见优化稿 README §1.2 / §3.4 / §4.1 / §9 / §10 / §11 / §12 / §13。

## 1. Ardot 文件与画板

| 项 | 内容 |
|---|---|
| Ardot 文件名称 | `AudioLink 界面设计基线` |
| 文件 ID | `761414541465148` |
| 文件链接 | `cocraft://localhost/file/761414541465148?node_id=0%3A1` |
| 文件位置 | Ardot 当前账号的个人草稿箱（`is_draft = true`，`team_id = 0`）；MCP 无移动到团队项目的能力，如需归档到团队项目请在 Ardot 客户端手动移动 |
| 页面 | `PC · Windows（nsh/App.tsx）`（页面 id `2:1`）；`Android（nsh/AndroidApp.tsx）`（页面 id `2:2`） |
| 画板总数 | 13（PC 6 + Android 7），全部为可编辑 Ardot 图层（Frame/Text/Shape/SVG 矢量） |
| 导出规格 | 每张画板经 Ardot MCP `export_nodes` 以 2x 导出 PNG，落地到本目录 `pc/`、`android/`；下表中的尺寸为 1x 逻辑尺寸 |

### 1.1 PC 画板（页面 `2:1`，`PC · Windows（nsh/App.tsx）`）

| 编号 | 画板名称（Ardot 图层名） | 尺寸 | 主题 | 节点 id | 坐标 (x, y) | PNG |
|---|---|---|---|---|---|---|
| PC-01 | PC-01 广播 · 浅色 · 空闲 | 1100×720 | 浅色 | `2:53` | (0, 0) | [`pc/PC-01_broadcast-light-idle_1100x720.png`](pc/PC-01_broadcast-light-idle_1100x720.png) |
| PC-02 | PC-02 广播 · 深色 · 广播中 | 1100×900 | 深色 | `2:376` | (1180, 0) | [`pc/PC-02_broadcast-dark-active_1100x900.png`](pc/PC-02_broadcast-dark-active_1100x900.png) |
| PC-03 | PC-03 接收 · 浅色 · 接收中 | 1100×720 | 浅色 | `2:567` | (0, 800) | [`pc/PC-03_receive-light-receiving_1100x720.png`](pc/PC-03_receive-light-receiving_1100x720.png) |
| PC-04 | PC-04 设置 · 深色 · 设置整页 | 1100×1080 | 深色 | `2:859` | (1180, 980) | [`pc/PC-04_settings-dark_1100x1080.png`](pc/PC-04_settings-dark_1100x1080.png) |
| PC-05 | PC-05 广播 · 窄窗 `<720` · 浅色 · 空闲 | 560×800 | 浅色 | `2:946` | (0, 1600) | [`pc/PC-05_broadcast-compact-light-idle_560x800.png`](pc/PC-05_broadcast-compact-light-idle_560x800.png) |
| PC-06 | PC-06 接收 · 深色 · 等待主机 | 1100×720 | 深色 | `2:727` | (1180, 2140) | [`pc/PC-06_receive-dark-waiting_1100x720.png`](pc/PC-06_receive-dark-waiting_1100x720.png) |

尺寸说明：PC-01/03/06 使用默认窗口 1100×720；PC-02 因广播中的设备指标 + 回环 + 发现设备整段内容超过 720，画板高度扩展到 900；PC-04 为设置页整页（实现中主区可滚动），扩展为 1080；PC-05 为宽度 <720 时的紧凑布局（顶部安全区 + 底部 3 个 tab），高度 800 以容纳全部内容。扩展高度只服务于完整展示，不改变窗口/滚动语义。

### 1.2 Android 画板（页面 `2:2`，`Android（nsh/AndroidApp.tsx）`）

| 编号 | 画板名称（Ardot 图层名） | 尺寸 | 主题 | 节点 id | 坐标 (x, y) | PNG |
|---|---|---|---|---|---|---|
| A-01 | A-01 接收 · 浅色 · 首屏连接优先 | 412×915 | 浅色 | `2:1051` | (0, 0) | [`android/A-01_receive-light-first-screen_412x915.png`](android/A-01_receive-light-first-screen_412x915.png) |
| A-02 | A-02 接收 · 深色 · 接收中（整页） | 412×1356 | 深色 | `2:1227` | (0, 1000) | [`android/A-02_receive-dark-receiving-full_412x1356.png`](android/A-02_receive-dark-receiving-full_412x1356.png) |
| A-03 | A-03 发送 · 浅色 · 首屏未连接 | 412×915 | 浅色 | `2:1516` | (1000, 1000) | [`android/A-03_send-light-first-screen_412x915.png`](android/A-03_send-light-first-screen_412x915.png) |
| A-04 | A-04 发送 · 深色 · 发送中（整页） | 412×1650 | 深色 | `2:1667` | (1500, 1000) | [`android/A-04_send-dark-sending-full_412x1650.png`](android/A-04_send-dark-sending-full_412x1650.png) |
| A-05 | A-05 设置 · 浅色 · 已是最新 | 412×915 | 浅色 | `2:1162` | (500, 0) | [`android/A-05_settings-light-uptodate_412x915.png`](android/A-05_settings-light-uptodate_412x915.png) |
| A-06 | A-06 设置 · 深色 · 发现新版本 | 412×915 | 深色 | `2:1194` | (1000, 0) | [`android/A-06_settings-dark-update-available_412x915.png`](android/A-06_settings-dark-update-available_412x915.png) |
| A-07 | A-07 接收 · 浅色 · 监听中（整页） | 412×1373 | 浅色 | `2:1371` | (500, 1000) | [`android/A-07_receive-light-listening-full_412x1373.png`](android/A-07_receive-light-listening-full_412x1373.png) |

尺寸说明：A-01/A-03 为 412×915 视口画板（内嵌 846 高的滚动视口，超出部分按实现被裁切，底部固定 56pt tab + 12pt 安全区）；A-05/A-06 设置页内容较短，同样为 412×915 视口。A-02/A-04/A-07 为整页滚动内容 + 底部 TabBar 的长图（高度由内容撑开），不是单屏截图；实现中 TabBar 固定在视口底部，长图用于完整核对全部区块。

## 2. 画板到实现的映射

所有文案来自 `nsh/locales/app.yml` 的 zh-CN 条目（下表只列 key 主体）。**所有设备名、IP、指标读数、版本号、路径、更新说明均为设计示例数据，不是从真机采集**；真实实现中缺失读数显示 `—`，版本/路径/日志文件名来自运行时快照。

### 2.1 PC（`nsh/App.tsx`）

| 画板 | 实现入口 / 状态分支 | 文案与结构映射 |
|---|---|---|
| PC-01 | 宽屏布局（`wide()` 为真，`App.tsx` L1534–L1632）；`view() === "broadcast"`（L859–L917）；空闲态 `status.idle`；`peers.length === 0`、`discovered.length === 0`、loopback `off` | `nav.broadcast`、`source.system`、`action.resume`（未广播时按钮仍显示「恢复广播」，照代码复刻）、`status.idle`、`devices.title/count/none_*`、`loopback.*`、`discovered.*`、`footer.protocol/realtime`；TitleBar 右侧 `ID A1B2C3D4`；侧栏节点信息（L1607–L1626） |
| PC-02 | 广播中：`snapshot.broadcasting` 且 `broadcastTargets > 0`（`status.broadcasting`，L274–L279）；按钮切换为 `action.pause`；1 台已连接设备（L610–L683、`PeerMetrics.tsx`）；loopback `off`；发现的设备 2 条（含 1 条 `compatible=false`，L688–L745） | `status.broadcasting`、`devices.state_streaming`、`devices.direction_send`、`devices.meta_bitrate/frame`、`devices.metric_rtt/loss/buffer/underruns/detail`、`devices.jitter_policy_*`、`devices.jitter_priority_latency/stability`、`discovered.connect/incompatible`；深色 token 见 `nsh/theme.json` dark |
| PC-03 | `view() === "receive"`（L919–L1034）；`receiving` 为真、存在入站 `streaming && !sending && !isLoopback` 对端（L524–L527、L966–L1017）；`playoutDevice` 有值；`playout.frames > 0` | `nav.receive`、`receive.playing`、`devices.metric_*`、`devices.jitter_*`（选中「稳定优先」）、`receive.output`、`receive.frames`、`footer.*` |
| PC-04 | `view() === "settings"`（L1097–L1372）；`settingsSection`（L1036–L1054）；开机自启为 `on`（L1120–L1156）；语言选中 `zh-CN`（L1165–L1198）；日志有文件且有 `logAction`（L1217–L1256）；更新 `updatePhase === "available"`（L1258–L1370） | `settings.title/subtitle`、`settings.general_title`、`close_to_tray_*`、`autostart_*`、`language_*`、`data_*`、`logs_*`、`update_current/hint/feed/check/download/available/notes`；示例更新版本 0.3.0、更新源取 `DEFAULT_UPDATE_FEED_URL`（`nsh/ext/audiolink-nsh-bridge/src/settings.rs`） |
| PC-05 | 宽度 < 720 的紧凑分支（`!wide()`，L1536–L1584）；顶部标题 + 状态徽标（L1544–L1568）、底部 3 个 tab（L1573–L1582）；内部广播内容不含宽屏页头，主按钮变为全宽 48 高（L898–L910）；侧栏/TitleBar 不渲染 | `nav.broadcast/receive/settings`、`app.badge_ready`、`source.system`、`action.resume`、`status.idle`、`devices.*`、`loopback.*`、`discovered.*`、`footer.*` |
| PC-06 | 同 PC-03 的接收页，但 `receiving` 为假且无入站对端 → 空态（L965–L977）；输出说明为 `receive.auto_note`；无已播放帧行 | `nav.receive`、`status.waiting_host`、`receive.empty_title/body`、`receive.auto_note`、`footer.*` |

### 2.2 Android（`nsh/AndroidApp.tsx`）

| 画板 | 实现入口 / 状态分支 | 文案与结构映射 |
|---|---|---|
| A-01 | 默认 `tab() === "receive"`（L897–L959）；`snapshot` 已连接宿主，`service.running === false` → `receiveStatus = m.service_off`；`peers=[]`；`discovery.hosts=[]`；`sender` 无关 | 头部 `m.tab_receive` + 副标题 `engine.name · engine.idShort`；`ConnectCard`（L408–L522：`m.connect_title/address_label/addr_placeholder/connect_host/discovered_title/refresh/discovery_empty`）；状态行 `m.service_off`；主按钮 `m.start_receive`；次要区 `m.metrics_title`、`m.metric_sample_rate/buffer/underruns/frames`、`m.metric_low_latency/low_latency_off`、`m.metric_ring/queued`；`m.peers_title/count/none_*`；`EngineCard` off（`m.engine_title/engine_off`）；`TabBar`（L561–L596，选中「接收」） |
| A-02 | 接收中：`service.running && engine.running && streamingPeers.length > 0` → `receiveStatus = m.receiving_live`；`receiveLive` 为真；`peers` 1 条 streaming；`discovery.hosts` 已连接；`engine.running` | 头部副标题 `客厅手机 · 9F3A2C71`；连接卡 HostRow 为「已连接」；状态 `m.receiving_live`；主按钮 `m.stop_receive`；播放状态四格（`48000 Hz`、`480 帧`、`0`、`128.5k`）；`DeviceList`（L216–L364）：`peer.stateLabel=正在传输`、`m.metric_bitrate/rtt/loss`、`m.peer_jitter_policy_label/hint`、`m.jitter_priority_latency/stability`、`m.mute/disconnect`；`EngineCard` on（`m.engine_name/addr/fingerprint`）；TabBar 选中「接收」 |
| A-03 | 发送页首屏：`tab() === "send"`（L961–L1137）；`sender.hasSession === false` → `sendStatus = m.sender_not_connected`；`capture.selection="off"`、`state="Idle"`；`telemetry.available=false`；`peers=[]`；`discovery.hosts` 1 条可连接 | `m.tab_send`、`m.send_subtitle`、`ConnectCard`（同上，HostRow「连接」）；状态 `m.sender_not_connected`；主按钮 `m.sender_start`（禁用，受 `canStartSend` 约束）；`m.sender_gate_connect`；`m.capture_title/capture_off/capture_mic/capture_loopback/capture_state/capture_idle`；`m.telemetry_title`、`m.metric_rtt/loss/jitter/bitrate` 全为 `—`、`m.metric_no_stream`；`m.sender_title`、`m.sender_state`、`m.target`、`m.capture_ring/capture_available`；`EngineCard` on；TabBar 选中「发送」 |
| A-04 | 发送中：`sender.sending === true`、`capture.selection="microphone"`、`capture.state="Running"` → `sendLive` 为真、`sendStatus = m.sender_sending`；`telemetry.available=true`；`sender.hasSession=true`；`discovery` 主机已连接 | 状态 `m.sender_sending`；主按钮 `m.sender_stop`；发送源选中「麦克风」，`m.capture_state` 显示「麦克风 · 采集中」；遥测四格 `7.00 ms / 0.00% / 2.00 ms / 128 kbps`；`m.metric_e2e/plc/late` 明细；`m.sender_title` 卡（发送状态/目标/采集环）；`DeviceList` 对端卡（`m.mute`、`m.disconnect`、抖动策略选中「延迟优先」）；`EngineCard` on；TabBar 选中「发送」 |
| A-05 | `tab() === "settings"`（L1253–L1293）；`snapshot.update.state === "upToDate"`；`debug=false`；`api=1` | `m.settings_title/subtitle`、`m.update_title/hint`、`m.update_up_to_date`、`m.update_check`、`m.settings_about`、`m.version`、`m.bridge_protocol`、`m.bridge_protocol_value`（`v1`）；TabBar 选中「设置」 |
| A-06 | 同 A-05，但 `update.state === "available"`，`version=0.3.0`、`currentVersion=0.2.0`、`notes` 非空（L1160–L1183） | `m.update_available`、`m.update_notes`、`m.update_download`；关于卡同上；TabBar 选中「设置」 |
| A-07 | 接收页监听态：`service.running && engine.running`，无 streaming 对端 → `receiveStatus = m.listening`；`discovery.hosts` 3 条（前 2 条进 `ConnectCard`，第 3 条进 `MoreDiscoveredList`，含 1 条 `compatible=false`）；`peers=[]` | 状态 `m.listening`；主按钮 `m.stop_receive`；播放四格 `48000 Hz / 480 帧 / 0 / 0`；`DeviceList` 空态；`EngineCard` on；`MoreDiscoveredList`（L524–L559）：`m.discovered_more_title`、`m.connect`；`HostRow`（L366–L406）：`m.incompatible`；TabBar 选中「接收」 |

## 3. 复刻规格（设计与实现对照）

### 3.1 颜色（严格取 `nsh/theme.json`，未新增颜色）

| 语义 | 浅色 | 深色 | 画板落点 |
|---|---|---|---|
| `background` | `#F2F2F7` | `#000000` | 页面底、侧栏、TabBar |
| `card` / `popover` | `#FFFFFF` | `#1C1C1E` | 卡片、分组列表、指标格 |
| `foreground` | `#000000` | `#FFFFFF` | 主文字、主要标签 |
| `muted-foreground` | `#636366` | `#AEAEB2` | 次要文字、说明、空态 |
| `primary` | `#0071EC` | `#0974DF` | 唯一实心主按钮、选中边框 |
| `primary-foreground` | `#FFFFFF` | `#FFFFFF` | 主按钮文字 |
| `secondary` | `#E5E5EA` | `#2C2C2E` | 次级按钮、未选中分段底 |
| `accent` | `#E9E9EE` | `#2C2C2E` | 选中导航底、选中分段底（Android 另加 `border-primary`） |
| `accentink` | `#0062CE` | `#3F9EFF` | 选中 Tab 文字 |
| `signal` | `#1B7F37` | `#4CD964` | 音频流动状态点/文字、声纹带 |
| `warn` | `#9A5B00` | `#FFD60A` | 降级/重连、可用更新状态点 |
| `danger` / `destructive` | `#C62F2A` | `#FF6961` | 错误、失败、断开 |
| `border` / `input` | `#D1D1D6` | `#38383A` / `#48484A` | 发丝分隔线、输入框描边 |
| `muted` | `#EDEDF2` | `#242426` | 紧凑页头徽标底、设置状态胶囊底 |
| `ring` | `#0071EC` | `#3F9EFF` | 焦点环（静态画板未画焦点态） |

### 3.2 字体与字号

- 实现：`nsh/src/design.ts` 语义字号；`system-ui` + `ui-monospace`。
- 画板：Ardot 可用字体中选用 `Noto Sans SC`（中文 + 拉丁，接近系统 UI 观感）与 `JetBrains Mono`（数值/协议标识符）。**Ardot 中 `Noto Sans SC / SemiBold` 不可用**（字体列表列出但加载失败），因此 600 与 700 统一用 `Bold` 近似，400 用 `Regular`；后续设计稿如需严格 600 字重，需换用可加载的 SemiBold 字体或改用 `Medium`（500）折中。
- 桌面语义字号（pt/行高/字重）：`largeTitle` 26/32/700、`title2` 17/22/700、`title3` 15/20/600、`headline` 13/16/700、`body` 13/16/400、`callout` 12/15/400、`footnote` 10/13/400、`caption` 11/13/400。
- 移动语义字号：`largeTitle` 34/41/700、`title2` 22/28/700、`title3` 20/25/600、`headline` 17/22/600、`body` 17/22/400、`callout` 16/21/400、`footnote` 13/18/400、`caption` 12/16/400。

### 3.3 布局与控件常量（取自代码）

| 项 | PC（`nsh/App.tsx`） | Android（`nsh/AndroidApp.tsx`） |
|---|---|---|
| 画布 | 默认窗口 1100×720；宽屏阈值 720（`isWideWidth`） | 基线 412×915；单列布局（无宽屏分支） |
| 外框 | `TitleBar` 40 高（内行 39 + 1px 下边线），隐藏系统标题栏样式；侧栏 236（内容 235 + 1px 右分隔线）；主区 `px-8 py-6`（左右 32 / 上下 24），内容块间距 20 | 顶部 `safe-area + 12`（画板模拟安全区 24 + 12 = 36），左右 20，底部 32；主内容块间距 16（设置页 20）；底部 TabBar 56 + 安全区 12 |
| 卡片 | 圆角 14，`px-4 py-3`（12/16），部分接收卡 `py-4`；无阴影/无玻璃 | 圆角 14，`px-4 py-3`（12/16）；无阴影/无玻璃 |
| 控件 | 圆角 10；主按钮/次按钮高 32；行内按钮高 28；紧凑主按钮高 48；底部 Tab 高 48 | 圆角 10；主/次按钮、输入框、HostRow 连接按钮高 48；Tab 项高 56；对端抖动策略分段高 44（见偏差） |
| 图标 | 当前界面无图标（全部文字标签），画板未自造图标 | 同左；Android 系统状态栏/返回手势与权限弹窗不在 NSH UI 内，未绘制 |
| 声纹带 | 宽屏广播 128 高、接收 112 高、紧凑 104 高；Canvas 声纹带 + 中心发丝线 | 接收/发送 72 高；live 时 `signal` 绿且 0.92 透明度，静态时 `muted-foreground`、0.55 透明度 |
| 状态点 | 8px 圆点；live `signal`、error `danger`、其余 1px `muted-foreground` 描边空心圆 | 同左 |

### 3.4 Signal Ribbon（画板中的静态近似）

画板内按 `nsh/src/ui/SignalRibbon.tsx` 的绘制规则用 SVG 近似：条数 `max(28, floor(width/9))`、条宽 `clamp(step*0.42, 2, 4)`、中心 1px 发丝线、圆角条；静态时为 `muted-foreground`（0.55 alpha）的短条，live 时为 `signal`（0.92 alpha）的起伏条。波形相位为静态取样（代码中每 90ms 更新一次，并在 `reduceMotion()` 时静止），画板不复现动画。

## 4. 覆盖矩阵与尚未覆盖

### 4.1 已覆盖

| 维度 | 覆盖情况 |
|---|---|
| 平台 | PC 6 张（含宽屏 5 + 窄窗 1）；Android 7 张 |
| 页面 | PC：广播（空闲/广播中/窄窗）、接收（接收中/等待主机）、设置（整页）；Android：接收（默认首屏、接收中、监听中）、发送（未连接首屏、发送中）、设置（已是最新、发现新版本） |
| 主题 | 浅色 7 张、深色 6 张；PC 与 Android 均同时包含浅色与深色画板，主页面均有对应主题样例 |
| 语言 | 全部简体中文（`zh-CN`） |
| 关键分支 | 空闲/广播中/接收中/等待主机/监听中/发送中/未连接/已是最新/发现新版本；设备空态与有设备、发现设备（含协议不兼容）、已连接/可连接、错误禁用按钮、主按钮禁用态、抖动策略两种选中态、Engine 开/关、日志导出结果、更新可用（含说明） |
| 结构 | PC 宽屏（TitleBar + 侧栏 + 主区）、PC 紧凑（顶部标题 + 徽标 + 底部 3 tab）；Android（顶部大标题 + 首屏连接优先 + 次要滚动区 + 底部 3 tab） |

### 4.2 尚未覆盖 / 推断项

**未覆盖的真实状态分支（代码存在但本轮未画，后续可补画板）：**

- PC：错误块（`snapshot.error`，`errors.title`）、提示条 `notice`、对端状态 `handshaking / degraded / reconnecting / failed`、多对端、本机回环 `starting / running / stopping / error`（含回环对端指标）、更新 `checking / uptodate / downloading / ready / installing / error`、开机自启读取中/错误/关闭态、日志导出失败、语言 `en` / `跟随系统` 分支、紧凑布局下的接收/设置页、最小窗口 860×600、3 个以上发现设备、托盘菜单（原生托盘，非页面内）、hover/active/focus-visible/disabled 焦点环、`reduceMotion` 静止态。
- Android：快照为空（`m.bridge_connecting`）与宿主错误块（`ErrorBlock`）、`NoticeBlock`、服务已启动但引擎未就绪（`m.service_starting`）、引擎错误（`m.engine_error` / `EngineCard` 错误信息）、发送 `connecting` 与 `sendHint` 的其余门禁（`m.sender_gate_capture/stopping/engine`）、采集源 `systemLoopback` 及授权提示（`m.capture_loopback_hint`）、采集 `AwaitingPermission/Starting/Stopping/Failed`、更新 `idle/checking/downloading/ready/needsPermission/failed`、发现设备 `scanning/failed` 空态、多对端与 `取消静音` 文案、日志/调试版本（`· debug`）、语言英文、系统权限弹窗与 MediaProjection 授权页、真实系统 inset（画板模拟安全区 24/12）、横屏/平板（代码仍为单列）、系统字体缩放（Dynamic Type/fontScale）。

**推断/假设项：**

- 所有设备名、IP、指标数值、版本号、更新说明、日志文件大小、文件路径、`NSH 身份` 为**设计示例数据**，非真机/真实运行采集。
- PC 标题栏只画内容区（应用名、视图名、节点 ID），未画系统 caption 按钮（最小化/最大化/关闭）；`nsh/App.tsx` 使用 `titleBar={{ style: "hidden", height: 40 }}`，系统 caption 按钮由 NSH/Windows 处理，实际位置与右侧留白需真机截图核对。
- Android 顶部安全区按 24pt、底部安全区按 12pt 模拟；真实机型（如 docs/86 的真机 1240×2772 @560dpi）inset 不同，画板使用 412×915 作为设计基线而非特定机型截图。
- Android 底部 TabBar 沿用代码的 `paddingBottom: env(safe-area-inset-bottom)`，画板用 12pt 占位。
- 画板中「已连接」「正在传输」「发现新版本」等状态由配置的示例快照驱动，代码真实的 `snapshot` 字段形状见 `nsh/AndroidApp.tsx` / `nsh/src/host.ts`。

**未建画板的功能：**

- **同步组（sync group）**：当前 `nsh/App.tsx` 与 `nsh/AndroidApp.tsx` 没有任何同步组入口、列表、编辑或状态展示；同步组仅存在于引擎/协议层（`core/`）。本轮不臆造界面，待产品确认目标态后再补画板。

## 5. 与文档/截图的偏差（按实现绘制，待确认）

1. **DESIGN.md 与 docs/79 §6 的导航数量与实际实现不一致**：`DESIGN.md`「手机单列 + 底部 2 tab（接收/发送，48dp + safe-area）」、`docs/79` §6 线框为桌面侧栏「广播/接收」、手机 2 tab「接收/广播」；当前实现（且 `docs/86` 已改）为 PC 侧栏 3 项「广播/接收/设置」、Android 底部 3 tab「接收/发送/设置」，Android tab 高 56pt。画板按代码（3 项 / 56pt）。
2. **docs/86 设置页描述与当前代码不一致**：`docs/86` §1.4/§2.1 写设置页保留「低延迟热切换」卡；当前 `nsh/AndroidApp.tsx` 的 `settingsPage`（L1253–L1293）只有「软件更新 + 关于」，`m.low_latency_setting_hint` 等文案已不在 `locales/app.yml`（仅剩指标行的低延迟状态）。画板按代码，未画低延迟开关。
3. **DESIGN.md「Android 触控目标 ≥ 48dp」与实现有出入**：对端抖动缓冲策略分段（`nsh/AndroidApp.tsx` L293、L316）为 `h-11`（44dp），低于 48dp；其他主操作/输入/连接/静音/断开按钮为 48dp、Tab 为 56dp。画板按实现画 44dp，并在建议中列为触控优化项。
4. **DESIGN.md / docs/79 §6 的布局细节为 M0 原型口径**：如「手机主操作放在拇指易达区域/底部不放关键操作」与 Android 当前「连接优先、主操作在首屏中部」（`docs/86` 明确取舍）不同；画板按当前实现（主操作紧跟连接卡与状态行）。
5. **docs/design 下没有当前 NSH 界面截图**：`docs/design/` 目前只有历史归档的 Fluent 2 / macOS HIG 调研稿、HTML 样张与 `.raw/` 色板 PNG；`docs/79` 引用的 `target/evidence/` 截图在 gitignored 证据目录中，仓库内无可引用的现状截图。本轮以代码为唯一视觉依据。
6. **PC 广播按钮文案**：未广播时按钮按 `action.resume` 显示「恢复广播」（PC-01/05），而不是「开始广播」；这是当前实现的真实文案，画板照实复刻，是否改为「开始广播」需产品确认。
7. **深色下 PC 抖动策略选中态区分弱**：PC `PeerJitterPolicyPicker` 选中态只有 `bg-accent` + 文字加粗/高亮；`theme.json` 深色 `accent` 与 `secondary` 均为 `#2C2C2E`，因此深色 PC-02 中两个选项底色相同；Android 同类控件已加 `border-primary`（`docs/86` 记录）。画板分别照两端代码复刻，差异见建议。
8. **Ardot 字体限制**：Ardot 可用字体中 `Noto Sans SC / SemiBold` 加载失败，600 字重统一以 Bold 近似；不是实现的字重差异，属于设计工具近似。

## 6. 后续优化建议（【方案建议·待确认】，本轮未改任何代码）

1. **统一导航与文档口径**：把 `DESIGN.md`、`docs/79` §6 的 2 tab/侧栏 2 项更新为当前的 3 项导航（PC 侧栏 3 项、Android 3 tab 56pt），或反向收敛实现；当前以代码为准，文档尚不一致。
2. **补全 Android 设置页低延迟项或更新 docs/86**：确认低延迟热切换是否已从设置页移除；若保留，应在 `settingsPage` 补回并设计 48dp 开关行（选中/未选中双通道）；若移除，更新 `docs/86` 与用户手册，避免文档/实现分裂。
3. **恢复/开始广播文案**：PC 未广播时按钮显示「恢复广播」语义不准确，建议按 `broadcasting` 状态改为「开始广播 / 暂停广播」，并同步 `locales/app.yml`（需确认 product copy）。
4. **深色选中态可辨识度**：PC 抖动策略与设置语言选项在深色下 `accent == secondary`，建议像 Android 一样补 `border-primary`（或 use 选中指示条/勾选），不只依赖文字加粗与颜色。
5. **触控目标**：Android 对端抖动策略分段高 44dp，建议提升到 48dp 或增加 hit slop，保证 ≥48dp；同时核对 PC 行内按钮（28pt）在触屏 Windows 设备上的可点击性。
6. **禁用主按钮对比度**：Android 主按钮禁用态为 `opacity 0.5` 的蓝底白字（如 A-03「开始推流」），建议使用独立的禁用填充/文字 token（或降低饱和 + 保留边框），避免看起来像可点击的主操作。
7. **长页面信息密度与渐进披露**：Android A-02/A-04 整页高 1356/1650，包含播放/遥测、设备、引擎等多块；建议把引擎、更多发现设备等低频诊断信息折叠为可展开行，或把「发送源」与「连接与推流」在发送页合并为更紧凑的信息组，缩短滚动路径。
8. **状态优先级与重复信息**：PC 侧栏当前节点信息 + 标题栏视图名 + 主区大标题存在轻微层级重复；Android 连接卡在接收/发送两页完全重复，可考虑抽取统一组件规范（视觉保持，工程复用）并确保两页空态/错误态文案完全一致。
9. **空态/错误态补齐**：本轮仅覆盖主流程与常用状态；建议补画错误块、重连/降级/握手对端、回环运行、更新下载/安装/权限、桥接连接中、采集授权中、发现扫描失败等状态，形成完整状态矩阵。
10. **同步组目标态**：当前两端无同步组 UI；若产品要暴露「组内同步 ±10 ms」，需先定义入口位置（侧栏/设置/设备行）、组创建/加入/离开流程、状态展示（组主、成员、同步偏差）与无权限/断连态，再出目标态设计稿。
11. **Signal Ribbon 的空闲占位**：PC 宽屏空闲时 128pt 高的画布只呈现一条近水平细线，占用首屏较大空白；建议评估空闲高度收敛（如 72pt）或把状态文字/主操作与声纹带组合更紧密，同时保持「音频流动才变绿」的语义。
12. **小字号元信息可读性**：PC 设置页数据目录、日志文件、更新源等为 10px footnote 灰字，夜间长挂场景下可读性弱；建议对路径/URL 使用等宽字体 + 更高对比度或提供一键复制行。
13. **标题栏与系统 caption 区域**：PC 自绘标题栏右侧 `ID` 与系统最小化/最大化/关闭按钮的间距在真机上需核对；建议出真机截图对照，必要时把节点 ID 左移或收进侧栏。
14. **图标与可访问性**：当前界面纯文字标签（除托盘图标）无图标；若后续引入图标，建议建立单一矢量图标族（Lucide 等）与 16/24/32/48 尺寸规范，并保留文字的可见标签/无障碍名称，不单独依赖图标表意。
15. **设计令牌化**：当前 Ardot 画板为静态颜色/字号，尚未把 `theme.json` 与 `design.ts` 做成 Ardot 变量/共享样式；后续可在 Ardot 中建立 Light/Dark 变量集与文字样式，减少后续优化的手工同步成本。

## 7. 核对记录

- 已用 Ardot MCP 对 13 个画板执行 `CaptureLayout({ problemsOnly: true })`：无重叠/缺字/越界阻塞问题；仅有预期的「侧栏大量留白」「按钮/卡片内空白」「滚动视口内容超出被裁剪」等警告（符合实现与长页/滚动视口预期）。
- 13 张画板均已导出 PNG 并用 `read_image` 逐张抽查：无空白、无错位、无缺字、未出现裁切/溢字；滚动视口画板底部裁剪为预期（对应实现中可滚动区域）。
- 修复记录：① 首轮 PC/Android 对端卡与发现列表卡因同时传 `fill` 与空 `fills: []` 导致背景被覆盖，已用 `fill: "#1C1C1E"` 修复并重新导出核对；② Android 发送源分段 3×108.67 + 间距 16 = 342.01 超出卡片内宽 340，已改为 108；③ PC 紧凑 3 tab 宽度合计 560.01 超出 0.01，已把最后一个 tab 调为 186.66。
- 导出命令：Ardot MCP `export_nodes`（PNG、2x）+ 重命名到上表文件名；原始导出时间 `2026-12-24`。

