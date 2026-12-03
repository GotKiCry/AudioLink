package com.gotkicry.audiolink.audio

/** 小队列也必须达到 AudioTrack 的起播门槛；停滞后允许重新灌到该门槛。 */
class PlaybackStartGate {
    enum class Action { NORMAL, PRIME, REBUILD }

    private var lastConsumed = 0L
    private var lastAdvanceNanos = Long.MIN_VALUE
    private var stalledSinceNanos = Long.MIN_VALUE
    private var priming = true

    fun observe(
        consumedFrames: Long,
        queuedFrames: Long,
        thresholdFrames: Int,
        nowNanos: Long,
        producerActive: Boolean,
    ): Action {
        val advanced = consumedFrames != lastConsumed
        if (lastAdvanceNanos == Long.MIN_VALUE || advanced) {
            lastAdvanceNanos = nowNanos
            if (consumedFrames > lastConsumed) priming = false
            lastConsumed = consumedFrames
        } else if (nowNanos - lastAdvanceNanos >= 100_000_000L) {
            priming = true
        }

        // 即使水位已满、门控不再调用 write，也要检测 FR-28 的设备停摆。
        if (!producerActive || queuedFrames <= 0) {
            stalledSinceNanos = Long.MIN_VALUE
        } else if (advanced || stalledSinceNanos == Long.MIN_VALUE) {
            stalledSinceNanos = nowNanos
        } else if (nowNanos - stalledSinceNanos >= 2_000_000_000L) {
            return Action.REBUILD
        }
        return if (priming && queuedFrames < thresholdFrames.coerceAtLeast(1)) Action.PRIME else Action.NORMAL
    }
}
