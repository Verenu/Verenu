package com.verenu.app

import android.view.Choreographer
import kotlin.math.abs

internal class VerenuPillMotion(private val moved: () -> Unit) {
    companion object {
        val THROWN = VerenuFeel(15.0, 0.82)

        val FOLLOW = VerenuFeel(19.0, 1.0)

        private val CATCH_UP = VerenuFeel(26.0, 1.0)
        private const val X = 0
        private const val Y = 1
        private const val SLACK_X = 2
        private const val SLACK_Y = 3

        fun landingSpeed(speed: Float, from: Float, to: Float, how: VerenuFeel): Float {
            val most = abs(to - from) * how.omega.toFloat() * 0.7f
            return if (speed * (to - from) > 0f) speed.coerceIn(-most, most) else speed.coerceIn(-SIDEWAYS, SIDEWAYS)
        }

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
