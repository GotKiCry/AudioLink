package com.gotkicry.audiolink.shell

import android.content.Context
import com.gotkicry.audiolink.BuildConfig

/**
 * M2：NSH 嵌入壳 ↔ 旧 Compose 界面的运行时开关。
 *
 * 盘上的值是唯一真相（与 [com.gotkicry.audiolink.ui.theme.ThemePreference] 同一立场：
 * SharedPreferences、无 Flow/协程）；没有值时用 [BuildConfig.NSH_SHELL_DEFAULT] 作为默认
 * （Gradle 属性 `-PnshShellDefault=false` 可构建默认旧界面的包，便于 CI/回归验证）。
 *
 * 为什么不把开关放进 `static` 字段：NSH 设置页写盘后要 `Activity.recreate()`，重建后的
 * Activity 必须从盘上读到同一个值；进程内缓存反而会制造第二份真相。
 */
object ShellPreference {

    const val PREFS_NAME = "audiolink_shell"
    const val KEY_NSH_ENABLED = "nsh_shell_enabled"

    fun isNshEnabled(context: Context): Boolean = runCatching {
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .getBoolean(KEY_NSH_ENABLED, BuildConfig.NSH_SHELL_DEFAULT)
    }.getOrDefault(BuildConfig.NSH_SHELL_DEFAULT)

    fun setNshEnabled(context: Context, enabled: Boolean) {
        runCatching {
            context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
                .edit()
                .putBoolean(KEY_NSH_ENABLED, enabled)
                .apply()
        }
    }
}
