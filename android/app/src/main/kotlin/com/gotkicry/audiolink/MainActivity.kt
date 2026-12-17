package com.gotkicry.audiolink

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Color
import android.os.Build
import android.os.Bundle
import android.util.Log
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import com.gotkicry.audiolink.shell.NshHostBridge
import com.gotkicry.audiolink.shell.NshHostProtocol
import com.longbridge.nsh.NshView

/**
 * Android 唯一入口 Activity：始终加载嵌入的 NSH 界面（`NshView` + `assets/nsh/bundle.nshc`）。
 *
 * 2026-12-17：旧 Compose UI 与 `ShellPreference` 回退/切换机制已删除（见 docs/86）。
 * 界面本体只在 `nsh/AndroidApp.tsx`；它经 host v1 通道读写现有 [AudioLinkService]、
 * 权限/MediaProjection 流程与自更新，不在 TSX 另起第二套引擎。
 *
 * 权限入口由 Activity 级 launcher 承接：host 命令回调来自 [NshHostBridge]，
 * 不是 Composable 作用域。通知权限被拒不阻止前台服务启动；麦克风权限拿到后才切源；
 * 系统内录严格按「先登记采集源并补 mediaProjection FGS 类型位，再拉起系统授权页」的顺序。
 */
class MainActivity : ComponentActivity() {

    private var nshView: NshView? = null
    private var nshBridge: NshHostBridge? = null

    private val notificationPermissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { _: Boolean -> }

    private var recordAudioPending: ((Boolean) -> Unit)? = null
    private val recordAudioPermissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted: Boolean ->
        val pending = recordAudioPending
        recordAudioPending = null
        pending?.invoke(granted)
    }

    /** host 通道命令用：Android 13+ 未授权时请求通知权限（拒绝不阻止前台服务）。 */
    fun requestNotificationPermissionIfNeeded() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) !=
            PackageManager.PERMISSION_GRANTED
        ) {
            notificationPermissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }

    /** host 通道命令用：麦克风权限拿到后才让调用方切源（拒绝时保持原发送源）。 */
    fun requestRecordAudioPermission(onResult: (Boolean) -> Unit) {
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) ==
            PackageManager.PERMISSION_GRANTED
        ) {
            onResult(true)
            return
        }
        recordAudioPending = onResult
        recordAudioPermissionLauncher.launch(Manifest.permission.RECORD_AUDIO)
    }

    /** NSH 壳跟随系统深浅（不再有 App 内主题偏好/经典界面分支）。 */
    private fun isSystemDark(): Boolean =
        (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
            Configuration.UI_MODE_NIGHT_YES

    /**
     * 系统栏：**透明 + 不加 scrim + 图标深浅跟随系统外观**。
     *
     * 为什么不用无参 `enableEdgeToEdge()`（2026-09-18）：
     * 1. 无参调用给导航栏传的是 `SystemBarStyle.auto(DefaultLightScrim, DefaultDarkScrim)`，
     *    两个 scrim 都**不透明为 0**，会在导航栏区域叠一层不属于本设计语言的颜色；这里显式给
     *    `TRANSPARENT`，App 自己画到边，边缘颜色只来自界面本身（配 `res/values/themes.xml`）。
     * 2. 无参调用判断深浅读系统 `uiMode`；现在 NSH 界面与系统栏都跟随系统，不存在 App 内
     *    强制浅/深导致的图标反色问题，但显式传 `dark` 仍保证首帧与 `onConfigurationChanged`
     *    走同一条路径，不依赖 `auto` 的隐式时机。
     */
    private fun applySystemBars(dark: Boolean) {
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.auto(Color.TRANSPARENT, Color.TRANSPARENT) { dark },
            navigationBarStyle = SystemBarStyle.auto(Color.TRANSPARENT, Color.TRANSPARENT) { dark },
        )
    }

    /**
     * Manifest 声明了 `uiMode` 由本 Activity 自己处理（不重建），
     * 所以系统切换深浅时不会走 `onCreate`：系统栏必须在这里重算一次。
     */
    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        applySystemBars(isSystemDark())
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        applySystemBars(isSystemDark())
        startNshShell()
    }

    /**
     * 启动 NSH 嵌入壳。直接 `setContentView(NshView)`：让 NshView 自己接收 window insets
     * （edge-to-edge 下安全区/键盘）、自己处理返回键与原生视图树，不经过 Compose 的 insets
     * 消费或重组生命周期。
     */
    private fun startNshShell() {
        val view = NshView(this)
        nshView = view
        view.setErrorListener { message -> Log.e(TAG, "nsh error: $message") }
        val bridge = NshHostBridge(this, view)
        nshBridge = bridge
        view.setParams(
            mapOf(
                "bridgeApi" to NshHostProtocol.API_VERSION,
                "shell" to "android-host",
            ),
        )
        setContentView(view)
        view.handleNotificationIntent(intent)
        if (!view.loadAssetBundle("nsh")) {
            // 旧 Compose 回退已删除：资源缺失/损坏时只记录真实错误，不写盘/不重建/不伪装成功。
            // 正常构建由 nsh/tools/build-android-bundle.ps1 保证 assets/nsh/bundle.nshc 存在。
            Log.e(TAG, "nsh bundle assets/nsh/bundle.nshc could not be loaded")
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        nshView?.handleNotificationIntent(intent)
    }

    override fun onResume() {
        super.onResume()
        nshBridge?.onResume()
    }

    override fun onPause() {
        nshBridge?.onPause()
        super.onPause()
    }

    @Deprecated("Android 8 需由 Activity 把返回键交给 NshView；Android 9+ NshView 自行拦截")
    override fun onBackPressed() {
        val view = nshView
        if (view != null && view.handleBack()) return
        @Suppress("DEPRECATION")
        super.onBackPressed()
    }

    override fun onDestroy() {
        nshBridge?.close()
        nshBridge = null
        nshView?.destroy()
        nshView = null
        super.onDestroy()
    }

    private companion object {
        const val TAG = "AudioLink"
    }
}
