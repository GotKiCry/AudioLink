package com.gotkicry.audiolink.service

/**
 * 延迟优先 / 稳定优先：只调整接收端抖动上限（ms），不改变 10 ms 发送帧长。
 *
 * 延迟优先（默认）= 120 ms（现行上限）；稳定优先 = 250 ms（覆盖实测 218 ms 到达停顿峰值并留余量）。
 * 合法上限范围与内核 `EngineConfig.jitter_max_ms`（60..=500）一致。
 */
enum class JitterPriority(val wire: String, val jitterMaxMs: Int) {
    Latency("latency", 120),
    Stability("stability", 250);

    companion object {
        /** 默认：延迟优先（120 ms）。 */
        val DEFAULT: JitterPriority = Latency

        /** 线协议 / 持久化字符串 → 枚举；未知 / 旧值一律回落到默认延迟优先。 */
        fun fromWire(raw: String?): JitterPriority =
            entries.firstOrNull { it.wire == raw } ?: DEFAULT

        /** 内核/对端同步的抖动上限（ms）→ 二选一策略（仅 250 ms 为稳定优先）。 */
        fun fromJitterMaxMs(jitterMaxMs: Int): JitterPriority =
            if (jitterMaxMs == Stability.jitterMaxMs) Stability else Latency
    }
}
