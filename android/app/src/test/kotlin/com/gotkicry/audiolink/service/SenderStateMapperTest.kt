package com.gotkicry.audiolink.service

import com.gotkicry.audiolink.capture.CaptureState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * 发送接线（连接 + 推流）的**纯逻辑**测试。
 *
 * 断言一律用字面量（不引用被测实现里的常量/推导）—— 第 107 轮的教训：用实现常量写断言，
 * 阈值写错时测试永远绿。例如 `1002` 在断言里是**字面量**，与协议表里的数值各自独立表述，
 * 表变了而这里没跟着变就会红。
 */
class SenderStateMapperTest {

    private fun peer(id: String, session: ULong?, state: String = "streaming") = PeerUi(
        idShort = id,
        name = id,
        addr = "192.168.1.5:58290",
        state = state,
        stateLabel = PeerStateMapper.stateLabel(state),
        inboundSession = session,
    )

    private fun sender(addr: String = "192.168.1.5", connecting: Boolean = false) =
        SenderUiState(targetAddr = addr, connecting = connecting)

    @Test
    fun browsingFollowsTheRoleEvenBeforeCaptureStartsAndDuringEngineRestart() {
        val receiver = PlaybackUiState(serviceRunning = true, engineRunning = true)
        assertTrue(receiver.canBrowse)
        assertFalse(receiver.copy(sendMode = true).canBrowse)
        assertFalse(receiver.copy(sendMode = true, engineCanSend = true).canBrowse)
        assertFalse(receiver.copy(engineCanSend = true).canBrowse)
        assertFalse(receiver.copy(engineRunning = false).canBrowse)
    }

    @Test
    fun acceptsBareIpAndIpWithPort() {
        assertEquals(SendGate.Allowed, SenderStateMapper.addressGate("192.168.1.5"))
        assertEquals(SendGate.Allowed, SenderStateMapper.addressGate("192.168.1.5:58290"))
        assertEquals("两侧空白应被忽略", SendGate.Allowed, SenderStateMapper.addressGate("  192.168.1.5  "))
    }

    @Test
    fun rejectsEmptyAndMalformedAddress() {
        assertEquals(SendGate.AddressEmpty, SenderStateMapper.addressGate(""))
        assertEquals(SendGate.AddressEmpty, SenderStateMapper.addressGate("   "))
        assertEquals(SendGate.AddressInvalid, SenderStateMapper.addressGate("192.168.1.5:0"))
        assertEquals(SendGate.AddressInvalid, SenderStateMapper.addressGate("192.168.1.5:99999"))
        assertEquals(SendGate.AddressInvalid, SenderStateMapper.addressGate("192.168.1.5:abc"))
        assertEquals(SendGate.AddressInvalid, SenderStateMapper.addressGate("192.168.1.5 5"))
    }

    // ---- 连接门禁 ----

    /**
     * 真机评审 P0：服务没起来**不再**是连接的禁用原因。
     *
     * 点「连接主机」现在会自动把服务拉起来（`AudioLinkService.connectSender` 里的就绪等待），
     * 所以"引擎没起来"是应用自己的事，不是用户的事。曾经它把按钮变灰，把用户赶去找另一个
     * 叫「开始接收」的按钮 —— 而那两个按钮做的是同一件事。
     */
    @Test
    fun connectIsNeverBlockedByTheEngineBeingDown() {
        assertEquals(
            "填了合法地址就必须能按，哪怕服务一个都没启动",
            SendGate.Allowed,
            SenderStateMapper.canConnect(sender(), targetAddr = "192.168.1.5"),
        )
    }

    @Test
    fun connectBlockedWhileConnectingAndWhenAddressBad() {
        assertEquals(
            SendGate.Connecting,
            SenderStateMapper.canConnect(sender(connecting = true), targetAddr = "192.168.1.5"),
        )
        assertEquals(
            SendGate.AddressEmpty,
            SenderStateMapper.canConnect(sender(), targetAddr = ""),
        )
        assertEquals(
            SendGate.Allowed,
            SenderStateMapper.canConnect(sender(), targetAddr = "192.168.1.5"),
        )
    }

