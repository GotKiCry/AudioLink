package com.gotkicry.audiolink.shell

import android.content.Intent
import android.os.Build
import android.util.Log
import com.gotkicry.audiolink.BuildConfig
import com.gotkicry.audiolink.MainActivity
import com.gotkicry.audiolink.capture.CaptureSourceKind
import com.gotkicry.audiolink.capture.MediaProjectionRequestActivity
import com.gotkicry.audiolink.core.TelemetryView
import com.gotkicry.audiolink.core.telemetry as ffiTelemetry
import com.gotkicry.audiolink.service.AudioLinkService
import com.gotkicry.audiolink.service.DevicePreferences
import com.gotkicry.audiolink.service.SYSTEM_LOOPBACK_MIN_SDK
import com.gotkicry.audiolink.service.JitterPriority
import com.gotkicry.audiolink.service.LanDiscoveryState
import com.gotkicry.audiolink.service.discoverLanHosts
import com.gotkicry.audiolink.update.UpdateController
import com.gotkicry.audiolink.update.UpdateState
import com.longbridge.nsh.NshHostReply
import com.longbridge.nsh.NshView
import kotlin.math.roundToInt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * M2：Kotlin 宿主侧 `host` 通道实现（`NshView.handle` 的两个版本化函数）。
 *
 * 它**不是**第二套引擎：状态只从现有 [AudioLinkService.state]（含 UniFFI `telemetry()` 的
 * 独立只读缓存）、`LanDiscovery` 协程与 `UpdateController` 读取；每通道抖动策略从 peer
 * 快照读取（持久化由服务层 `PeerJitterPolicyPreference` 负责）；
 * 命令全部转成现有 Service 的 Intent / Activity 权限入口，沿用 [AudioLinkService] 的
 * 四类前台服务、AudioRecord/AudioTrack 低延迟播放、MediaProjection 与自更新链路。
 *
 * 线程模型：`NshView.handle` 的回调在 UI 线程；`NshHostReply.resolve` 允许从任意线程调用。
 * 遥测/发现都在自己的协程里跑，回调只做小对象拼装，绝不在 UI 线程碰 FFI/磁盘。
 */
