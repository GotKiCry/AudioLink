package com.gotkicry.audiolink.shell

import com.gotkicry.audiolink.capture.CaptureSourceKind
import com.gotkicry.audiolink.capture.CaptureState
import com.gotkicry.audiolink.service.JitterPriority
import com.gotkicry.audiolink.service.LanDiscoveryState
import com.gotkicry.audiolink.service.PlaybackUiState
import com.gotkicry.audiolink.service.RecentHost
import kotlin.math.roundToInt

/**
 * M2：NSH TSX 壳 ↔ Android Kotlin 宿主的版本化私有通道协议（**不是** ALP/2 线协议）。
 *
 * 通道约定（对应 `nsh/AndroidApp.tsx` 的 `src/host.ts`）：
 * - 两个 host 函数名：`audiolink.v1.state`（拉全量状态快照）与 `audiolink.v1.command`
 *   （离散命令）；`nsh.json` 只授予 `audiolink.*`，不放开其它 host 函数。
 * - 每个请求和响应信封带 `api: 4`。通道名称固定，版本不一致时返回 E_API_VERSION。
 *   TSX 侧对 api 不匹配、`ETIMEDOUT`、`ERR_FEATURE_UNAVAILABLE_ON_PLATFORM` 与宿主错误码做显式分档。
 * - 所有值只用 String / Boolean / Int / Long / List / Map（**没有 null、没有 Double**），
 *   避免 JNI JSON 桥因空值或数值类型产生歧义；可选值用空串 / -1 / 0 哨兵并在此注明。
 *
 * 为什么把映射与解析放在纯 Kotlin 对象里：JVM 单测无需 Android/FFI 就能钉住协议版本、
 * 参数校验、字段形状与「响应里永不出现 null」的纪律；[NshHostBridge] 只负责线程/权限/调用。
 */
object NshHostProtocol {

    /** 通道协议版本；任何破坏性字段变化都要 +1 并同步更新 `nsh/src/host.ts`。 */
    const val API_VERSION = 4

    const val METHOD_STATE = "audiolink.v1.state"
    const val METHOD_COMMAND = "audiolink.v1.command"

    const val CMD_SERVICE_START = "service.start"
    const val CMD_SERVICE_STOP = "service.stop"
    const val CMD_SELECT_ROLE = "role.select"
    const val CMD_SENDER_CONNECT = "sender.connect"
    const val CMD_SENDER_MUTE = "sender.toggleMute"
    const val CMD_HISTORY_CLEAR = "history.clear"
    const val CMD_DEVICE_NAME = "settings.setDeviceName"
    const val CMD_CAPTURE_SELECT = "capture.select"
    const val CMD_PEER_DISCONNECT = "peer.disconnect"
    const val CMD_PEER_SET_GAIN = "peer.setGain"
    const val CMD_PEER_TOGGLE_MUTE = "peer.toggleMute"
    const val CMD_SETTINGS_SET_PEER_JITTER_PRIORITY = "settings.setPeerJitterPriority"
    const val CMD_UPDATE_CHECK = "update.check"
    const val CMD_UPDATE_DOWNLOAD = "update.download"
    const val CMD_UPDATE_INSTALL = "update.install"
    const val CMD_DISCOVERY_REFRESH = "discovery.refresh"

    /** 本地静音/增益上限（与 AudioLinkService 的慢路径 clamp 同值；协议层先拒绝越界）。 */
    const val LOCAL_GAIN_MAX_PERMILLE = 2000

    data class HostNotice(val code: String, val message: String = "")

    data class UpdateSnapshot(
        val state: String,
        val currentVersion: String,
        val version: String = "",
        val percent: Int = -1,
        val message: String = "",
        val notes: String = "",
        val publishedAt: String = "",
    )

    data class TelemetrySnapshot(
        val peers: Int = 0,
        val streamId: Long = 0,
        val rttUs: Long = 0,
        val jitterUs: Long = 0,
        val jitterP95Us: Long = 0,
        val lossPctX100: Int = 0,
        val bitrateBps: Long = 0,
        val frameMs: Int = 0,
        val channels: Int = 0,
        val bufferLevelUs: Long = 0,
        val underruns: Long = 0,
        val plcCount: Long = 0,
        val lateDrops: Long = 0,
        val e2eLatencyUs: Long = 0,
    )