    /**
     * 真机回归（2026-09-18）：门禁曾经读 `sender.targetAddr`（**服务侧**那份副本），而它只在
     * `connect()` 被触发之后才由服务回填 —— 于是形成死锁：地址进了输入框但没进服务 → 按钮禁用 →
     * 连接触发不了 → 服务侧永远是空 → 按钮永远点不动。
     * 真机现象：用户填好地址后按钮点不动，界面还挂着「先填电脑的地址（例如 192.168.1.5）」。
     */
    @Test
    fun connectGateReadsTheTextFieldNotTheServiceCopy() {
        val fresh = sender(addr = "")
        // 注意 assertEquals 的三参形式是 (message, expected, actual) —— message 在**第一位**。
        assertEquals(
            "输入框里有合法地址就必须放行 —— 不能等服务的副本先知道",
            SendGate.Allowed,
            SenderStateMapper.canConnect(fresh, targetAddr = "192.168.3.200"),
        )
        assertEquals(
            SendGate.AddressEmpty,
            SenderStateMapper.canConnect(fresh, targetAddr = "   "),
        )
    }

    @Test
    fun connectFailureIsAlwaysWordedAsFailure() {
        val noPeer = SenderStateMapper.noteForConnectFailure(1002, "no peer session")
        assertTrue("1002 现在就是一次失败：$noPeer", noPeer.contains("失败"))
        assertTrue("要带上错误码便于排查：$noPeer", noPeer.contains("1002"))

        val busy = SenderStateMapper.noteForConnectFailure(1009, "busy")
        assertTrue("真失败要说明可重试：$busy", busy.contains("失败"))
        assertTrue("要带上可重试的语义：$busy", busy.contains("可以再试"))

        val noCode = SenderStateMapper.noteForConnectFailure(0, "")
        assertTrue("没有错误码时也要给人话：$noCode", noCode.isNotEmpty())
    }

    @Test
    fun authorizationAndCaptureMustFinishBeforeAutomaticBroadcast() {
        val sessions = BroadcastSessions()
        val connected = listOf(peer("A", 1uL))
        for (state in CaptureState.entries.filterNot { it == CaptureState.Running }) {
            assertTrue(sessions.pendingStarts(connected, state).isEmpty())
        }
        assertEquals(listOf(1uL), sessions.pendingStarts(connected, CaptureState.Running))
        assertTrue(sessions.pendingStarts(connected, CaptureState.Running).isEmpty())
        assertFalse(sessions.snapshot(connected.first(), CaptureState.Running).broadcasting)
        sessions.complete(1uL, success = true)
        assertTrue(sessions.snapshot(connected.first(), CaptureState.Running).broadcasting)
        assertFalse(sessions.snapshot(connected.first(), CaptureState.Failed).broadcasting)
    }

    @Test
    fun onlyEstablishedInboundSessionsAreEligible() {
        val sessions = BroadcastSessions()
        val peers = listOf(
            peer("outbound", null), peer("idle", 1uL, "idle"), peer("connecting", 2uL, "handshaking"),
            peer("retry", 3uL, "reconnecting"), peer("lost", 4uL, "failed"), peer("ok", 5uL),
            peer("weak", 6uL, "degraded"),
        )
        assertEquals(listOf(5uL, 6uL), sessions.pendingStarts(peers, CaptureState.Running))
    }

    @Test
    fun receiversJoinLeaveAndReconnectIndependently() {
        val sessions = BroadcastSessions()
        val running = CaptureState.Running
        val first = peer("A", 1uL)
        val second = peer("B", 2uL)
        assertTrue(sessions.pendingStarts(emptyList(), running).isEmpty())
        assertEquals(listOf(1uL, 2uL), sessions.pendingStarts(listOf(first, second), running))
        sessions.complete(1uL, success = true)
        sessions.complete(2uL, success = false)
        assertTrue(sessions.snapshot(first, running).broadcasting)
        assertTrue(sessions.snapshot(second, running).broadcastFailed)
        assertTrue(sessions.pendingStarts(listOf(first, second), running).isEmpty())
        val replacement = peer("B", 3uL)
        assertEquals(listOf(3uL), sessions.pendingStarts(listOf(first, replacement), running))
        sessions.complete(2uL, success = true)
        assertFalse(sessions.snapshot(replacement, running).broadcasting)
        sessions.complete(3uL, success = true)
        assertTrue(sessions.pendingStarts(listOf(replacement), running).isEmpty())
        assertFalse(sessions.snapshot(first, running).broadcasting)
        assertTrue(sessions.snapshot(replacement, running).broadcasting)
        sessions.clear()
        assertFalse(sessions.snapshot(replacement, running).broadcasting)
    }
}
