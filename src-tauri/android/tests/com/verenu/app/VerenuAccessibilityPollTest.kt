package com.verenu.app

import org.junit.Assert.assertEquals
import org.junit.Test

class VerenuAccessibilityPollTest {
    @Test fun aFailureShowsWhatTheAppReported() {
        val reason = { reported: String? -> VerenuAccessibilityService.failureReason(reported, "No answer") }
        assertEquals("No speech detected", reason("No speech detected"))
        assertEquals("No answer", reason(null))
        assertEquals("No answer", reason(" "))
    }

    @Test fun pollIntervalFollowsTheMostUrgentWork() {
        fun delay(recording: Boolean, muted: Boolean, attached: Boolean, syncMuting: Boolean) =
            VerenuAccessibilityService.nextPollDelayMs(recording, muted, attached, syncMuting)
        assertEquals(VerenuAccessibilityService.POLL_RECORDING_MS, delay(true, true, true, true))
        assertEquals(VerenuAccessibilityService.POLL_VISIBLE_MS, delay(false, true, false, true))
        assertEquals(VerenuAccessibilityService.POLL_MUTING_MS, delay(false, false, false, true))
        assertEquals(VerenuAccessibilityService.POLL_IDLE_MS, delay(false, false, false, false))
    }
}
