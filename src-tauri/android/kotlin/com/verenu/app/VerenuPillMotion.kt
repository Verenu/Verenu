package com.verenu.app

import android.view.Choreographer
import kotlin.math.abs

/**
 * Where the pill is on the screen. Under a finger it follows the finger. Let go,
 * springs take it to its place, starting from the speed the finger gave it.
 * A new place on the way there only changes the target, so it never stops short.
 */
internal class VerenuPillMotion(private val moved: () -> Unit) {
    companion object {
        /** After being let go: quick, with a little give at the edge. */
        val THROWN = VerenuFeel(15.0, 0.82)

        /** Following a text field or a keyboard: no bounce. */
        val FOLLOW = VerenuFeel(19.0, 1.0)

        private val CATCH_UP = VerenuFeel(26.0, 1.0)
        private const val X = 0
        private const val Y = 1
        private const val SLACK_X = 2
        private const val SLACK_Y = 3

        /** The most speed that still lands on the target instead of shooting far past it. */
        fun landingSpeed(speed: Float, from: Float, to: Float, how: VerenuFeel): Float {
            val most = abs(to - from) * how.omega.toFloat() * 0.7f
            return if (speed * (to - from) > 0f) speed.coerceIn(-most, most) else speed.coerceIn(-SIDEWAYS, SIDEWAYS)
        }

        /** Speed away from the target, in pixels a second. More would swing the pill off the screen. */
        private const val SIDEWAYS = 600f
    }

    var x = 0f
        private set
    var y = 0f
        private set

    private val springs = VerenuSprings(4).apply { near.fill(0.4f) }
    private var held = false
    private var fingerX = 0f
    private var fingerY = 0f
    private var gripX = 0f
    private var gripY = 0f

    fun jumpTo(toX: Float, toY: Float) {
        springs.snap(X, toX)
        springs.snap(Y, toY)
        x = toX
        y = toY
        stop()
        moved()
    }

    /** The anchor moves to another point of the capsule. The capsule itself stays where it is. */
    fun shift(byX: Float, byY: Float) {
        springs.position[X] += byX
        springs.position[Y] += byY
        x += byX
        y += byY
    }

    fun glideTo(toX: Float, toY: Float, how: VerenuFeel) {
        springs.aim(X, toX, how)
        springs.aim(Y, toY, how)
        springs.push(X, landingSpeed(springs.speed(X), x, toX, how))
        springs.push(Y, landingSpeed(springs.speed(Y), y, toY, how))
        wake()
    }

    /**
     * The finger already moved from ([downX], [downY]) before this counted as a
     * drag. The pill catches up instead of trailing by that much, or jumping.
     */
    fun grab(downX: Float, downY: Float, atX: Float, atY: Float) {
        held = true
        gripX = x - downX
        gripY = y - downY
        fingerX = atX
        fingerY = atY
        springs.snap(SLACK_X, downX - atX)
        springs.snap(SLACK_Y, downY - atY)
        springs.aim(SLACK_X, 0f, CATCH_UP)
        springs.aim(SLACK_Y, 0f, CATCH_UP)
        wake()
    }

    fun drag(atX: Float, atY: Float) {
        if (!held) return
        fingerX = atX
        fingerY = atY
        wake()
    }

    fun letGo(speedX: Float, speedY: Float) {
        if (!held) return
        follow()
        held = false
        springs.snap(X, x)
        springs.snap(Y, y)
        springs.push(X, speedX)
        springs.push(Y, speedY)
    }

    fun stop() {
        held = false
        running = false
        Choreographer.getInstance().removeFrameCallback(frame)
    }

    private fun follow() {
        x = fingerX + gripX + springs.position[SLACK_X]
        y = fingerY + gripY + springs.position[SLACK_Y]
    }

    private var running = false
    private var lastFrameNs = 0L
    private val frame = object : Choreographer.FrameCallback {
        override fun doFrame(now: Long) {
            if (!running) return
            val dt = if (lastFrameNs == 0L) 0.008 else ((now - lastFrameNs) / 1e9).coerceIn(0.001, 0.05)
            lastFrameNs = now
            val still = springs.advance(dt)
            if (held) {
                follow()
            } else {
                x = springs.position[X]
                y = springs.position[Y]
            }
            if (still) running = false else Choreographer.getInstance().postFrameCallback(this)
            moved()
        }
    }

    private fun wake() {
        if (running) return
        running = true
        lastFrameNs = 0L
        Choreographer.getInstance().postFrameCallback(frame)
    }
}
