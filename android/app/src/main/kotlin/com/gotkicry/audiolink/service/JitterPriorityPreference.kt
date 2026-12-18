package com.gotkicry.audiolink.service

import android.content.Context

/**
 * 延迟/稳定优先的持久化（SharedPreferences，键 `jitter_priority`）。
 *
 * 旧的低延迟开关持久化（`low_latency`）随开关移除直接忽略：本对象从不读取该键，
 * 也不做迁移 UI。值缺失、损坏或类型不对一律回落到 [JitterPriority.Latency]。
 */
object JitterPriorityPreference {

    /** 与 [PowerWhitelistProbe] 共用同一份服务层偏好文件。 */
    const val PREFS_NAME = "audiolink_power"

    const val KEY_JITTER_PRIORITY = "jitter_priority"

    /** 纯解码：只接受字符串 `"latency"` / `"stability"`，其余（含旧布尔值）回落默认。 */
    fun decodeStored(value: Any?): JitterPriority =
        if (value is String) JitterPriority.fromWire(value) else JitterPriority.DEFAULT

    /**
     * 读取当前偏好。用 `all[KEY]` 而不是 `getString`：存储被手改/旧版本写坏类型时不抛
     * `ClassCastException`，且完全不会触碰旧 `low_latency` 键。
     */
    fun read(context: Context): JitterPriority = runCatching {
        val prefs = preferences(context)
        if (!prefs.contains(KEY_JITTER_PRIORITY)) return@runCatching JitterPriority.DEFAULT
        decodeStored(prefs.all[KEY_JITTER_PRIORITY])
    }.getOrDefault(JitterPriority.DEFAULT)

    fun write(context: Context, priority: JitterPriority) {
        runCatching {
            preferences(context).edit().putString(KEY_JITTER_PRIORITY, priority.wire).apply()
        }
    }

    private fun preferences(context: Context) =
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
}
