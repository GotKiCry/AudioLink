package com.gotkicry.audiolink.ui.i18n

import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import java.util.Locale

/**
 * UI 文案（中 / 英）。**界面语言跟随系统** —— 中文系统说中文，其它一律英文。
 *
 * 分层立场：这一层只管**外壳自己写的字**。服务层（`service/SenderStateMapper`、
 * `service/PowerWhitelistMapper` 等）给出的提示与错误文案仍是中文常量，且被 JVM 单测逐字钉住 ——
 * 本次不动它们（改文案会动到测试，等于改口径）。所以英文界面下，那几行来自内核/服务的提示
 * 会保持中文：这是**已知的残留不一致**，不是漏写。
 *
 * 例外是**门禁原因**那一组（`gate*`）：[SenderStateMapper.gateNote] 的中文常量把主机默认成了
 * 「电脑」，与冻结术语冲突（主机也可能是另一部手机），所以由本层按语言重写一遍。
 *
 * 文案纪律（沿用 docs/08-ui-spec.md §4 的既定要求）：短句、动词开头、说人话；
 * 内核真值（水位、欠载、PLC）只出现在诊断区。
 */
@Immutable
data class UiStrings(

    val settingsTitle: String,
    val receiveTab: String,
    val sendTab: String,
    val discoveryTitle: String,
    val discoveryRefresh: String,
    val discoveryRefreshing: String,
    val discoverySearching: String,
    val discoveryEmpty: String,
    val discoveryHint: String,
    val discoveryError: String,
    val discoveryIncompatible: String,
    val receiveIntro: String,
    val sendIntro: String,
    val connectGuideTitle: String,
    val connectGuide: String,
    val addHost: String,
    val changeHost: String,
    val connectionDetails: String,
    val appearanceTitle: String,
    val appearanceHint: String,
    val nshShellTitle: String,
    val nshShellHint: String,
    val nshShellSwitchToNsh: String,
    val aboutTitle: String,
    val backgroundTitle: String,

    // ── 低延迟模式（音频链路档位）─────────────────────────────────
    /** 开关标题（短语，不带句号）。 */
    val lowLatencyTitle: String,
    /**
     * 开关说明。**三条信息缺一不可**：代价（帧更短 → 带宽/耗电上升）、
     * 方向（它只管**本端作为发送端**时的帧长；接收端自动跟随对端）、
     * 生效时机（切换后自动重启音频引擎立即生效，当前发送/接收短暂中断、重启后需重新连接）。
     * 少任何一条，用户都会在"我怎么听不清了"里找不到方向。
     *
     * ⚠️ 这里**刻意不再写"两端需同时开启"**：帧长联动已经落地，接收端跟随发送端，
     * 手动让两端同档不再是必要条件。留着那句话会让用户在只需要开一端时白折腾另一台设备。
     */
    val lowLatencyHint: String,

    val showDiagnostics: String,
    val stopAll: String,
    val guideHost: String,
    val guideReceiver: String,
    val guideHostRole: String,
    val guideReceiverRole: String,

    // ── 顶部应用栏 ──────────────────────────────────────────────────
    val themeAction: String,
    val themeSystem: String,
    val themeLight: String,
    val themeDark: String,
    val licensesAction: String,

    // ── 本机地址（主机出示的门牌号）───────────────────────────────
    /** 丝印分区标签（大写化后显示）：本机作为**主机**时的面板。 */
    val deckHost: String,
    val hostAddrLabel: String,
    val hostAddrHint: String,
    val hostAddrMultiHint: String,
    val hostAddrMissing: String,
    val hostAddrMissingHint: String,
    val hostAddrCopy: String,
    val hostAddrCopied: String,
    val hostAddrRefresh: String,

    // ── 接收端（收听声音、主动发起连接的一方）──────────────────────
    /** 接收端入口（本机切换成接收端，去听另一台主机）——下列三键只服务于这一张卡。 */
    val deckReceiverEntry: String,
    /** 角色标签（描边小胶囊）：说清这一格改的是**本机角色**，不是"往列表里加一台设备"。 */
    val receiverRoleTag: String,
    /** 代价说明：连上去之后本机是什么状态，以及想反过来推声该去哪张卡。 */
    val receiverEntryHint: String,

    /** 丝印分区标签（大写化后显示）。 */
    val deckReceiver: String,
    val stateReceiving: String,
    val stateNotReceiving: String,
    val stateServiceStopped: String,
    val stateDegraded: String,
    val stateFailed: String,
    val receiverSource: String,
    val receiverSourceNone: String,
    val receiverLatency: String,
    val receiverBitrate: String,
    val receiverLoss: String,
    val readoutUnknown: String,
    /** 接收端的唯一主按钮：断开。连接即接收，所以这里没有"开始"这个动作。 */
    val actionDisconnect: String,
    /** 已连接、但对方还没推流时的状态字 ——"接收中"只在真有声音时说。 */
    val stateConnected: String,
    /** 多路接收时的大字（%d = 正在推流的台数）。 */
    val stateReceivingManyFormat: String,
    /** 多台设备时的来源读数（%d = 台数，%s = 第一台的名字）。 */
    val receiverSourceManyFormat: String,
    /** 主机角色的服务开关：起服务 = 等对方接入（只有主机需要它）。 */
    val actionWaitForDevice: String,
    val actionStopWaiting: String,
    val hostServiceHint: String,
    val receiverHint: String,
    val receiverDegradedHint: String,
    val serviceRunning: String,
    val serviceStopped: String,

    // ── 主机（提供声音、被连接的一方）──────────────────────────────
    val deckSender: String,
    val senderCaptureLabel: String,
    val captureOff: String,
    val captureMic: String,
    val captureLoopback: String,
    val captureHint: String,
    val targetAddress: String,
    val targetAddressPlaceholder: String,
    val actionConnect: String,
    val actionConnecting: String,
    /** 上一次的会话已从内核会话表里消失（service 只给 `sessionDropped` 标记，怎么说由这里定）。 */
    val senderSessionDropped: String,
    /** 采集未就绪时的提示（同上：service 层 `SenderStateMapper.captureNote` 的中文常量由这组取代）。 */
    val captureNoteWaiting: String,
    val captureNoteFailed: String,
    /** 动作门禁的禁用原因（[SenderStateMapper.gateNote] 的中文常量在 UI 层由此组文案取代）。 */
    val gateEngineDown: String,
    val gateConnecting: String,
    val gateAddressEmpty: String,
    /** 带一个端口占位（%d）：示例里的端口取自内核的缺省端口，不手写数字。 */
    val gateAddressInvalidFormat: String,
    val gateNoSession: String,
    val gateAlreadySending: String,
    val gateNotSending: String,
    val gateCaptureOff: String,
    val gateCaptureStopping: String,
    val gatePeerMismatch: String,
    val actionStartSend: String,
    val actionStopSend: String,
    val senderHint: String,
    /** 主机卡的补充说明：当前**没有**自动推流，发送一律要手动点 [actionStartSend]（见 docs/72 遗留项）。 */
    val senderAutoSendHint: String,

    // ── 设备通道 ───────────────────────────────────────────────────
    val deckDevices: String,
    val devicesCountFormat: String,
    val devicesEmpty: String,
    /** 每台设备的本地音量块（只影响本机听到的大小）。 */
    val peerVolumeLabel: String,
    val peerMute: String,
    val peerUnmute: String,
    val peerMuted: String,
    /** 用户没设过本地增益时的显示值（与"设成 100%"是两件事）。 */
    val peerVolumeDefault: String,
    /** 卡底一句：说清音量是本地层、以及断开不等于永久踢掉。 */
    val devicesControlNote: String,
    val labelFingerprint: String,
    val labelAddress: String,
    val labelState: String,
    /** 发送会话标签（由 UI 组装：sessionLabel 的中文常量在 service 层，语言跟随系统时不能直接用）。 */
    val senderSessionDisconnected: String,
    val senderSessionConnected: String,
    val senderSessionSending: String,
    /** 对端会话状态标签（同上：内核字面量 → 当前语言）。 */
    val peerStateIdle: String,
    val peerStateHandshaking: String,
    val peerStateStreaming: String,
    val peerStateDegraded: String,
    val peerStateReconnecting: String,
    val peerStateFailed: String,

    // ── 诊断 ───────────────────────────────────────────────────────
    val deckDiagnostics: String,
    val diagnosticsSummary: String,
    /** 折叠时的副标题：内核报错时先说这件事（否则没人会展开一个看起来正常的折叠区）。 */
    val diagnosticsSummaryError: String,
    val semanticsExpanded: String,
    val semanticsCollapsed: String,

    val diagEngine: String,
    val diagEngineRunning: String,
    val diagEngineStopped: String,
    val diagLocalName: String,
    val diagLocalId: String,
    val diagListenAddr: String,
    val diagCaps: String,
    val diagCapsBoth: String,
    val diagCapsReceiveOnly: String,

    val diagLowLatency: String,
    val diagLowLatencyOn: String,
    val diagLowLatencyOff: String,
    val diagPerformanceMode: String,
    val diagSampleRate: String,
    val diagChannels: String,
    val diagBufferRequested: String,
    val diagBufferActual: String,
    val diagFramesUnit: String,
    /**
     * 协商帧长（诊断行）—— 本端作为**接收端**时跟随对端生效的帧长。
     *
     * 与同区的「低延迟」（diagLowLatency，那是 AudioTrack 的 PERFORMANCE_MODE 实测）是两件事：
     * 这一行回答的是「帧长联动到底生效了没有」。值是现成的数据通道（PeerView.negotiatedFrameMs
     * → PeerUi.negotiatedFrameMs），**没有为它发明新通道**。
     */
    val diagNegotiatedFrame: String,
    /** 未协商/未知时的占位符（由文案层决定显示什么，不在 Compose 里写死）。 */
    val diagFrameNone: String,

    val diagCounters: String,
    val diagUnderrunsSystem: String,
    val diagUnderrunsSource: String,
    val diagScheduleSlips: String,
    val diagQueueRejects: String,
    val diagCursorCatchups: String,
    // docs/77 §7.7：把「拍数」拆成「几个洞 / 拒的是什么 / 洞多大」。
    val diagCatchupGaps: String,
    val diagRejectKinds: String,
    val diagHoleHist: String,
    val diagQueueHighWater: String,
    val diagFramesWritten: String,
    val diagSilenceFrames: String,
    val diagFramesDropped: String,
    val diagWriteErrors: String,
    val diagWriteErrorsDetail: String,

    val diagRing: String,
    val diagRingLevel: String,
    val diagRingOverflowTotal: String,
    val diagRingOverflowWindow: String,
    val diagRingUnderrunTotal: String,
    val diagRingUnderrunWindow: String,
    val diagRingWindowSeconds: String,
    val diagRingReset: String,
    val diagRingNote: String,

    val diagQueue: String,
    val diagQueueCapacity: String,
    val diagQueueLevel: String,
    val diagQueueTarget: String,
    val leverFull: String,
    val diagQueueNote: String,

    val diagSelfTest: String,
    val diagSelfTestIdle: String,
    val diagSelfTestPassed: String,
    val diagSelfTestRejected: String,
    val diagSelfTestUnavailable: String,
    val diagSelfTestCode: String,
    val diagSelfTestShortName: String,
    val diagSelfTestDetail: String,
    val actionRunSelfTest: String,
    val actionSelfTesting: String,

    val diagExplanation: String,
    /** 诊断区：把首屏撤下来的契约细节收在这里（首屏只讲产品级的话，排障才需要这些约定）。 */
    val diagContracts: String,
    val diagHostContract: String,
    val diagCaptureContract: String,

    // ── 错误 ───────────────────────────────────────────────────────
    val errorTitle: String,
    val errorRecoveryPlayback: String,
    val errorRecoveryGeneric: String,
    val errorKernelDetail: String,
    val errorPeersReadFailed: String,

    // ── 许可页 ─────────────────────────────────────────────────────
    val licensesTitle: String,
    val actionBack: String,
    val licensesBundledFormat: String,
    val licensesMissing: String,

    // ── 软件更新（应用内）───────────────────────────────────────────
    val updateAction: String,
    val updateTitle: String,
    val updateHint: String,
    val updateCurrentFormat: String,
    val updateCheck: String,
    val updateChecking: String,
    val updateUpToDate: String,
    val updateAvailableFormat: String,
    val updatePublishedFormat: String,
    val updateNotes: String,
    val updateDownloadFormat: String,
    val updateDownloadingFormat: String,
    val updateDownloadingUnknown: String,
    val updateReadyFormat: String,
    val updateInstall: String,
    val updateContinueInstall: String,
    val updatePermissionNote: String,
    val updateDevBuildNote: String,
)

