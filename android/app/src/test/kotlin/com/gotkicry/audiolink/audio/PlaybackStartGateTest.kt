package com.gotkicry.audiolink.audio

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PlaybackStartGateTest {
    private fun PlaybackStartGate.shouldPrime(head: Long, queued: Long, threshold: Int, now: Long): Boolean =
        observe(head, queued, threshold, now, producerActive = true) == PlaybackStartGate.Action.PRIME

    @Test
    fun fillsLegacyStartThresholdEvenWhenThirtyMsTargetWasReached() {
        val gate = PlaybackStartGate()
        assertTrue(gate.shouldPrime(0, 1440, 3844, 0))
        // 门槛不是 chunk 的整数倍；最后 4 帧也必须写，不能停在 3840。
        assertTrue(gate.shouldPrime(0, 3840, 3844, 1_000_000))
        assertFalse(gate.shouldPrime(0, 3844, 3844, 2_000_000))
        assertFalse(gate.shouldPrime(480, 3364, 3844, 10_000_000))
        assertFalse(gate.shouldPrime(960, 2884, 3844, 20_000_000))
    }

    @Test
    fun stalledPlaybackCanReachRestartThresholdAgain() {
        val gate = PlaybackStartGate()
        assertFalse(gate.shouldPrime(480, 0, 3844, 0))
        assertFalse(gate.shouldPrime(480, 1440, 3844, 99_000_000))
        assertTrue(gate.shouldPrime(480, 1440, 3844, 100_000_000))
        assertFalse(gate.shouldPrime(960, 960, 3844, 110_000_000))
    }

    @Test
    fun modernSmallThresholdDoesNotRequireFillingDeviceCapacity() {
        val gate = PlaybackStartGate()
        assertTrue(gate.shouldPrime(0, 0, 480, 0))
        assertFalse(gate.shouldPrime(0, 480, 480, 1_000_000))
    }

    @Test
    fun stalledHeadWithFullQueueRebuildsAfterTwoSecondsOfPcmSupply() {
        val gate = PlaybackStartGate()
        assertEquals(PlaybackStartGate.Action.NORMAL, gate.observe(480, 1440, 480, 0, true))
        assertEquals(PlaybackStartGate.Action.NORMAL, gate.observe(480, 1440, 480, 1_999_999_999, true))
        assertEquals(PlaybackStartGate.Action.REBUILD, gate.observe(480, 1440, 480, 2_000_000_000, true))
    }

    @Test
    fun inactiveSupplyEmptyQueueAndAdvancingHeadEachRestartTheStallWindow() {
        val gate = PlaybackStartGate()
        fun observe(head: Long, queued: Long, seconds: Long, active: Boolean) =
            gate.observe(head, queued, 480, seconds * 1_000_000_000L, active)

        observe(480, 1440, 0, true)
        assertEquals(PlaybackStartGate.Action.NORMAL, observe(480, 1440, 5, false))
        assertEquals(PlaybackStartGate.Action.NORMAL, observe(480, 1440, 6, true))
        assertEquals(PlaybackStartGate.Action.PRIME, observe(480, 0, 8, true))
        assertEquals(PlaybackStartGate.Action.NORMAL, observe(480, 1440, 9, true))
        assertEquals(PlaybackStartGate.Action.NORMAL, observe(960, 1440, 11, true))
        assertEquals(PlaybackStartGate.Action.NORMAL, observe(960, 1440, 12, true))
        assertEquals(PlaybackStartGate.Action.REBUILD, observe(960, 1440, 13, true))
    }
}
