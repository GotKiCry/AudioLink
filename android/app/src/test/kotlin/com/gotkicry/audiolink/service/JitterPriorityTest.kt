package com.gotkicry.audiolink.service

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** 延迟/稳定优先枚举、旧 `low_latency` 忽略与热重启判定（纯 JVM）。 */
class JitterPriorityTest {

    @Test
    fun defaultIsLatencyPriorityAt120ms() {
        assertEquals(JitterPriority.Latency, JitterPriority.DEFAULT)
        assertEquals("latency", JitterPriority.DEFAULT.wire)
        assertEquals(120, JitterPriority.Latency.jitterMaxMs)
    }

    @Test
    fun stabilityPriorityRaisesCapTo250ms() {
        assertEquals("stability", JitterPriority.Stability.wire)
        assertEquals(250, JitterPriority.Stability.jitterMaxMs)
        assertEquals(JitterPriority.Stability, JitterPriority.fromWire("stability"))
        assertEquals(JitterPriority.Latency, JitterPriority.fromWire("latency"))
    }

    @Test
    fun unknownOrLegacyValuesFallBackToLatencyPriority() {
        assertEquals(JitterPriority.Latency, JitterPriority.fromWire(null))
        assertEquals(JitterPriority.Latency, JitterPriority.fromWire(""))
        assertEquals(JitterPriority.Latency, JitterPriority.fromWire("stable"))
    }

    @Test
    fun oldLowLatencyBooleanPreferenceIsIgnored() {
        // 旧 `low_latency` 存的是布尔值；新键解码器只认字符串，旧值类型/内容都不能影响结果。
        assertEquals(JitterPriority.Latency, JitterPriorityPreference.decodeStored(true))
        assertEquals(JitterPriority.Latency, JitterPriorityPreference.decodeStored(false))
        assertEquals(JitterPriority.Latency, JitterPriorityPreference.decodeStored(null))
        assertEquals(JitterPriority.Latency, JitterPriorityPreference.decodeStored("legacy"))
        assertEquals(
            JitterPriority.Stability,
            JitterPriorityPreference.decodeStored("stability"),
        )
        assertEquals(
            "jitter_priority",
            JitterPriorityPreference.KEY_JITTER_PRIORITY,
        )
        assertFalse(JitterPriorityPreference.KEY_JITTER_PRIORITY == "low_latency")
    }

    @Test
    fun hotApplyDecisionMatrix() {
        assertFalse(JitterPriorityHotApply.shouldRestartEngine(valueChanged = false, engineActive = true))
        assertFalse(JitterPriorityHotApply.shouldRestartEngine(valueChanged = false, engineActive = false))
        assertFalse(JitterPriorityHotApply.shouldRestartEngine(valueChanged = true, engineActive = false))
        assertTrue(JitterPriorityHotApply.shouldRestartEngine(valueChanged = true, engineActive = true))
    }
}
