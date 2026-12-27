package com.verenu.app

import com.verenu.app.VerenuHideZone.Hit
import com.verenu.app.VerenuHoldRelease.After
import com.verenu.app.VerenuPillGesture.Event
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VerenuPillGestureTest {
    private fun pressed() = VerenuPillGesture(slop = 10f, holdSlop = 60f).apply { down(100f, 100f) }

    @Test fun aTapPressesTheButton() {
        assertEquals(listOf(Event.TAP), pressed().up())
    }

    @Test fun holdingStillDictatesUntilRelease() {
        val g = pressed()
        assertEquals(listOf(Event.HOLD_START), g.longPress(idle = true, timeMs = 300))
        assertEquals(listOf(Event.HOLD_END), g.up())
        assertTrue(g.up().isEmpty())
    }

    @Test fun movingBeforeTheHoldOnlyMovesThePill() {
        val g = pressed()
        assertEquals(listOf(Event.DRAG_START), g.move(100f, 120f, 50))
        assertTrue(g.longPress(idle = true, timeMs = 300).isEmpty())
        assertEquals(listOf(Event.DRAG_END), g.up())
    }

    @Test fun movingRightAfterTheHoldBeganDropsTheDictationAndMovesThePill() {
        val g = pressed()
        g.longPress(idle = true, timeMs = 300)
        assertEquals(listOf(Event.HOLD_ABORT, Event.DRAG_START), g.move(100f, 200f, 700))
        assertEquals("the dictation is already gone", listOf(Event.DRAG_END), g.up())
    }

    @Test fun movingLaterCarriesThePillWhileTheDictationGoesOn() {
        val g = pressed()
        g.longPress(idle = true, timeMs = 300)
        assertEquals(listOf(Event.DRAG_START), g.move(100f, 200f, 2_000))
        assertTrue(g.holding)
        assertEquals("the drop comes first, so it can cancel", listOf(Event.DRAG_END, Event.HOLD_END), g.up())
    }

    @Test fun aDriftingThumbKeepsDictating() {
        val g = pressed()
        g.longPress(idle = true, timeMs = 300)
        assertTrue(g.move(130f, 130f, 400).isEmpty())
        assertTrue(g.move(60f, 80f, 3_000).isEmpty())
        assertEquals(listOf(Event.HOLD_END), g.up())
    }

    @Test fun aRunningDictationIsMovedByDraggingAndNotByHolding() {
        val g = pressed()
        assertTrue(g.longPress(idle = false, timeMs = 300).isEmpty())
        assertEquals("a slow press still presses", listOf(Event.TAP), g.up())
        g.down(100f, 100f)
        assertEquals(listOf(Event.DRAG_START), g.move(100f, 140f, 900))
    }

    @Test fun aLostTouchEndsWhatItStartedAndPressesNothing() {
        assertTrue(pressed().up(cancelled = true).isEmpty())
        val g = pressed()
        g.longPress(idle = true, timeMs = 300)
        assertEquals(listOf(Event.HOLD_END), g.up(cancelled = true))
        assertTrue("a late timer does nothing", g.longPress(idle = true, timeMs = 900).isEmpty())
        assertTrue(g.move(500f, 500f, 900).isEmpty())
    }
}

class VerenuHoldReleaseTest {
    @Test fun releaseWhileRecordingStopsImmediately() {
        val r = VerenuHoldRelease()
        assertTrue(r.holdStart(idle = true))
        assertTrue(r.beginStart())
        assertEquals(After.NOTHING, r.startFinished(recording = true))
        assertTrue(r.holdEnd(recording = true))
    }

    @Test fun releaseBeforeStartIsAppliedWhenRecordingComes() {
        val r = VerenuHoldRelease()
        r.holdStart(idle = true)
        r.beginStart()
        assertFalse(r.holdEnd(recording = false))
        assertEquals(After.STOP, r.startFinished(recording = true))
    }

    @Test fun cancelBeforeStartIsAppliedWhenRecordingComes() {
        val r = VerenuHoldRelease()
        r.holdStart(idle = true)
        r.beginStart()
        assertFalse(r.cancel(recording = false))
        assertFalse("the release after a drop adds nothing", r.holdEnd(recording = false))
        assertEquals(After.CANCEL, r.startFinished(recording = true))
        assertEquals("and only once", After.NOTHING, r.startFinished(recording = true))
    }

    @Test fun cancelWhileRecordingIsNotFollowedByAStop() {
        val r = VerenuHoldRelease()
        r.holdStart(idle = true)
        r.beginStart()
        r.startFinished(recording = true)
        assertTrue(r.cancel(recording = true))
        assertFalse(r.holdEnd(recording = true))
    }

    @Test fun cancelWithNothingRunningDoesNothing() {
        val r = VerenuHoldRelease()
        assertFalse(r.cancel(recording = false))
        r.beginStart()
        assertEquals(After.NOTHING, r.startFinished(recording = true))
    }

    @Test fun queuedReleaseSurvivesASecondStartRequest() {
        val r = VerenuHoldRelease()
        r.holdStart(idle = true)
        r.beginStart()
        r.holdEnd(recording = false)
        assertFalse("tap during startup must not start again", r.beginStart())
        assertEquals(After.STOP, r.startFinished(recording = true))
    }

    @Test fun failedStartDropsTheQueuedRelease() {
        val r = VerenuHoldRelease()
        r.holdStart(idle = true)
        r.beginStart()
        r.holdEnd(recording = false)
        assertEquals(After.NOTHING, r.startFinished(recording = false))
        assertTrue(r.beginStart())
        assertEquals("a later tap-started recording is not stopped", After.NOTHING, r.startFinished(recording = true))
    }

    @Test fun holdOnNonIdlePillDoesNotStartOrStop() {
        val r = VerenuHoldRelease()
        assertFalse(r.holdStart(idle = false))
        assertFalse(r.holdEnd(recording = true))
    }

    @Test fun holdDuringPendingStartDoesNotOwnIt() {
        val r = VerenuHoldRelease()
        r.beginStart()
        assertFalse(r.holdStart(idle = true))
        assertFalse(r.holdEnd(recording = false))
        assertEquals(After.NOTHING, r.startFinished(recording = true))
    }
}

class VerenuHideZoneTest {
    private val zone = VerenuHideZone(screenHeight = 2400, density = 2.5f)

    @Test fun onlyTheBottomQuarterHides() {
        zone.start(600f)
        assertEquals(1800, zone.top)
        assertEquals(Hit.OUTSIDE, zone.hit(1799f))
        assertEquals(Hit.ARMED, zone.hit(1800f))
        assertEquals(Hit.OUTSIDE, zone.hit(1700f))
    }

    @Test fun aPillOnTheKeyboardMustBePulledDown() {
        zone.start(2000f)
        assertEquals("a sideways move is not a dismissal", Hit.NEAR, zone.hit(2000f))
        assertEquals(Hit.NEAR, zone.hit(2090f))
        assertEquals(Hit.ARMED, zone.hit(2100f))
    }

    @Test fun leavingAndComingBackArmsIt() {
        zone.start(2000f)
        assertEquals(Hit.OUTSIDE, zone.hit(1500f))
        assertEquals(Hit.ARMED, zone.hit(1850f))
    }

    @Test fun aPillAtTheVeryBottomCanStillBeHidden() {
        zone.start(2360f)
        assertEquals(Hit.NEAR, zone.hit(2370f))
        assertEquals(Hit.ARMED, zone.hit(2380f))
    }
}