/** 中文（默认；原文案逐字沿用，只补新结构需要的句子）。 */
private val Zh = UiStrings(
    settingsTitle = "设置",
    receiveTab = "接收声音",
    sendTab = "发送声音",
    discoveryTitle = "局域网主机",
    discoveryRefresh = "刷新主机",
    discoveryRefreshing = "搜索中…",
    discoverySearching = "正在搜索同一局域网中的主机…",
    discoveryEmpty = "暂未发现主机。请让两端连接同一局域网，并在主机上打开 AudioLink。",
    discoveryHint = "选择主机连接，连上即开始接收。",
    discoveryError = "暂时无法搜索主机，正在重试。你也可以手动输入地址。",
    discoveryIncompatible = "协议版本不兼容，请更新两端 AudioLink。",
    receiveIntro = "把其他设备的声音，带到这台手机。",
    sendIntro = "让其他设备收听这台手机的声音。",
    connectGuideTitle = "连接前的准备",
    connectGuide = "让两台设备连接同一 Wi-Fi，并打开 AudioLink。填入主机地址或从发现列表点选，连上即开始接收。",
    addHost = "连接另一台主机",
    changeHost = "更换主机地址",
    connectionDetails = "连接详情",
    appearanceTitle = "外观",
    appearanceHint = "跟随系统，或选择适合当前光线的主题。",
    nshShellTitle = "界面外壳",
    nshShellHint = "当前使用经典 Compose 界面。可切换到新版 NSH 界面；前台服务、低延迟播放与系统内录保持不变。",
    nshShellSwitchToNsh = "切换到新版 NSH 界面",
    aboutTitle = "关于 AudioLink",
    backgroundTitle = "后台运行",
    lowLatencyTitle = "低延迟模式",
    lowLatencyHint = "用更短的音频帧（10 ms）换取更小的延迟，代价是带宽与耗电上升。" +
        "本开关只管这台设备**发送声音**时的帧长；作为接收端收听时，会自动跟随发送方的帧长，" +
        "不需要两台设备手动调成一样。关闭时发送方向保持默认 20 ms。" +
        "切换后自动重启音频引擎立即生效，当前发送/接收会短暂中断，重启后需重新连接。",
    showDiagnostics = "查看诊断",
    stopAll = "断开全部设备",
    guideHost = "主机",
    guideReceiver = "这台设备",
    guideHostRole = "提供声音",
    guideReceiverRole = "接收声音",
    themeAction = "主题",
    themeSystem = "跟随系统",
    themeLight = "浅色",
    themeDark = "深色",
    licensesAction = "许可",
    updateAction = "更新",

    updateTitle = "软件更新",
    updateHint = "更新只在点击时检查：AudioLink 不会在后台自动下载或安装 —— 正在推流或录音时被静默重启是不可接受的。",
    updateCurrentFormat = "当前版本 %s",
    updateCheck = "检查更新",
    updateChecking = "检查中…",
    updateUpToDate = "已是最新版本",
    updateAvailableFormat = "发现新版本 %s（当前 %s）",
    updatePublishedFormat = "发布于 %s",
    updateNotes = "更新说明",
    updateDownloadFormat = "下载并安装 %s",
    updateDownloadingFormat = "下载中… %d%%",
    updateDownloadingUnknown = "下载中…",
    updateReadyFormat = "已下载 %s，可以安装了",
    updateInstall = "安装",
    updateContinueInstall = "继续安装",
    updatePermissionNote = "已在系统设置里打开「安装未知应用」：授权后回来点「继续安装」。",
    updateDevBuildNote = "开发版：更新包与开发版签名不同，无法应用内安装（这条只验证检查链路）。",

    deckHost = "本机地址",
    hostAddrLabel = "本机地址",
    hostAddrHint = "在对方的设备上输入这个地址即可接入。",
    hostAddrMultiHint = "本机有多个局域网地址，当前为默认路由地址。",
    hostAddrMissing = "未检测到局域网地址",
    hostAddrMissingHint = "未检测到可用的局域网地址。确认本机已连接 Wi-Fi，再点「重新检测」。",
    hostAddrCopy = "复制地址",
    hostAddrCopied = "已复制",
    hostAddrRefresh = "重新检测",

    deckReceiverEntry = "连接到主机",
    receiverRoleTag = "本机将作为接收端",
    receiverEntryHint = "选择同一局域网的主机，也可以手动输入地址。",

    deckReceiver = "播放控制",
    stateReceiving = "接收中",
    stateNotReceiving = "未在接收",
    stateServiceStopped = "未在接收（服务已停止）",
    stateDegraded = "接收中（质量下降）",
    stateFailed = "接收异常",
    receiverSource = "来源",
    receiverSourceNone = "未连接到主机",
    receiverLatency = "网络延迟 (RTT)",
    receiverBitrate = "码率",
    receiverLoss = "音频丢包率",
    readoutUnknown = "—",
    actionDisconnect = "断开",
    stateConnected = "已连接",
    stateReceivingManyFormat = "接收中 · %d 台",
    receiverSourceManyFormat = "%d 台设备（%s）",
    actionWaitForDevice = "等待设备接入",
    actionStopWaiting = "停止等待",
    hostServiceHint = "服务运行期间，接收端可随时接入。",
    receiverHint = "连接后无需其他操作：主机开始推流时本机自动播放。",
    receiverDegradedHint = "链路质量下降，声音可能短暂断续。",
    serviceRunning = "服务运行中",
    serviceStopped = "服务已停止",

    deckSender = "声音来源",
    senderCaptureLabel = "发送源",
    captureOff = "关闭",
    captureMic = "麦克风",
    captureLoopback = "系统内录",
    captureHint = "系统内录每次使用都需重新授权；麦克风需录音权限。",
    targetAddress = "手动输入主机地址",
    targetAddressPlaceholder = "192.168.1.5:58290",
    actionConnect = "连接主机",
    actionConnecting = "连接中…",
    // 中性措辞：这条提示在接收端入口卡上显示，但断开也可能发生在"本机是主机"的时候
    // （对方收了声音挂断），写成"与主机的连接"在那时会指错人。
    senderSessionDropped = "与对方的连接已断开",
    captureNoteWaiting = "正在等待授权；授权后点「开始推流」开始发送",
    captureNoteFailed = "采集当前出错；恢复后点「开始推流」开始发送（对方会先看到连接、暂时没有声音）",
    gateEngineDown = "服务未运行。先点「等待设备接入」。",
    gateConnecting = "正在连接，请稍候",
    gateAddressEmpty = "请输入主机地址",
    gateAddressInvalidFormat = "地址格式不对：应是 192.168.1.5 或 192.168.1.5:%d",
    gateNoSession = "请先连接主机，再开始推流",
    gateAlreadySending = "已经在推流了",
    gateNotSending = "当前没有在推流",
    gateCaptureOff = "请先选择发送源",
    gateCaptureStopping = "采集正在停止，稍后再试",
    gatePeerMismatch = "当前连接的不是刚才那台设备，请重新连接",
    actionStartSend = "开始推流",
    actionStopSend = "停止推流",
    senderHint = "让对方听到本机的声音。设备接入后点「开始推流」开始发送。",
    senderAutoSendHint = "需先选择发送源；停止后要手动再点「开始推流」。",

    deckDevices = "设备通道",
    devicesCountFormat = "已连接 %d 台",
    devicesEmpty = "暂无已连接设备。",
    peerVolumeLabel = "音量",
    peerMute = "静音",
    peerUnmute = "取消静音",
    peerMuted = "已静音",
    peerVolumeDefault = "默认",
    devicesControlNote = "每台设备可单独调音量或静音，只影响本机听到的大小。断开只断这一条连接，对方可能自己重连。",
    labelFingerprint = "短指纹",
    labelAddress = "地址",
    labelState = "状态",
    senderSessionDisconnected = "未连接",
    senderSessionConnected = "已连接 · 未发送",
    senderSessionSending = "发送中",
    peerStateIdle = "空闲",
    peerStateHandshaking = "握手中",
    peerStateStreaming = "已连接",
    peerStateDegraded = "质量下降",
    peerStateReconnecting = "重连中",
    peerStateFailed = "失败",

    deckDiagnostics = "诊断",
    diagnosticsSummary = "内核真值默认折叠，需要时再展开",
    diagnosticsSummaryError = "内核报错了 —— 展开看原因",
    semanticsExpanded = "已展开",
    semanticsCollapsed = "已折叠",

    diagEngine = "内核（本机）",
    diagEngineRunning = "运行中（已监听 QUIC 端口）",
    diagEngineStopped = "未启动",
    diagLocalName = "本机名称",
    diagLocalId = "指纹短码",
    diagListenAddr = "监听地址",
    diagCaps = "能力",
    diagCapsBoth = "可接收 / 可发送",
    diagCapsReceiveOnly = "可接收 / 不可发送（M1 未实现）",

    diagLowLatency = "低延迟",
    diagLowLatencyOn = "已生效（PERFORMANCE_MODE_LOW_LATENCY）",
    diagLowLatencyOff = "未生效",
    diagPerformanceMode = "getPerformanceMode()",
    diagSampleRate = "采样率",
    diagChannels = "声道数",
    diagBufferRequested = "输出缓冲（请求）",
    diagBufferActual = "输出缓冲（实际生效）",
    diagFramesUnit = "帧",
    diagNegotiatedFrame = "协商帧长",
    diagFrameNone = "—",

    diagCounters = "统计",
    diagUnderrunsSystem = "欠载（系统口径）",
    diagUnderrunsSource = "欠载（供给口径）",
    diagScheduleSlips = "内核节拍超时",
    diagQueueRejects = "内核满队列拒收",
    diagCursorCatchups = "内核游标追赶",
    diagCatchupGaps = "├ 其中洞数 / 帧数",
    diagRejectKinds = "├ 拒收（真帧 / 掩帧）",
    diagHoleHist = "├ 洞大小直方图",
    diagQueueHighWater = "├ 队列最高水位",
    diagFramesWritten = "已写入音频帧",
    diagSilenceFrames = "静音填充帧",
    diagFramesDropped = "丢弃帧",
    diagWriteErrors = "写入错误次数",
    diagWriteErrorsDetail = "%d（最近错误码 %d）",

    diagRing = "播放环（内核 PCM 落地缓冲）",
    diagRingLevel = "水位",
    diagRingOverflowTotal = "溢出丢弃帧（累计）",
    diagRingOverflowWindow = "溢出丢弃帧（区间）",
    diagRingUnderrunTotal = "读空次数（累计）",
    diagRingUnderrunWindow = "读空次数（区间）",
    diagRingWindowSeconds = "区间时长",
    diagRingReset = "区间清零",
    diagRingNote = "区间增量 = 自上次清零以来的增量（前后各读一次相减）—— 用它区分「历史上丢过一大段」" +
        "与「现在正在持续丢」；累计值不受清零影响（口径不许为了好看而改）。" +
        "读空只在推流中计数：暂停/未连接时播放泵空转不计欠载。",

    diagQueue = "输出队列水位",
    diagQueueCapacity = "设备容量",
    diagQueueLevel = "设备队列水位",
    diagQueueTarget = "队列目标",
    leverFull = "满灌",
    diagQueueNote = "容量是「最多能压多少」，水位是「现在压了多少」，目标深度由档位与协商帧长自动给出 —— " +
        "真机上的延迟地板由水位决定，不是容量（低延迟模式生效 ≠ 缓冲小）。",

    diagSelfTest = "内核自检（协议 golden vectors）",
    diagSelfTestIdle = "尚未自检。自检验的是协议编解码层，不依赖引擎与连接 —— 服务未启动也能跑。",
    diagSelfTestPassed = "通过",
    diagSelfTestRejected = "内核拒绝",
    diagSelfTestUnavailable = "自检未能运行",
    diagSelfTestCode = "错误码",
    diagSelfTestShortName = "短名",
    diagSelfTestDetail = "细节",
    actionRunSelfTest = "运行自检",
    actionSelfTesting = "自检中…",

    diagContracts = "契约说明（从首屏移到这里）",
    diagHostContract = "主机：停止推流保留连接；切换发送源会重启服务并中断当前会话。",
    diagCaptureContract = "采集：系统内录每次会话需重新授权；被声明为不可捕获的应用与 DRM 内容无法录制。",
    diagExplanation = "引擎随服务启停。连接由接收端主动发起；接收端还没连上或还没推流时，供给欠载会持续增长、" +
        "输出是静音，这是预期行为。主机一侧（地址与推流）见上方「主机」。低延迟是否生效与缓冲帧数不受此影响，可直接读。",

    errorTitle = "出了点问题",
    errorRecoveryPlayback = "重新点一次「开始接收」。若还是不行，展开上面的「诊断」看内核原文。",
    errorRecoveryGeneric = "再试一次；仍然失败时展开「诊断」，用内核原文定位。",
    errorKernelDetail = "内核原文（诊断用）",
    errorPeersReadFailed = "对端列表读取失败",

    licensesTitle = "开源许可",
    actionBack = "返回",
    licensesBundledFormat = "随包分发 · %d KB",
    licensesMissing = "未找到声明文件",
)

