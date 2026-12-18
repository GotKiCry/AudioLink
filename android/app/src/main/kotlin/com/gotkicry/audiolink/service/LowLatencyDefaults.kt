package com.gotkicry.audiolink.service

import com.gotkicry.audiolink.audio.LowLatencyPlayer

/**
 * 低延迟播放档的水位默认值规则（低延迟开关已移除，引擎始终以 10 ms 帧启动）。
 *
 * ## 水位只有一个自动来源：协商帧长
 * 本端作为**接收端**时，流的 Opus 帧长由发送端在 `OPEN_STREAM.codec_prefs` 决定、
 * 本端跟随（结果见 `PeerView.negotiatedFrameMs`）。协商帧长确立（或变化）时重置水位默认值；
 * 同值幂等、断流回到 null 不重置（见 [shouldResetForNegotiatedFrame]）。
 *
 * 初始默认值固定为 10 ms 帧配套的 20 ms 输出目标（[initialQueueTargetFrames]）；
 * 协商到旧对端的 20 ms 帧时跟随到 30 ms 目标（[queueTargetForNegotiatedFrame]）。
 */
object LowLatencyDefaults {

    /** 服务启动 / 尚未协商前的初始水位目标：10 ms 帧配套 20 ms（960 帧）。 */
    fun initialQueueTargetFrames(): Int = LowLatencyPlayer.LOW_LATENCY_QUEUE_TARGET_FRAMES

    /**
     * 协商帧长 → 播放水位默认值（帧）；`null` = 不认识 / 未协商，调用方保持现状。
     *
     * 10 ms 帧配 20 ms 目标：留一块 10 ms 输出余量；
     * 20 ms 帧配 30 ms 目标：沿用标准档水位，刻意不跟着缩成 20 ms（内核不按本端水位发帧，
     * 收窄只会让播放环欠载）。其余值（含 null / 0 / 15 / 30）防御性忽略。
     */
    fun queueTargetForNegotiatedFrame(frameMs: Int?): Int? = when (frameMs) {
        FRAME_MS_LOW_LATENCY -> LowLatencyPlayer.LOW_LATENCY_QUEUE_TARGET_FRAMES
        FRAME_MS_STANDARD -> LowLatencyPlayer.DEFAULT_QUEUE_TARGET_FRAMES
        else -> null
    }

    /**
     * 协商帧长变化时水位是否重置（完整真值表见 `LowLatencyDefaultsTest.resetTruthTableIsPinned`）。
     *
     * 幂等性靠旧值：peers() 每 500 ms 一拍会重复读到同一个协商值，只判「新值合法」会反复重置；
     * 断流回到 null 不重置（断流不是换档）；非法新值不猜也不因值变了而重置。
     */
    fun shouldResetForNegotiatedFrame(previous: Int?, next: Int?): Boolean {
        if (queueTargetForNegotiatedFrame(next) == null) return false
        if (previous == null) return true
        return previous != next
    }

    /** 10 ms 帧（内核 `m1_low_delay_tight()`）。 */
    const val FRAME_MS_LOW_LATENCY = 10

    /** 20 ms 帧（旧对端标准档）。 */
    const val FRAME_MS_STANDARD = 20
}
