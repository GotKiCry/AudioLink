package com.gotkicry.audiolink.shell

import com.gotkicry.audiolink.capture.CaptureSourceKind
import com.gotkicry.audiolink.capture.CaptureState
import com.gotkicry.audiolink.service.LanDiscoveryState
import com.gotkicry.audiolink.service.LanHost
import com.gotkicry.audiolink.service.PeerUi
import com.gotkicry.audiolink.service.PlaybackUiState
import com.gotkicry.audiolink.service.RecentHost
import com.gotkicry.audiolink.service.SenderUiState
import com.gotkicry.audiolink.service.recentHostsAfterConnect
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NshHostProtocolTest {

    private fun sampleState() = PlaybackUiState(
        serviceRunning = true,
        playing = true,
        lowLatency = true,
        sampleRate = 48_000,
        channelCount = 2,
        requestedBufferFrames = 960,
        actualBufferFrames = 1_920,
        trackUnderruns = 3,
        framesWritten = 12_345,
        engineRunning = true,
        engineName = "PJZ110",
        engineIdShort = "ABCD1234",
        engineAddr = "192.168.3.21:58290",
        engineCanReceive = true,
        engineCanSend = true,
        peers = listOf(
            PeerUi(
                idShort = "PEER0001",
                name = "客厅电脑",
                addr = "192.168.3.10:58290",
                state = "streaming",
                stateLabel = "已连接",
                e2eLatencyUs = 25_000,
                bitrateBps = 160_000,
                lossPct = 0.5,
                idHex = "full-peer-hex",
                localGain = 1_000u,
                rttUs = 12_000,
                negotiatedFrameMs = 20,
                jitterMaxMs = 250,
                broadcasting = true,
            ),
        ),
        captureSelection = CaptureSourceKind.SystemLoopback,
        captureState = CaptureState.Running,
        captureNote = "正在采集",
        sender = SenderUiState(
            targetAddr = "192.168.3.10",
            sending = true,
        ),
    )

    private fun inputs(state: PlaybackUiState = sampleState()) = NshHostProtocol.StateInputs(
        appVersion = "1.0.2-alpha.2",
        debug = true,
        state = state,
        telemetry = NshHostProtocol.TelemetrySnapshot(
            peers = 1,
            streamId = 7,
            rttUs = 120_000,
            jitterUs = 900,
            jitterP95Us = 2_000,
            lossPctX100 = 4,
            bitrateBps = 161_000,
            frameMs = 20,
            channels = 2,
            bufferLevelUs = 40_000,
            underruns = 0,
            plcCount = 1,
            lateDrops = 2,
            e2eLatencyUs = 25_000,
        ),
        discovery = LanDiscoveryState(
            hosts = listOf(LanHost("HOST0001", "书房电脑", "192.168.3.10:58290", true)),
            scanning = false,
        ),
        update = NshHostProtocol.UpdateSnapshot(
            state = "available",
            currentVersion = "1.0.2-alpha.2",
            version = "1.0.3",
            notes = "fixes",
            publishedAt = "2026-12-01T00:00:00Z",
        ),
        hostNotice = null,
    )

    @Test
    fun validateRequestRequiresCurrentVersion() {
        assertNull(NshHostProtocol.validateRequest(mapOf("api" to NshHostProtocol.API_VERSION)))
        assertNotNull(NshHostProtocol.validateRequest(null))
        assertNotNull(NshHostProtocol.validateRequest(mapOf("api" to 1)))
        assertNotNull(NshHostProtocol.validateRequest(mapOf("cmd" to "service.start")))
        assertTrue(NshHostProtocol.validateRequest(mapOf("api" to 1))!!.contains("expected 4"))
    }

    @Test
    fun parseCommandAcceptsKnownCommandsAndValidatesArguments() {
        val start = NshHostProtocol.parseCommand(mapOf("api" to NshHostProtocol.API_VERSION, "cmd" to "service.start"))
        assertTrue(start is NshHostProtocol.CommandParse.Valid)
        assertEquals("service.start", (start as NshHostProtocol.CommandParse.Valid).name)

        val connect = NshHostProtocol.parseCommand(
            mapOf("api" to NshHostProtocol.API_VERSION, "cmd" to "sender.connect", "addr" to " 192.168.3.10 "),
        )
        assertEquals(
            "192.168.3.10",
            (connect as NshHostProtocol.CommandParse.Valid).args["addr"],
        )

        val capture = NshHostProtocol.parseCommand(
            mapOf("api" to NshHostProtocol.API_VERSION, "cmd" to "capture.select", "source" to "systemLoopback"),
        )
        assertEquals(
            "systemLoopback",
            (capture as NshHostProtocol.CommandParse.Valid).args["source"],
        )

        val gain = NshHostProtocol.parseCommand(
            mapOf(
                "api" to NshHostProtocol.API_VERSION,
                "cmd" to "peer.setGain",
                "peerIdHex" to "abc",
                "gainPermille" to 1500,
            ),
        )
        assertEquals(1500, (gain as NshHostProtocol.CommandParse.Valid).args["gainPermille"])

        for (priority in listOf("latency", "stability")) {
            val parsed = NshHostProtocol.parseCommand(
                mapOf(
                    "api" to NshHostProtocol.API_VERSION,
                    "cmd" to "settings.setPeerJitterPriority",
                    "peerIdHex" to "full-peer-hex",
                    "priority" to priority,
                ),
            )
            val valid = parsed as NshHostProtocol.CommandParse.Valid
            assertEquals(priority, valid.args["priority"])
            assertEquals("full-peer-hex", valid.args["peerIdHex"])
        }
    }

    @Test
    fun parseCommandRejectsBadArgumentsWithStableCodes() {
        fun invalid(data: Any?) = NshHostProtocol.parseCommand(data) as NshHostProtocol.CommandParse.Invalid

        assertEquals("E_INVALID_ARGS", invalid(null).code)
        assertEquals("E_INVALID_ARGS", invalid(mapOf("api" to NshHostProtocol.API_VERSION)).code)
        assertEquals("E_UNKNOWN_CMD", invalid(mapOf("api" to NshHostProtocol.API_VERSION, "cmd" to "service.restart")).code)
        // 2026-12-17：旧 Compose 回退已删除，shell.useLegacy 不再是合法命令。
        assertEquals(
            "E_UNKNOWN_CMD",
            invalid(mapOf("api" to NshHostProtocol.API_VERSION, "cmd" to "shell.useLegacy")).code,
        )
        assertEquals(
            "E_INVALID_ARGS",
            invalid(mapOf("api" to NshHostProtocol.API_VERSION, "cmd" to "sender.connect", "addr" to "  ")).code,
        )
        assertEquals(
            "E_INVALID_ARGS",
            invalid(mapOf("api" to NshHostProtocol.API_VERSION, "cmd" to "capture.select", "source" to "camera")).code,
        )
        assertEquals(
            "E_INVALID_ARGS",
            invalid(mapOf("api" to NshHostProtocol.API_VERSION, "cmd" to "peer.disconnect")).code,
        )
        assertEquals(
            "E_INVALID_ARGS",
            invalid(
                mapOf(
                    "api" to NshHostProtocol.API_VERSION,
                    "cmd" to "peer.setGain",
                    "peerIdHex" to "abc",
                    "gainPermille" to 2001,
                ),
            ).code,
        )
        assertEquals(
            "E_INVALID_ARGS",
            invalid(
                mapOf(
                    "api" to NshHostProtocol.API_VERSION,
                    "cmd" to "settings.setPeerJitterPriority",
                    "peerIdHex" to "full-peer-hex",
                    "priority" to "stable",
                ),
            ).code,
        )
        assertEquals(
            "E_INVALID_ARGS",
            invalid(
                mapOf(
                    "api" to NshHostProtocol.API_VERSION,
                    "cmd" to "settings.setPeerJitterPriority",
                    "priority" to "latency",
                ),
            ).code,
        )
        assertEquals(
            "E_INVALID_ARGS",
            invalid(
                mapOf(
                    "api" to NshHostProtocol.API_VERSION,
                    "cmd" to "settings.setPeerJitterPriority",
                    "peerIdHex" to "full-peer-hex",
                ),
            ).code,
        )
        // 低延迟开关与全局抖动策略命令已移除，旧命令按未知命令拒绝。
        assertEquals(
            "E_UNKNOWN_CMD",
            invalid(mapOf("api" to NshHostProtocol.API_VERSION, "cmd" to "settings.setLowLatency", "enabled" to true)).code,
        )
        assertEquals(
            "E_UNKNOWN_CMD",
            invalid(mapOf("api" to NshHostProtocol.API_VERSION, "cmd" to "settings.setJitterPriority", "priority" to "latency")).code,
        )
    }

    @Test
    fun commandAndErrorEnvelopesCarryApiVersion() {
        val ok = NshHostProtocol.okCommand("service.start")
        assertEquals(true, ok["ok"])
        assertEquals(4, ok["api"])
        @Suppress("UNCHECKED_CAST")
        val result = ok["result"] as Map<String, Any>
        assertEquals(true, result["accepted"])
        assertEquals("service.start", result["command"])

        val error = NshHostProtocol.error("E_BUSY", "already connecting")
        assertEquals(false, error["ok"])
        assertEquals(4, error["api"])
        @Suppress("UNCHECKED_CAST")
        val body = error["error"] as Map<String, Any>
        assertEquals("E_BUSY", body["code"])
        assertEquals("already connecting", body["message"])
    }

    @Test
    fun stateSnapshotMapsRealServiceDiscoveryAndTelemetryFields() {
        val envelope = NshHostProtocol.okState(inputs())
        assertEquals(true, envelope["ok"])
        assertEquals(4, envelope["api"])

        @Suppress("UNCHECKED_CAST")
        val state = envelope["state"] as Map<String, Any>

        @Suppress("UNCHECKED_CAST")
        val host = state["host"] as Map<String, Any>
        assertEquals("android", host["platform"])
        assertEquals("1.0.2-alpha.2", host["versionName"])
        assertEquals(true, host["debug"])
        assertEquals("nsh", host["shell"])

        @Suppress("UNCHECKED_CAST")
        val service = state["service"] as Map<String, Any>
        assertEquals(true, service["running"])
        assertEquals(false, service["sendMode"])
        assertEquals(48_000, service["sampleRate"])
        assertEquals(12_345L, service["framesWritten"])
        assertEquals("", service["lastError"])

        @Suppress("UNCHECKED_CAST")
        val engine = state["engine"] as Map<String, Any>
        assertEquals("PJZ110", engine["name"])
        assertEquals("192.168.3.21:58290", engine["addr"])

        @Suppress("UNCHECKED_CAST")
        val peers = state["peers"] as List<Map<String, Any>>
        assertEquals(1, peers.size)
        assertEquals("full-peer-hex", peers[0]["idHex"])
        assertEquals(true, peers[0]["streaming"])
        assertEquals(50, peers[0]["lossPctX100"])
        assertEquals(1000, peers[0]["localGainPermille"])
        assertEquals(20, peers[0]["negotiatedFrameMs"])
        assertEquals(250, peers[0]["jitterMaxMs"])
        assertEquals("stability", peers[0]["jitterPriority"])

        @Suppress("UNCHECKED_CAST")
        val capture = state["capture"] as Map<String, Any>
        assertEquals("systemLoopback", capture["selection"])
        assertEquals("Running", capture["state"])

        @Suppress("UNCHECKED_CAST")
        val sender = state["sender"] as Map<String, Any>
        assertEquals("192.168.3.10", sender["targetAddr"])
        assertEquals(true, sender["sending"])
        assertEquals(true, peers[0]["broadcasting"])
        assertEquals(false, peers[0]["broadcastFailed"])

        @Suppress("UNCHECKED_CAST")
        val telemetry = state["telemetry"] as Map<String, Any>
        assertEquals(true, telemetry["available"])
        assertEquals(120_000L, telemetry["rttUs"])
        assertEquals(4, telemetry["lossPctX100"])
        assertEquals(1L, telemetry["plcCount"])

        @Suppress("UNCHECKED_CAST")
        val discovery = state["discovery"] as Map<String, Any>
        @Suppress("UNCHECKED_CAST")
        val hosts = discovery["hosts"] as List<Map<String, Any>>
        assertEquals("书房电脑", hosts[0]["name"])
        assertEquals(true, hosts[0]["compatible"])

        @Suppress("UNCHECKED_CAST")
        val update = state["update"] as Map<String, Any>
        assertEquals("available", update["state"])
        assertEquals("1.0.3", update["version"])

        // 全局设置对象/字段已移除：策略只挂在每个 peer 上。
        assertFalse(state.containsKey("settings"))
        assertFalse(state.containsKey("jitterPriority"))
        // AudioTrack 性能模式仍是只读状态字段（不是开关）。
        assertEquals(true, service["lowLatency"])
    }

    @Test
    fun stateSnapshotUsesHonestSentinelsWhenDataIsMissingAndContainsNoNulls() {
        val envelope = NshHostProtocol.okState(
            inputs(PlaybackUiState()).copy(
                telemetry = null,
                discovery = LanDiscoveryState(),
                hostNotice = NshHostProtocol.HostNotice("mic_permission_denied"),
            ),
        )
        @Suppress("UNCHECKED_CAST")
        val state = envelope["state"] as Map<String, Any>

        @Suppress("UNCHECKED_CAST")
        val service = state["service"] as Map<String, Any>
        assertEquals(false, service["running"])
        assertEquals("", service["lastError"])

        @Suppress("UNCHECKED_CAST")
        val capture = state["capture"] as Map<String, Any>
        assertEquals("off", capture["selection"])
        assertEquals("Idle", capture["state"])

        @Suppress("UNCHECKED_CAST")
        val telemetry = state["telemetry"] as Map<String, Any>
        assertEquals(false, telemetry["available"])
        assertFalse(telemetry.containsKey("rttUs"))

        @Suppress("UNCHECKED_CAST")
        val notice = state["hostNotice"] as Map<String, Any>
        assertEquals("mic_permission_denied", notice["code"])

        assertTrue(noNulls(envelope))
    }

    @Test
    fun androidPreferencesAndSenderCommands() {
        fun parse(cmd: String, vararg args: Pair<String, Any>) =
            NshHostProtocol.parseCommand(mapOf("cmd" to cmd, *args))
        val rename = parse("settings.setDeviceName", "name" to "  卧室  ") as NshHostProtocol.CommandParse.Valid
        assertEquals("卧室", rename.args["name"])
        for (invalid in listOf(" ", "a".repeat(25), "a\nb")) {
            assertTrue(parse("settings.setDeviceName", "name" to invalid) is NshHostProtocol.CommandParse.Invalid)
        }
        assertTrue(parse("history.clear") is NshHostProtocol.CommandParse.Valid)
        assertTrue(parse("sender.toggleMute") is NshHostProtocol.CommandParse.Valid)
        assertTrue(parse("sender.startSend") is NshHostProtocol.CommandParse.Invalid)
        assertTrue(parse("sender.stopSend") is NshHostProtocol.CommandParse.Invalid)
        for (role in listOf("send", "receive")) {
            val selected = parse("role.select", "role" to role) as NshHostProtocol.CommandParse.Valid
            assertEquals(role, selected.args["role"])
        }
        assertTrue(parse("role.select", "role" to "both") is NshHostProtocol.CommandParse.Invalid)
        assertTrue(parse("sender.connect", "addr" to "a", "receive" to false) is NshHostProtocol.CommandParse.Invalid)
        assertTrue(parse("sender.connect", "addr" to "a", "receive" to 1) is NshHostProtocol.CommandParse.Invalid)
        val request = parse("sender.connect", "addr" to "a", "receive" to true) as NshHostProtocol.CommandParse.Valid
        assertEquals(true, request.args["receive"])
        val history = (1..6).fold(emptyList<RecentHost>()) { list, i ->
            recentHostsAfterConnect(list, RecentHost("PC$i", "PC", "10.0.0.$i", i.toLong()))
        }
        assertEquals(listOf("PC6", "PC5", "PC4", "PC3", "PC2"), history.map { it.id })
        val next = recentHostsAfterConnect(history, RecentHost("pc3", "PC", "10.0.0.9:58301", 7L))
        assertEquals(listOf("pc3", "PC6", "PC5", "PC4", "PC2"), next.map { it.id })
        val replaced = recentHostsAfterConnect(next, RecentHost("", "PC", "10.0.0.4:58290", 8L))
        assertFalse(replaced.any { it.id == "PC4" })
        val state = NshHostProtocol.buildStateMap(inputs().copy(deviceName = "卧室", history = next))
        assertEquals("卧室", (state["host"] as Map<*, *>)["deviceName"])
        assertEquals(7L, ((state["history"] as List<*>).first() as Map<*, *>)["lastConnectedAt"])
    }

    private fun noNulls(value: Any?): Boolean = when (value) {
        null -> false
        is Map<*, *> -> value.values.all(::noNulls)
        is List<*> -> value.all(::noNulls)
        is Double, is Float -> false
        else -> true
    }
}