/** English. Same structure, same semantics — 不是逐字直译，而是同一件事的英文说法。 */
private val En = UiStrings(
    settingsTitle = "Settings",
    receiveTab = "Receive",
    sendTab = "Send",
    discoveryTitle = "Local hosts",
    discoveryRefresh = "Refresh hosts",
    discoveryRefreshing = "Searching…",
    discoverySearching = "Looking for hosts on your local network…",
    discoveryEmpty = "No hosts found yet. Connect both devices to the same network and open AudioLink on the host.",
    discoveryHint = "Choose a host to connect — you start receiving as soon as it connects.",
    discoveryError = "Unable to search for hosts. Retrying automatically. You can also enter an address manually.",
    discoveryIncompatible = "Incompatible protocol. Update AudioLink on both devices.",
    receiveIntro = "Listen to another device on this phone.",
    sendIntro = "Share this phone's audio with your other devices.",
    connectGuideTitle = "Before you connect",
    connectGuide = "Connect both devices to the same Wi-Fi and open AudioLink. Enter the host's address, or pick it from the list — you start receiving as soon as it connects.",
    addHost = "Connect another host",
    changeHost = "Change host address",
    connectionDetails = "Connection details",
    appearanceTitle = "Appearance",
    appearanceHint = "Follow your system or choose a theme for your surroundings.",
    nshShellTitle = "Interface shell",
    nshShellHint = "You are using the classic Compose UI. You can switch to the new NSH UI; foreground services, low-latency playback and system audio capture stay the same.",
    nshShellSwitchToNsh = "Switch to new NSH UI",
    aboutTitle = "About AudioLink",
    backgroundTitle = "Background activity",
    lowLatencyTitle = "Low-latency mode",
    lowLatencyHint = "Shorter audio frames (10 ms) for lower delay, at the cost of more " +
        "bandwidth and battery. This switch only sets the frame length for audio sent from " +
        "this device; when receiving, it follows the sender's frame length automatically, so " +
        "the two devices no longer need to match settings by hand. Off keeps the default " +
        "20 ms for sending. Switching automatically restarts the audio engine to apply " +
        "immediately; current sending/receiving is briefly interrupted and needs to reconnect.",
    showDiagnostics = "View diagnostics",
    stopAll = "Disconnect all devices",
    guideHost = "Host",
    guideReceiver = "This device",
    guideHostRole = "Provides audio",
    guideReceiverRole = "Receives audio",
    themeAction = "Theme",
    themeSystem = "Follow system",
    themeLight = "Light",
    themeDark = "Dark",
    licensesAction = "Licenses",
    updateAction = "Updates",

    updateTitle = "Software update",
    updateHint = "Updates are checked only when you ask: AudioLink never downloads or installs in the background — being restarted silently while streaming is not acceptable.",
    updateCurrentFormat = "Current version %s",
    updateCheck = "Check for updates",
    updateChecking = "Checking…",
    updateUpToDate = "You are up to date",
    updateAvailableFormat = "Version %s available (you have %s)",
    updatePublishedFormat = "Published %s",
    updateNotes = "Release notes",
    updateDownloadFormat = "Download and install %s",
    updateDownloadingFormat = "Downloading… %d%%",
    updateDownloadingUnknown = "Downloading…",
    updateReadyFormat = "Version %s downloaded — ready to install",
    updateInstall = "Install",
    updateContinueInstall = "Continue install",
    updatePermissionNote = "The system page for installing unknown apps was opened — grant it, then come back and tap Continue install.",
    updateDevBuildNote = "Development build: the release APK cannot be installed over a dev build (checks only).",

    deckHost = "This device's address",
    hostAddrLabel = "This device's address",
    hostAddrHint = "Enter this address on the other device to connect.",
    hostAddrMultiHint = "This device has several LAN addresses; the default-route address is shown.",
    hostAddrMissing = "No LAN address detected",
    hostAddrMissingHint = "No usable LAN address detected. Make sure Wi-Fi is connected, then tap Refresh.",
    hostAddrCopy = "Copy address",
    hostAddrCopied = "Copied",
    hostAddrRefresh = "Refresh",

    deckReceiverEntry = "Connect to a host",
    receiverRoleTag = "This device becomes a receiver",
    receiverEntryHint = "Choose a host on your local network, or enter its address manually.",

    deckReceiver = "Playback",
    stateReceiving = "Receiving",
    stateNotReceiving = "Not receiving",
    stateServiceStopped = "Not receiving (service stopped)",
    stateDegraded = "Receiving (degraded)",
    stateFailed = "Receiver error",
    receiverSource = "Source",
    receiverSourceNone = "Not connected to a host",
    receiverLatency = "Network RTT",
    receiverBitrate = "Bitrate",
    receiverLoss = "Audio packet loss",
    readoutUnknown = "—",
    actionDisconnect = "Disconnect",
    stateConnected = "Connected",
    stateReceivingManyFormat = "Receiving · %d devices",
    receiverSourceManyFormat = "%d devices (%s)",
    actionWaitForDevice = "Wait for a device",
    actionStopWaiting = "Stop waiting",
    hostServiceHint = "Receivers can connect while the service is running.",
    receiverHint = "No further action is needed — playback starts when the host streams.",
    receiverDegradedHint = "Link quality dropped; audio may stutter briefly.",
    serviceRunning = "Service running",
    serviceStopped = "Service stopped",

    deckSender = "Audio source",
    senderCaptureLabel = "Capture source",
    captureOff = "Off",
    captureMic = "Microphone",
    captureLoopback = "System audio",
    captureHint = "System audio requires a new consent each time; the microphone requires the record permission.",
    targetAddress = "Enter host address manually",
    targetAddressPlaceholder = "192.168.1.5 or 192.168.1.5:58290",
    actionConnect = "Connect to host",
    actionConnecting = "Connecting…",
    senderSessionDropped = "Disconnected from the other device",
    captureNoteWaiting = "Waiting for permission — tap “Start streaming” once it is granted",
    captureNoteFailed = "Capture failed; tap “Start streaming” once it recovers " +
        "(the receiver sees the connection but no audio yet)",
    gateEngineDown = "The service is not running. Tap “Wait for a device” first.",
    gateConnecting = "Connecting…",
    gateAddressEmpty = "Enter the host address",
    gateAddressInvalidFormat = "Address looks wrong: use 192.168.1.5 or 192.168.1.5:%d",
    gateNoSession = "Connect to a host before streaming",
    gateAlreadySending = "Already streaming",
    gateNotSending = "Not streaming right now",
    gateCaptureOff = "Select a capture source first",
    gateCaptureStopping = "Capture is stopping — try again in a moment",
    gatePeerMismatch = "This is not the device you just connected to; connect again",
    actionStartSend = "Start streaming",
    actionStopSend = "Stop streaming",
    senderHint = "Let the other device hear this device. Tap “Start streaming” once a device connects.",
    senderAutoSendHint = "A capture source is required; tap “Start streaming” again after stopping.",

    deckDevices = "Devices",
    devicesCountFormat = "%d connected",
    devicesEmpty = "No devices connected.",
    peerVolumeLabel = "Volume",
    peerMute = "Mute",
    peerUnmute = "Unmute",
    peerMuted = "Muted",
    peerVolumeDefault = "Default",
    devicesControlNote = "Each device has its own volume and mute, affecting only what this device hears. " +
        "Disconnecting only ends that connection — the peer may reconnect on its own.",
    labelFingerprint = "Fingerprint",
    labelAddress = "Address",
    labelState = "State",
    senderSessionDisconnected = "Not connected",
    senderSessionConnected = "Connected · idle",
    senderSessionSending = "Streaming",
    peerStateIdle = "Idle",
    peerStateHandshaking = "Handshaking",
    peerStateStreaming = "Streaming",
    peerStateDegraded = "Degraded",
    peerStateReconnecting = "Reconnecting",
    peerStateFailed = "Failed",

    deckDiagnostics = "Diagnostics",
    diagnosticsSummary = "Kernel truth, collapsed by default",
    diagnosticsSummaryError = "Kernel error — expand for details",
    semanticsExpanded = "expanded",
    semanticsCollapsed = "collapsed",

    diagEngine = "Kernel (this device)",
    diagEngineRunning = "Running (QUIC port listening)",
    diagEngineStopped = "Not started",
    diagLocalName = "Local name",
    diagLocalId = "Fingerprint",
    diagListenAddr = "Listen address",
    diagCaps = "Capabilities",
    diagCapsBoth = "receive + send",
    diagCapsReceiveOnly = "receive only (send not implemented in M1)",

    diagLowLatency = "Low latency",
    diagLowLatencyOn = "active (PERFORMANCE_MODE_LOW_LATENCY)",
    diagLowLatencyOff = "not active",
    diagPerformanceMode = "getPerformanceMode()",
    diagSampleRate = "Sample rate",
    diagChannels = "Channels",
    diagBufferRequested = "Output buffer (requested)",
    diagBufferActual = "Output buffer (effective)",
    diagFramesUnit = "frames",
    diagNegotiatedFrame = "Negotiated frame",
    diagFrameNone = "—",

    diagCounters = "Counters",
    diagUnderrunsSystem = "Underruns (track)",
    diagUnderrunsSource = "Underruns (source)",
    diagScheduleSlips = "Engine missed beats",
    diagQueueRejects = "Engine queue rejects",
    diagCursorCatchups = "Engine cursor catchups",
    diagCatchupGaps = "├ holes / frames",
    diagRejectKinds = "├ rejects (real / conceal)",
    diagHoleHist = "├ hole size histogram",
    diagQueueHighWater = "├ peak queue depth",
    diagFramesWritten = "Frames written",
    diagSilenceFrames = "Silence frames",
    diagFramesDropped = "Frames dropped",
    diagWriteErrors = "Write errors",
    diagWriteErrorsDetail = "%d (last error code %d)",

    diagRing = "Playout ring (kernel PCM buffer)",
    diagRingLevel = "Level",
    diagRingOverflowTotal = "Overflow drops (total)",
    diagRingOverflowWindow = "Overflow drops (window)",
    diagRingUnderrunTotal = "Empty reads (total)",
    diagRingUnderrunWindow = "Empty reads (window)",
    diagRingWindowSeconds = "Window length",
    diagRingReset = "Reset window",
    diagRingNote = "Window delta = change since the last reset (two reads subtracted). It separates a big chunk dropped " +
        "in the past from drops happening right now. Totals are never rewritten by a reset. " +
        "Starvation is only counted while streaming: an idle pump is not an underrun.",

    diagQueue = "Output queue level",
    diagQueueCapacity = "Device capacity",
    diagQueueLevel = "Queue level",
    diagQueueTarget = "Queue target",
    leverFull = "Full",
    diagQueueNote = "Capacity is how much can be squeezed; level is how much is held right now. The target depth " +
        "follows the profile and the negotiated frame length automatically — on real devices the latency floor is " +
        "set by the level, not the capacity (low-latency mode being active does not mean the buffer is small).",

    diagSelfTest = "Kernel self-test (protocol golden vectors)",
    diagSelfTestIdle = "Not run yet. It exercises the protocol codec only — no engine or connection needed, so it works " +
        "even with the service stopped.",
    diagSelfTestPassed = "passed",
    diagSelfTestRejected = "Rejected by the kernel",
    diagSelfTestUnavailable = "Self-test could not run",
    diagSelfTestCode = "Error code",
    diagSelfTestShortName = "Short name",
    diagSelfTestDetail = "Detail",
    actionRunSelfTest = "Run self-test",
    actionSelfTesting = "Running…",

    diagContracts = "Contracts (moved off the main screen)",
    diagHostContract = "Host: stopping a stream keeps the connection; switching the capture source " +
        "restarts the service and ends the current session.",
    diagCaptureContract = "Capture: system audio needs a fresh consent per session; non-capturable apps and " +
        "DRM content cannot be recorded.",
    diagExplanation = "The engine follows the service. Connections are initiated by the receiver; until a receiver connects " +
        "and streams, source underruns keep growing and the output stays silent — that is expected. Host duties (address " +
        "and streaming) are above, in Host. Whether low latency is active and the buffer size are unaffected.",

    errorTitle = "Something went wrong",
    errorRecoveryPlayback = "Tap Start receiving again. If it still fails, expand Diagnostics above for the kernel text.",
    errorRecoveryGeneric = "Try again; if it keeps failing, expand Diagnostics and read the kernel text.",
    errorKernelDetail = "Kernel message (diagnostics)",
    errorPeersReadFailed = "Could not read the peer list",

    licensesTitle = "Open source licenses",
    actionBack = "Back",
    licensesBundledFormat = "Bundled with the app · %d KB",
    licensesMissing = "Notices file not found",
)

object AudioLinkStrings {
    val zh: UiStrings = Zh
    val en: UiStrings = En

    /** 系统语言 → 文案。中文（含 zh-CN / zh-TW，按语言前缀判断）说中文，其余说英文。 */
    fun forLanguage(language: String): UiStrings =
        if (language.lowercase(Locale.ROOT).startsWith("zh")) zh else en
}

/** 当前语言下的文案表；由 [com.gotkicry.audiolink.ui.screens.AudioLinkRoot] 提供。 */
val LocalStrings = staticCompositionLocalOf { AudioLinkStrings.zh }
