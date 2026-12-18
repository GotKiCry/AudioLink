package com.gotkicry.audiolink.service

import android.content.Context

/**
 * 单个已连接对端（按完整证书指纹）的通道抖动策略记录。
 *
 * 与内核 `PeerView.jitter_max_ms / jitter_policy_rev / jitter_policy_origin` 同口径：
 * 内核是当前会话的真值，本对象只负责在 SharedPreferences 里跨重连/重启保存。
 */
data class PeerJitterPolicyRecord(
    val jitterMaxMs: Int,
    val rev: Long,
    val originHex: String,
) {
    val priority: JitterPriority get() = JitterPriority.fromJitterMaxMs(jitterMaxMs)
}

/**
 * 按对端持久化通道抖动策略（SharedPreferences 文件 `audiolink_power`，键
 * `jitter_peer_policy.<完整指纹>`，值为 `"<maxMs>:<rev>:<originHex>"`）。
 *
 * 旧的全局设置（`jitter_priority` / `low_latency`）随全局入口移除直接忽略：本对象
 * 只读写新前缀键，从不读取旧键，也不做迁移。损坏/越界条目读出 `null`（回落默认延迟优先）。
 */
object PeerJitterPolicyPreference {

    /** 与 [PowerWhitelistProbe] 共用同一份服务层偏好文件。 */
    const val PREFS_NAME = "audiolink_power"

    /** 按对端分键的前缀；旧全局 `jitter_priority` 键不在该前缀下。 */
    const val KEY_PREFIX = "jitter_peer_policy."

    const val MIN_JITTER_MAX_MS = 60
    const val MAX_JITTER_MAX_MS = 500
    const val MAX_ORIGIN_HEX_LENGTH = 64

    fun key(peerIdHex: String): String = KEY_PREFIX + peerIdHex.trim().lowercase()

    fun encode(record: PeerJitterPolicyRecord): String =
        "${record.jitterMaxMs}:${record.rev}:${record.originHex}"

    /** 纯解码：只接受合法范围的上限、非负修订号与空/hex 来源串。 */
    fun decodeStored(raw: Any?): PeerJitterPolicyRecord? {
        if (raw !is String) return null
        val parts = raw.split(':', limit = 3)
        if (parts.size != 3) return null
        val jitterMaxMs = parts[0].toIntOrNull() ?: return null
        if (jitterMaxMs !in MIN_JITTER_MAX_MS..MAX_JITTER_MAX_MS) return null
        val rev = parts[1].toLongOrNull() ?: return null
        if (rev < 0L) return null
        val origin = parts[2]
        if (origin.length > MAX_ORIGIN_HEX_LENGTH) return null
        if (origin.any { !it.isDigit() && it.lowercaseChar() !in 'a'..'f' }) return null
        return PeerJitterPolicyRecord(jitterMaxMs = jitterMaxMs, rev = rev, originHex = origin)
    }

    /** 读取某对端的已保存记录；缺失/损坏/旧全局键一律返回 `null`。 */
    fun read(context: Context, peerIdHex: String): PeerJitterPolicyRecord? = runCatching {
        val prefs = preferences(context)
        decodeStored(prefs.all[key(peerIdHex)])
    }.getOrNull()

    fun write(context: Context, peerIdHex: String, record: PeerJitterPolicyRecord) {
        runCatching {
            val normalized = record.copy(
                jitterMaxMs = record.jitterMaxMs.coerceIn(MIN_JITTER_MAX_MS, MAX_JITTER_MAX_MS),
                rev = record.rev.coerceAtLeast(0L),
                originHex = record.originHex.trim().lowercase(),
            )
            preferences(context).edit().putString(key(peerIdHex), encode(normalized)).apply()
        }
    }

    private fun preferences(context: Context) =
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
}
