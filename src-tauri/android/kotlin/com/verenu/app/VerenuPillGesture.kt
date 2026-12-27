package com.verenu.app

import kotlin.math.hypot

/**
 * Turns touches into what the user meant.
 *
 * - A tap presses the button under the thumb.
 * - Holding the idle pill still dictates until release.
 * - Moving the thumb picks the pill up. Right after a hold began that means the
 *   user wanted to move the pill, so the dictation is dropped. Later the
 *   dictation goes on while the pill is carried.
 */
internal class VerenuPillGesture(
    private val slop: Float,
    private val holdSlop: Float,
    private val grabMs: Long = GRAB_MS,
) {
    enum class Event { TAP, HOLD_START, HOLD_ABORT, HOLD_END, DRAG_START, DRAG_END }

    companion object {
        /** How long after a hold starts a move still means "I wanted to move it". */
        const val GRAB_MS = 600L
    }

    var holding = false
        private set
    var dragging = false
        private set
    private var pressed = false
    private var downX = 0f
    private var downY = 0f
    private var holdAt = 0L

    fun down(x: Float, y: Float) {
        pressed = true
        downX = x
        downY = y
    }

    fun longPress(idle: Boolean, timeMs: Long): List<Event> {
        if (!pressed || holding || dragging || !idle) return emptyList()
        holding = true
        holdAt = timeMs
        return listOf(Event.HOLD_START)
    }

    fun move(x: Float, y: Float, timeMs: Long): List<Event> {
        if (!pressed || dragging) return emptyList()
        // A thumb drifts while it holds, so a held pill needs a clearer move.
        if (hypot(x - downX, y - downY) <= if (holding) holdSlop else slop) return emptyList()
        dragging = true
        if (holding && timeMs - holdAt < grabMs) {
            holding = false
            return listOf(Event.HOLD_ABORT, Event.DRAG_START)
        }
        return listOf(Event.DRAG_START)
    }

    /** The drag is reported before the hold, so dropping the pill can still cancel the dictation. */
    fun up(cancelled: Boolean = false): List<Event> {
        val out = ArrayList<Event>(2)
        if (dragging) out += Event.DRAG_END
        if (holding) out += Event.HOLD_END
        if (pressed && out.isEmpty() && !cancelled) out += Event.TAP
        pressed = false
        holding = false
        dragging = false
        return out
    }
}

/** Matches a release or a cancel to a recording that may still be starting. */
internal class VerenuHoldRelease {
    enum class After { NOTHING, STOP, CANCEL }

    private var startedByHold = false
    private var after = After.NOTHING
    var startInFlight = false
        private set

    fun holdStart(idle: Boolean): Boolean {
        if (startInFlight) return false
        after = After.NOTHING
        startedByHold = idle
        return startedByHold
    }

    fun beginStart(): Boolean {
        if (startInFlight) return false
        startInFlight = true
        return true
    }

    /** What to do with a recording that has just started. */
    fun startFinished(recording: Boolean): After {
        startInFlight = false
        val next = if (recording) after else After.NOTHING
        after = After.NOTHING
        if (!recording) startedByHold = false
        return next
    }

    /** Whether to stop now. A recording that is still starting stops once it runs. */
    fun holdEnd(recording: Boolean): Boolean {
        if (!startedByHold) return false
        startedByHold = false
        return finish(recording, After.STOP)
    }

    /** Whether to cancel now. A recording that is still starting is cancelled once it runs. */
    fun cancel(recording: Boolean): Boolean {
        startedByHold = false
        return finish(recording, After.CANCEL)
    }

    private fun finish(recording: Boolean, next: After): Boolean {
        if (recording) return true
        if (startInFlight) after = next
        return false
    }
}

/** The bottom quarter of the screen, where dropping the pill hides it. */
internal class VerenuHideZone(private val screenHeight: Int, density: Float) {
    enum class Hit { OUTSIDE, NEAR, ARMED }

    val top = screenHeight - screenHeight / 4
    private val travel = 40 * density
    private var startY = 0f
    private var entered = false

    fun start(y: Float) {
        startY = y
        entered = y < top
    }

    /**
     * A drag that comes from above is armed at once. One that starts down here,
     * as with a pill on the keyboard, first has to be pulled further down.
     */
    fun hit(y: Float): Hit {
        if (y < top) {
            entered = true
            return Hit.OUTSIDE
        }
        if (entered) return Hit.ARMED
        val needed = minOf(travel, (screenHeight - startY) / 2)
        return if (y - startY >= needed) Hit.ARMED else Hit.NEAR
    }
}
