package com.gotkicry.audiolink.service

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Test

/** 延迟/稳定优先枚举与按对端持久化编码（纯 JVM，旧全局偏好键被忽略）。 */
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
        assertEquals(JitterPriority.Stability, JitterPriority.fromJitterMaxMs(250))
        assertEquals(JitterPriority.Latency, JitterPriority.fromJitterMaxMs(120))
    }

    @Test
    fun unknownOrLegacyValuesFallBackToLatencyPriority() {
        assertEquals(JitterPriority.Latency, JitterPriority.fromWire(null))
        assertEquals(JitterPriority.Latency, JitterPriority.fromWire(""))
        assertEquals(JitterPriority.Latency, JitterPriority.fromWire("stable"))
    }

    @Test
    fun perPeerPolicyPreferenceEncodesAndDecodesStrictly() {
        val record = PeerJitterPolicyRecord(
            jitterMaxMs = 250,
            rev = 3L,
            originHex = "aabbccdd",
        )
        val encoded = PeerJitterPolicyPreference.encode(record)
        assertEquals("250:3:aabbccdd", encoded)
        assertEquals(record, PeerJitterPolicyPreference.decodeStored(encoded))
        assertEquals(JitterPriority.Stability, record.priority)
        assertEquals(
            "jitter_peer_policy.",
            PeerJitterPolicyPreference.KEY_PREFIX,
        )
        assertFalse(PeerJitterPolicyPreference.key("AABB") == "jitter_priority")
        // 旧全局键与旧 `low_latency` 布尔值都不在新前缀下：类型/内容不会被当作策略解码。
        assertNull(PeerJitterPolicyPreference.decodeStored(true))
        assertNull(PeerJitterPolicyPreference.decodeStored(false))
        assertNull(PeerJitterPolicyPreference.decodeStored(null))
        assertNull(PeerJitterPolicyPreference.decodeStored("stability"))
        assertNull(PeerJitterPolicyPreference.decodeStored("legacy"))
    }

    @Test
    fun perPeerPolicyPreferenceRejectsCorruptOrOutOfRangeRecords() {
        assertNull(PeerJitterPolicyPreference.decodeStored(""))
        assertNull(PeerJitterPolicyPreference.decodeStored("250:1"))
        assertNull(PeerJitterPolicyPreference.decodeStored("250:x:aa"))
        assertNull(PeerJitterPolicyPreference.decodeStored("59:1:"))
        assertNull(PeerJitterPolicyPreference.decodeStored("501:1:"))
        assertNull(PeerJitterPolicyPreference.decodeStored("250:-1:"))
        assertNull(PeerJitterPolicyPreference.decodeStored("250:1:zz"))
        // 空来源（默认记录）与合法 64 hex 来源都可解码。
        assertEquals(
            PeerJitterPolicyRecord(120, 0L, ""),
            PeerJitterPolicyPreference.decodeStored("120:0:"),
        )
        val origin = "a".repeat(64)
        assertEquals(
            PeerJitterPolicyRecord(250, 9L, origin),
            PeerJitterPolicyPreference.decodeStored("250:9:$origin"),
        )
    }
}
