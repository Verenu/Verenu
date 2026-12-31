package com.verenu.app

import org.junit.Assert.assertEquals
import org.junit.Test

class VerenuMediaPauseTest {
    private val calls = mutableListOf<String>()
    private var inCall = false
    private var granted = true
    private val media = VerenuMediaPause(
        mayBeInCall = { inCall },
        takeFocus = { calls += "take"; granted },
        giveBackFocus = { calls += "give back" },
    )

    @Test fun borrowsTheFocusOnceAndGivesItBack() {
        media.update(true)
        media.update(true)
        media.update(false)
        media.update(false)
        assertEquals(listOf("take", "give back"), calls)
    }

    @Test fun neverTakesTheFocusFromACall() {
        inCall = true
        media.update(true)
        media.update(false)
        assertEquals(emptyList<String>(), calls)
    }

    @Test fun leavesWhatSomeoneStartsMeanwhileAloneUntilTheNextDictation() {
        media.update(true)
        media.lost()
        media.update(false)
        assertEquals(listOf("take", "give back"), calls)
        media.update(true)
        assertEquals(listOf("take", "give back", "take"), calls)
    }

    @Test fun aRefusalOnlyMutes() {
        granted = false
        media.update(true)
        media.update(false)
        assertEquals(listOf("take"), calls)
    }
}
