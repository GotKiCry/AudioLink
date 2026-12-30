package com.gotkicry.audiolink.service

import com.gotkicry.audiolink.capture.CaptureState

/** 连接结果供接收页使用。广播状态汇总自每条入站会话。 */
data class SenderUiState(
    val targetAddr: String = "",
    val connecting: Boolean = false,
    val sending: Boolean = false,
    val muted: Boolean = false,
    val receiveRequest: Boolean = false,
    val connectFailure: String = "",
    val error: String? = null,
)

/** 主线程独占。新会话即使复用同一设备指纹，也需要重新发送 OPEN_STREAM。 */
internal class BroadcastSessions {
    private enum class State { Starting, Sending, Failed }

    private val sessions = mutableMapOf<ULong, State>()

    fun clear() = sessions.clear()

    /** 先登记再调用异步 FFI，防止下一拍对同一会话重复开流。 */
    fun pendingStarts(peers: List<PeerUi>, capture: CaptureState): List<ULong> {
        sessions.keys.retainAll(peers.mapNotNull { it.inboundSession }.toSet())
        if (capture != CaptureState.Running) return emptyList()
        return peers.mapNotNull { peer ->
            val session = peer.inboundSession ?: return@mapNotNull null
            if (peer.state != "streaming" && peer.state != "degraded") return@mapNotNull null
            if (sessions.putIfAbsent(session, State.Starting) == null) session else null
        }
    }

    fun complete(session: ULong, success: Boolean) {
        if (sessions[session] == State.Starting) {
            sessions[session] = if (success) State.Sending else State.Failed
        }
    }

    fun snapshot(peer: PeerUi, capture: CaptureState): PeerUi {
        val session = peer.inboundSession ?: return peer
        val status = sessions[session]
        return peer.copy(
            broadcasting = status == State.Sending && capture == CaptureState.Running &&
                (peer.state == "streaming" || peer.state == "degraded"),
            broadcastFailed = status == State.Failed,
        )
    }
}

internal enum class SendGate { Allowed, Connecting, AddressEmpty, AddressInvalid }

internal object SenderStateMapper {
    /** 端口缺省提示用（内核 `parse_addr` 缺省走 QUIC 默认端口）。 */
    const val DEFAULT_PORT_HINT: Int = 58_290

    /**
     * 目标地址的**格式**校验（只判本地能判的部分；地址是否可达由 `connect()` 说了算）。
     *
     * 口径与内核 `parse_addr` 对齐：接受 `ip` 或 `ip:port`，只有 `ip` 时用默认 QUIC 端口。
     * 这里判格式是为了**在按下连接之前**就能给出人话原因（避免一次必然失败的网络调用）。
     */
    fun addressGate(raw: String): SendGate {
        val text = raw.trim()
        if (text.isEmpty()) return SendGate.AddressEmpty
        val (host, portText) = if (text.count { it == ':' } == 1) {
            text.substringBefore(':') to text.substringAfter(':')
        } else {
            text to null
        }
        if (host.isEmpty() || host.any { it.isWhitespace() }) return SendGate.AddressInvalid
        if (portText != null) {
            val port = portText.toIntOrNull()
            if (port == null || port !in 1..65_535) return SendGate.AddressInvalid
        }
        return SendGate.Allowed
    }

    /**
     * 能否发起连接。
     *
     * `targetAddr` 必须是**输入框里的当前值**，不是 `sender.targetAddr`。
     * 为什么（2026-09-18 真机踩到）：`sender.targetAddr` 是**服务侧**的回填副本，只在 `connect()`
     * 被触发之后才有值。用它判门禁会形成**死锁** —— 地址还没进服务 → 按钮禁用 → 连接触发不了 →
     * 服务侧永远是空 → 按钮永远点不动，而界面还挂着「先填电脑的地址」。
     * 门禁判的是「用户现在能不能按」，输入框就是唯一的事实来源。
     *
     * **为什么不再看引擎在不在跑**（2026-09 真机评审的 P0）：点「连接主机」现在会自动把服务拉起来
     * 并等它就绪（见 `AudioLinkService.connectSender`），"引擎没起来"不再是用户的问题 ——
     * 曾经它把按钮变灰、把用户赶去找另一个叫「开始接收」的按钮，而那两个其实是同一件事。
     * 用户能按、按了会成，这就是全部判据。
     */
    fun canConnect(sender: SenderUiState, targetAddr: String): SendGate {
        if (sender.connecting) return SendGate.Connecting
        return addressGate(targetAddr)
    }

    /** 连接失败的文案：一律是失败 + 可否重试（连接不再有「等用户回一个码」这种中间态）。 */
    fun noteForConnectFailure(code: Int, detail: String?): String {
        val suffix = detail?.trim().orEmpty()
        return when {
            code > 0 -> "连接失败（$code）${if (suffix.isEmpty()) "" else "：$suffix"}；可以再试一次"
            else -> "连接失败${if (suffix.isEmpty()) "" else "：$suffix"}；可以再试一次"
        }
    }
}