    data class StateInputs(
        val appVersion: String,
        val debug: Boolean,
        val state: PlaybackUiState,
        val telemetry: TelemetrySnapshot?,
        val discovery: LanDiscoveryState,
        val update: UpdateSnapshot,
        val hostNotice: HostNotice?,
        val shell: String = "nsh",
        val history: List<RecentHost> = emptyList(),
        val deviceName: String = state.engineName,
        val loopbackSupported: Boolean = true,
    )

    sealed interface CommandParse {
        data class Valid(val name: String, val args: Map<*, *>) : CommandParse
        data class Invalid(val code: String, val message: String) : CommandParse
    }

    /**
     * 校验请求信封里的 `api`。合法返回 `null`，否则返回给 TSX 的错误说明。
     *
     * 缺失 `api` 也拒绝：TSX 永远带上它，缺失说明调用方不是本版本客户端。
     */
    fun validateRequest(data: Any?): String? {
        val map = data as? Map<*, *> ?: return "request must be an object with api=$API_VERSION"
        val api = (map["api"] as? Number)?.toInt()
        if (api != API_VERSION) {
            return "unsupported bridge api: ${map["api"] ?: "missing"} (expected $API_VERSION)"
        }
        return null
    }

    // ---- envelope -----------------------------------------------------------

    fun error(code: String, message: String): Map<String, Any> = linkedMapOf(
        "ok" to false,
        "api" to API_VERSION,
        "error" to linkedMapOf(
            "code" to code,
            "message" to message,
        ),
    )

    fun okCommand(command: String, message: String = ""): Map<String, Any> = linkedMapOf(
        "ok" to true,
        "api" to API_VERSION,
        "result" to linkedMapOf(
            "accepted" to true,
            "command" to command,
            "message" to message,
        ),
    )

    fun okState(inputs: StateInputs): Map<String, Any> = linkedMapOf(
        "ok" to true,
        "api" to API_VERSION,
        "state" to buildStateMap(inputs),
    )

    // ---- command parsing ----------------------------------------------------

    fun parseCommand(data: Any?): CommandParse {
        val map = data as? Map<*, *>
            ?: return CommandParse.Invalid("E_INVALID_ARGS", "command request must be an object")
        val name = (map["cmd"] as? String)?.trim().orEmpty()
        if (name.isEmpty()) {
            return CommandParse.Invalid("E_INVALID_ARGS", "missing cmd")
        }
        fun nonEmpty(nameKey: String): String? =
            (map[nameKey] as? String)?.trim()?.takeIf { it.isNotEmpty() }

        return when (name) {
            CMD_SERVICE_START,
            CMD_SERVICE_STOP,
            CMD_SENDER_MUTE,
            CMD_HISTORY_CLEAR,
            CMD_UPDATE_CHECK,
            CMD_UPDATE_DOWNLOAD,
            CMD_UPDATE_INSTALL,
            CMD_DISCOVERY_REFRESH,
            -> CommandParse.Valid(name, map)

            CMD_SELECT_ROLE -> {
                val role = map["role"]
                if (role != "send" && role != "receive") {
                    return CommandParse.Invalid("E_INVALID_ARGS", "role must be send or receive")
                }
                CommandParse.Valid(name, mapOf("role" to role))
            }

            CMD_SENDER_CONNECT -> {
                val addr = nonEmpty("addr")
                    ?: return CommandParse.Invalid("E_INVALID_ARGS", "sender.connect requires a non-empty addr")
                if ("receive" in map && map["receive"] != true) {
                    return CommandParse.Invalid("E_INVALID_ARGS", "only a receiver can connect")
                }
                CommandParse.Valid(name, mapOf("addr" to addr, "receive" to true))
            }

            CMD_DEVICE_NAME -> {
                val value = nonEmpty("name")
                    ?: return CommandParse.Invalid("E_INVALID_ARGS", "device name is empty")
                if (value.codePointCount(0, value.length) > 24 || value.any { it.isISOControl() }) {
                    return CommandParse.Invalid("E_INVALID_ARGS", "invalid device name")
                }
                CommandParse.Valid(name, mapOf("name" to value))
            }

            CMD_CAPTURE_SELECT -> {
                val source = (map["source"] as? String)?.trim().orEmpty()
                if (source !in CAPTURE_SOURCES) {
                    return CommandParse.Invalid(
                        "E_INVALID_ARGS",
                        "capture.select source must be one of ${CAPTURE_SOURCES.joinToString("/")}",
                    )
                }
                CommandParse.Valid(name, mapOf("source" to source))
            }

            CMD_PEER_DISCONNECT, CMD_PEER_TOGGLE_MUTE -> {
                val peerId = nonEmpty("peerIdHex")
                    ?: return CommandParse.Invalid("E_INVALID_ARGS", "$name requires peerIdHex")
                CommandParse.Valid(name, mapOf("peerIdHex" to peerId))
            }

            CMD_PEER_SET_GAIN -> {
                val peerId = nonEmpty("peerIdHex")
                    ?: return CommandParse.Invalid("E_INVALID_ARGS", "peer.setGain requires peerIdHex")
                val rawGain = map["gainPermille"] as? Number
                    ?: return CommandParse.Invalid("E_INVALID_ARGS", "peer.setGain requires gainPermille")
                val gain = rawGain.toDouble()
                if (gain != gain.toLong().toDouble() || gain < 0 || gain > LOCAL_GAIN_MAX_PERMILLE) {
                    return CommandParse.Invalid(
                        "E_INVALID_ARGS",
                        "gainPermille must be an integer in 0..$LOCAL_GAIN_MAX_PERMILLE",
                    )
                }
                CommandParse.Valid(
                    name,
                    mapOf("peerIdHex" to peerId, "gainPermille" to gain.toInt()),
                )
            }

            CMD_SETTINGS_SET_PEER_JITTER_PRIORITY -> {
                val peerId = nonEmpty("peerIdHex")
                    ?: return CommandParse.Invalid(
                        "E_INVALID_ARGS",
                        "$name requires peerIdHex",
                    )
                val priority = (map["priority"] as? String)?.trim().orEmpty()
                if (priority !in JITTER_PRIORITIES) {
                    return CommandParse.Invalid(
                        "E_INVALID_ARGS",
                        "$name priority must be one of ${JITTER_PRIORITIES.joinToString("/")}",
                    )
                }
                CommandParse.Valid(name, mapOf("peerIdHex" to peerId, "priority" to priority))
            }

            else -> CommandParse.Invalid("E_UNKNOWN_CMD", "unknown command: $name")
        }
    }

