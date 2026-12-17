package com.gotkicry.audiolink.service

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LowLatencyHotApplyTest {
    @Test
    fun unchangedValueNeverRestartsEvenWhileEngineRuns() {
        assertFalse(LowLatencyHotApply.shouldRestartEngine(valueChanged = false, engineActive = true))
        assertFalse(LowLatencyHotApply.shouldRestartEngine(valueChanged = false, engineActive = false))
    }

    @Test
    fun changedValueRestartsOnlyWhenEngineIsActive() {
        assertTrue(LowLatencyHotApply.shouldRestartEngine(valueChanged = true, engineActive = true))
        assertFalse(LowLatencyHotApply.shouldRestartEngine(valueChanged = true, engineActive = false))
    }
}