class NshHostBridge(
    private val activity: MainActivity,
    private val view: NshView,
) {
    private val appContext = activity.applicationContext
    private val preferences = DevicePreferences(appContext)
    private val loopbackSupported = Build.VERSION.SDK_INT >= SYSTEM_LOOPBACK_MIN_SDK
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val updateController = UpdateController(appContext)
    private val discovery = MutableStateFlow(LanDiscoveryState(scanning = false))
    private var discoveryJob: Job? = null
    private var resumed = false

    /** 最近一次 1 s 采样的 FFI 聚合遥测；引擎未运行或调用失败时为 null（TSX 显示诚实空态）。 */
    @Volatile
    private var telemetrySnapshot: NshHostProtocol.TelemetrySnapshot? = null

    /** 最近一次宿主侧动作提示（如麦克风权限被拒）；下一次选源时清除。 */
    @Volatile
    private var hostNotice: NshHostProtocol.HostNotice? = null

    private var closed = false

    init {
        installHandlers()
        // 聚合遥测约 1 Hz 刷新：读取量很小（14 个标量），与 M1 桌面壳的 250 ms 快照同思路，
        // 但避免每个状态请求都在 UI 线程同步调 JNI。
        scope.launch {
            while (isActive && !closed) {
                val running = AudioLinkService.state.value.engineRunning
                telemetrySnapshot = if (running) {
                    withContext(Dispatchers.IO) {
                        runCatching { ffiTelemetry() }.getOrNull()?.toProtocolSnapshot()
                    }
                } else {
                    null
                }
                delay(1_000)
            }
        }
    }

    fun onResume() {
        resumed = true
        startDiscovery()
    }

    fun onPause() {
        resumed = false
        stopDiscovery()
    }

    fun close() {
        closed = true
        stopDiscovery()
        updateController.dispose()
        scope.cancel()
    }

    private fun installHandlers() {
        view.handle(NshHostProtocol.METHOD_STATE) { data, reply ->
            reply.resolve(safeState(data))
        }
        view.handle(NshHostProtocol.METHOD_COMMAND) { data, reply ->
            handleCommand(data, reply)
        }
    }

    private fun safeState(data: Any?): Map<String, Any> {
        return try {
            NshHostProtocol.validateRequest(data)?.let { message ->
                return NshHostProtocol.error("E_API_VERSION", message)
            }
            val discoveryState = discovery.value
            val notice = hostNotice
            val update = updateController.state.value
            NshHostProtocol.okState(
                NshHostProtocol.StateInputs(
                    appVersion = BuildConfig.VERSION_NAME,
                    debug = BuildConfig.DEBUG,
                    state = AudioLinkService.state.value,
                    telemetry = telemetrySnapshot,
                    discovery = discoveryState,
                    update = update.toProtocolSnapshot(updateController.currentVersion),
                    hostNotice = notice,
                    history = preferences.history(),
                    deviceName = preferences.deviceName,
                    loopbackSupported = loopbackSupported,
                    shell = "nsh",
                ),
            )
        } catch (error: Throwable) {
            Log.e(TAG, "state snapshot failed", error)
            NshHostProtocol.error(
                "E_INTERNAL",
                "${error.javaClass.simpleName}: ${error.message ?: "state snapshot failed"}",
            )
        }
    }

    private fun handleCommand(data: Any?, reply: NshHostReply) {
        try {
            NshHostProtocol.validateRequest(data)?.let { message ->
                reply.resolve(NshHostProtocol.error("E_API_VERSION", message))
                return
            }
            when (val parsed = NshHostProtocol.parseCommand(data)) {
                is NshHostProtocol.CommandParse.Invalid -> {
                    reply.resolve(NshHostProtocol.error(parsed.code, parsed.message))
                }

                is NshHostProtocol.CommandParse.Valid -> {
                    reply.resolve(execute(parsed.name, parsed.args))
                }
            }
        } catch (error: Throwable) {
            Log.e(TAG, "command failed", error)
            reply.resolve(
                NshHostProtocol.error(
                    "E_INTERNAL",
                    "${error.javaClass.simpleName}: ${error.message ?: "command failed"}",
                ),
            )
        }
    }

    private fun execute(name: String, args: Map<*, *>): Map<String, Any> {
        return when (name) {
            NshHostProtocol.CMD_SERVICE_START -> {
                activity.requestNotificationPermissionIfNeeded()
                AudioLinkService.start(appContext)
                NshHostProtocol.okCommand(name)
            }

            NshHostProtocol.CMD_SERVICE_STOP -> {
                AudioLinkService.stop(appContext)
                NshHostProtocol.okCommand(name)
            }

            NshHostProtocol.CMD_SELECT_ROLE -> {
                hostNotice = null
                AudioLinkService.selectRole(appContext, send = args["role"] == "send")
                NshHostProtocol.okCommand(name)
            }

            NshHostProtocol.CMD_SENDER_CONNECT -> {
                val addr = args["addr"] as String
                if (AudioLinkService.state.value.sendMode) {
                    NshHostProtocol.error("E_NOT_AVAILABLE", "only a receiver can connect")
                } else if (AudioLinkService.state.value.sender.connecting) {
                    NshHostProtocol.error("E_BUSY", "a connection attempt is already in progress")
                } else {
                    activity.requestNotificationPermissionIfNeeded()
                    AudioLinkService.connect(appContext, addr)
                    NshHostProtocol.okCommand(name)
                }
            }

            NshHostProtocol.CMD_HISTORY_CLEAR -> {
                preferences.clearHistory()
                NshHostProtocol.okCommand(name)
            }

            NshHostProtocol.CMD_DEVICE_NAME -> {
                preferences.rename(args["name"] as String)
                if (AudioLinkService.state.value.engineRunning) AudioLinkService.refreshDeviceName(appContext)
                NshHostProtocol.okCommand(name)
            }

            NshHostProtocol.CMD_SENDER_MUTE -> {
                AudioLinkService.toggleSenderMute(appContext)
                NshHostProtocol.okCommand(name)
            }

            NshHostProtocol.CMD_CAPTURE_SELECT -> {
                if (!AudioLinkService.state.value.sendMode) {
                    return NshHostProtocol.error("E_NOT_AVAILABLE", "choose the send tab first")
                }
                hostNotice = null
                when (args["source"] as String) {
                    "off" -> AudioLinkService.setCaptureSource(appContext, null)

                    "microphone" -> activity.requestRecordAudioPermission { granted ->
                        if (closed || !AudioLinkService.state.value.sendMode) return@requestRecordAudioPermission
                        if (granted) {
                            hostNotice = null
                            AudioLinkService.setCaptureSource(appContext, CaptureSourceKind.Microphone)
                        } else {
                            hostNotice = NshHostProtocol.HostNotice(
                                code = "mic_permission_denied",
                                message = "RECORD_AUDIO permission was denied",
                            )
                        }
                    }

                    "systemLoopback" -> {
                        if (!loopbackSupported) return NshHostProtocol.error("E_NOT_AVAILABLE", "Android 10+")
                        // 严格保持 service 既有内录顺序：先登记用户想要内录并补 mediaProjection
                        // 前台类型位，再进系统授权页；授权回执仍由 MediaProjectionRequestActivity 送回服务。
                        activity.requestRecordAudioPermission { granted ->
                            if (closed || !AudioLinkService.state.value.sendMode) return@requestRecordAudioPermission
                            if (granted) {
                                AudioLinkService.setCaptureSource(appContext, CaptureSourceKind.SystemLoopback)
                                activity.startActivity(Intent(activity, MediaProjectionRequestActivity::class.java))
                            } else {
                                hostNotice = NshHostProtocol.HostNotice(code = "loopback_permission_denied")
                            }
                        }
                    }
                }
                NshHostProtocol.okCommand(name)
            }

            NshHostProtocol.CMD_PEER_DISCONNECT -> {
                AudioLinkService.disconnectPeer(appContext, args["peerIdHex"] as String)
                NshHostProtocol.okCommand(name)
            }

            NshHostProtocol.CMD_PEER_TOGGLE_MUTE -> {
                AudioLinkService.toggleMute(appContext, args["peerIdHex"] as String)
                NshHostProtocol.okCommand(name)
            }

            NshHostProtocol.CMD_PEER_SET_GAIN -> {
                AudioLinkService.setLocalGain(
                    appContext,
                    args["peerIdHex"] as String,
                    args["gainPermille"] as Int,
                )
                NshHostProtocol.okCommand(name)
            }

            NshHostProtocol.CMD_SETTINGS_SET_PEER_JITTER_PRIORITY -> {
                AudioLinkService.setPeerJitterPriority(
                    appContext,
                    args["peerIdHex"] as String,
                    JitterPriority.fromWire(args["priority"] as String),
                )
                NshHostProtocol.okCommand(name)
            }

            NshHostProtocol.CMD_UPDATE_CHECK -> {
                updateController.check()
                NshHostProtocol.okCommand(name)
            }

            NshHostProtocol.CMD_UPDATE_DOWNLOAD -> {
                if (updateController.state.value !is UpdateState.Available) {
                    NshHostProtocol.error("E_NOT_AVAILABLE", "no update is available to download")
                } else {
                    updateController.download()
                    NshHostProtocol.okCommand(name)
                }
            }

            NshHostProtocol.CMD_UPDATE_INSTALL -> {
                val current = updateController.state.value
                if (current !is UpdateState.ReadyToInstall && current !is UpdateState.NeedsPermission) {
                    NshHostProtocol.error("E_NOT_AVAILABLE", "no downloaded update is ready to install")
                } else {
                    updateController.install()
                    NshHostProtocol.okCommand(name)
                }
            }

            NshHostProtocol.CMD_DISCOVERY_REFRESH -> {
                startDiscovery()
                NshHostProtocol.okCommand(name)
            }

            else -> NshHostProtocol.error("E_UNKNOWN_CMD", "unknown command: $name")
        }
    }

    private fun startDiscovery() {
        if (closed || !resumed) return
        val previous = discoveryJob
        previous?.cancel()
        discoveryJob = scope.launch {
            previous?.join()
            AudioLinkService.state.map { it.canBrowse }.distinctUntilChanged().collectLatest { browse ->
                discovery.value = LanDiscoveryState(scanning = browse)
                if (!browse) return@collectLatest
                try {
                    discoverLanHosts(appContext).collect { next -> discovery.value = next }
                } catch (cancelled: kotlinx.coroutines.CancellationException) {
                    throw cancelled
                } catch (error: Throwable) {
                    Log.w(TAG, "LAN discovery failed", error)
                    discovery.value = LanDiscoveryState(failed = true, scanning = false)
                }
            }
        }
    }

    private fun stopDiscovery() {
        discoveryJob?.cancel()
        discoveryJob = null
        discovery.value = LanDiscoveryState(scanning = false)
    }

    private fun TelemetryView.toProtocolSnapshot(): NshHostProtocol.TelemetrySnapshot =
        NshHostProtocol.TelemetrySnapshot(
            peers = peers.toInt(),
            streamId = streamId.toLong(),
            rttUs = rttUs.toLong(),
            jitterUs = jitterUs.toLong(),
            jitterP95Us = jitterP95Us.toLong(),
            lossPctX100 = (lossPct * 100).roundToInt(),
            bitrateBps = bitrateBps.toLong(),
            frameMs = frameMs.toInt(),
            channels = channels.toInt(),
            bufferLevelUs = bufferLevelUs.toLong(),
            underruns = underruns.toLong(),
            plcCount = plcCount.toLong(),
            lateDrops = lateDrops.toLong(),
            e2eLatencyUs = e2eLatencyUs.toLong(),
        )

    private fun UpdateState.toProtocolSnapshot(currentVersion: String): NshHostProtocol.UpdateSnapshot =
        when (this) {
            UpdateState.Idle -> NshHostProtocol.UpdateSnapshot("idle", currentVersion)
            UpdateState.Checking -> NshHostProtocol.UpdateSnapshot("checking", currentVersion)
            is UpdateState.UpToDate -> NshHostProtocol.UpdateSnapshot("upToDate", currentVersion)
            is UpdateState.Available -> NshHostProtocol.UpdateSnapshot(
                state = "available",
                currentVersion = currentVersion,
                version = info.version,
                notes = info.notes,
                publishedAt = info.publishedAt.orEmpty(),
            )

            is UpdateState.Downloading -> NshHostProtocol.UpdateSnapshot(
                state = "downloading",
                currentVersion = currentVersion,
                version = version,
                percent = percent,
            )

            is UpdateState.ReadyToInstall -> NshHostProtocol.UpdateSnapshot(
                state = "ready",
                currentVersion = currentVersion,
                version = version,
            )

            is UpdateState.NeedsPermission -> NshHostProtocol.UpdateSnapshot(
                state = "needsPermission",
                currentVersion = currentVersion,
                version = version,
            )

            is UpdateState.Failed -> NshHostProtocol.UpdateSnapshot(
                state = "failed",
                currentVersion = currentVersion,
                message = message,
            )
        }

    private companion object {
        const val TAG = "AudioLink"
    }
}