    private val CAPTURE_SOURCES = setOf("off", "microphone", "systemLoopback")
    private val JITTER_PRIORITIES = setOf("latency", "stability")

    // ---- state snapshot -----------------------------------------------------

    fun buildStateMap(inputs: StateInputs): Map<String, Any> {
        val s = inputs.state
        val telemetry = inputs.telemetry
        return linkedMapOf(
            "api" to API_VERSION,
            "host" to linkedMapOf(
                "platform" to "android",
                "versionName" to inputs.appVersion,
                "debug" to inputs.debug,
                "shell" to inputs.shell,
                "deviceName" to inputs.deviceName,
            ),
            "history" to inputs.history.map {
                mapOf("id" to it.id, "name" to it.name, "addr" to it.addr, "lastConnectedAt" to it.lastConnectedAt)
            },
            "service" to linkedMapOf(
                "running" to s.serviceRunning,
                "sendMode" to s.sendMode,
                "playing" to s.playing,
                "lowLatency" to s.lowLatency,
                "performanceMode" to s.performanceMode,
                "sampleRate" to s.sampleRate,
                "channelCount" to s.channelCount,
                "requestedBufferFrames" to s.requestedBufferFrames,
                "actualBufferFrames" to s.actualBufferFrames,
                "trackUnderruns" to s.trackUnderruns,
                "sourceUnderruns" to s.sourceUnderruns,
                "framesWritten" to s.framesWritten,
                "silenceFrames" to s.silenceFrames,
                "framesDropped" to s.framesDropped,
                "writeErrors" to s.writeErrors,
                "lastWriteError" to s.lastWriteError,
                "ringBufferedFrames" to s.ringBufferedFrames,
                "ringCapacityFrames" to s.ringCapacityFrames,
                "ringUnderruns" to s.ringUnderruns,
                "ringOverflowFrames" to s.ringOverflowFrames,
                "queuedFrames" to s.queuedFrames,
                "queueTargetFrames" to s.queueTargetFrames,
                "bufferCapacityFrames" to s.bufferCapacityFrames,
                "lastError" to (s.lastError ?: ""),
            ),
            "engine" to linkedMapOf(
                "running" to s.engineRunning,
                "name" to s.engineName,
                "idShort" to s.engineIdShort,
                "addr" to s.engineAddr,
                "canReceive" to s.engineCanReceive,
                "canSend" to s.engineCanSend,
                "error" to (s.engineError ?: ""),
            ),
            "peers" to s.peers.map { peer ->
                linkedMapOf(
                    "idHex" to peer.idHex,
                    "idShort" to peer.idShort,
                    "name" to peer.name,
                    "addr" to peer.addr,
                    "state" to peer.state,
                    "stateLabel" to peer.stateLabel,
                    "streaming" to peer.state.equals("streaming", ignoreCase = true),
                    "broadcasting" to peer.broadcasting,
                    "broadcastFailed" to peer.broadcastFailed,
                    "e2eLatencyUs" to peer.e2eLatencyUs,
                    "bitrateBps" to peer.bitrateBps,
                    "lossPctX100" to (peer.lossPct * 100).roundToInt(),
                    "rttUs" to peer.rttUs,
                    "bufferLevelUs" to peer.bufferLevelUs,
                    "jitterP95Us" to peer.jitterP95Us,
                    "plcCount" to peer.plcCount,
                    "lateDrops" to peer.lateDrops,
                    "localGainPermille" to (peer.localGain?.toInt() ?: -1),
                    "negotiatedFrameMs" to (peer.negotiatedFrameMs ?: 0),
                    "jitterMaxMs" to peer.jitterMaxMs,
                    "jitterPriority" to JitterPriority.fromJitterMaxMs(peer.jitterMaxMs).wire,
                )
            },
            "peersNote" to (s.peersNote ?: ""),
            "capture" to linkedMapOf(
                "selection" to captureSelectionWire(s.captureSelection),
                "loopbackSupported" to inputs.loopbackSupported,
                "projectionDenied" to s.projectionDenied,
                "state" to s.captureState.name,
                "attempts" to s.captureAttempts,
                "note" to (s.captureNote ?: ""),
                "ringOverflowFrames" to s.captureRingOverflowFrames,
                "ringAvailableFrames" to s.captureRingAvailableFrames,
            ),
            "sender" to linkedMapOf(
                "targetAddr" to s.sender.targetAddr,
                "connecting" to s.sender.connecting,
                "sending" to s.sender.sending,
                "muted" to s.sender.muted,
                "receiveRequest" to s.sender.receiveRequest,
                "connectFailure" to s.sender.connectFailure,
                "error" to (s.sender.error ?: ""),
            ),
            "telemetry" to if (telemetry == null) {
                linkedMapOf("available" to false)
            } else {
                linkedMapOf(
                    "available" to true,
                    "peers" to telemetry.peers,
                    "streamId" to telemetry.streamId,
                    "rttUs" to telemetry.rttUs,
                    "jitterUs" to telemetry.jitterUs,
                    "jitterP95Us" to telemetry.jitterP95Us,
                    "lossPctX100" to telemetry.lossPctX100,
                    "bitrateBps" to telemetry.bitrateBps,
                    "frameMs" to telemetry.frameMs,
                    "channels" to telemetry.channels,
                    "bufferLevelUs" to telemetry.bufferLevelUs,
                    "underruns" to telemetry.underruns,
                    "plcCount" to telemetry.plcCount,
                    "lateDrops" to telemetry.lateDrops,
                    "e2eLatencyUs" to telemetry.e2eLatencyUs,
                )
            },
            "discovery" to linkedMapOf(
                "hosts" to inputs.discovery.hosts.map { host ->
                    linkedMapOf(
                        "id" to host.id,
                        "name" to host.name,
                        "addr" to host.addr,
                        "compatible" to host.compatible,
                    )
                },
                "failed" to inputs.discovery.failed,
                "scanning" to inputs.discovery.scanning,
            ),
            "update" to linkedMapOf(
                "state" to inputs.update.state,
                "currentVersion" to inputs.update.currentVersion,
                "version" to inputs.update.version,
                "percent" to inputs.update.percent,
                "message" to inputs.update.message,
                "notes" to inputs.update.notes,
                "publishedAt" to inputs.update.publishedAt,
            ),
            "hostNotice" to linkedMapOf(
                "code" to (inputs.hostNotice?.code ?: ""),
                "message" to (inputs.hostNotice?.message ?: ""),
            ),
        )
    }

    /** 采集源枚举名 → TSX 侧的 wire 名（`null` = 关闭用 `"off"`）。 */
    fun captureSelectionWire(kind: CaptureSourceKind?): String = when (kind) {
        null -> "off"
        CaptureSourceKind.Microphone -> "microphone"
        CaptureSourceKind.SystemLoopback -> "systemLoopback"
    }

    /** 测试与调用方用：把 capture 状态名映射回枚举（未知 = null）。 */
    fun captureStateOf(name: String): CaptureState? =
        CaptureState.entries.firstOrNull { it.name == name }
}
