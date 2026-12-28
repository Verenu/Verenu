package com.verenu.app

import kotlin.math.abs
import kotlin.math.cos
import kotlin.math.exp
import kotlin.math.sin
import kotlin.math.sqrt

/** How a value moves: angular frequency in rad/s, and damping where 1 settles without overshoot. */
internal class VerenuFeel(val omega: Double, val damping: Double)

/**
 * Every moving value in the pill, ported from `src/lib/pill/springs.ts`. A new
 * state only writes new targets, so a change at any moment carries on from the
 * current position and speed. Each step is the exact solution, so a late frame
 * lands where the motion should be.
 */
internal class VerenuSprings(private val count: Int) {
    val position = FloatArray(count)
    val target = FloatArray(count)
    private val velocity = FloatArray(count)

    /** How close counts as arrived. */
    val near = FloatArray(count) { 0.05f }

    /** Values that never stop on their own, like the voice, do not keep the pill moving. */
    val ambient = BooleanArray(count)
    private val feel = arrayOfNulls<VerenuFeel>(count)

    fun aim(i: Int, to: Float, how: VerenuFeel) {
        target[i] = to
        feel[i] = how
    }

    fun snap(i: Int, to: Float) {
        target[i] = to
        position[i] = to
        velocity[i] = 0f
    }

    fun speed(i: Int) = velocity[i]

    /** Gives a value a speed of its own, as when a finger lets go of it. */
    fun push(i: Int, speed: Float) {
        velocity[i] = speed
    }

    fun snapAll() {
        for (i in 0 until count) snap(i, target[i])
    }

    /** Moves everything by [dt] seconds. Returns whether the pill is at rest. */
    fun advance(dt: Double): Boolean {
        var still = true
        for (i in 0 until count) {
            val x = position[i] - target[i]
            val s = velocity[i]
            if (x == 0f && s == 0f) continue
            val how = feel[i]
            if (how == null) {
                snap(i, target[i])
                continue
            }
            val omega = how.omega
            val damping = how.damping
            val decay = exp(-damping * omega * dt)
            val nextX: Double
            val nextS: Double
            if (damping >= 1.0) {
                nextX = decay * ((1 + omega * dt) * x + dt * s)
                nextS = decay * (-omega * omega * dt * x + (1 - omega * dt) * s)
            } else {
                val d = omega * sqrt(1 - damping * damping)
                val sin = sin(d * dt)
                val cos = cos(d * dt)
                val r = damping * omega / d
                nextX = decay * ((cos + r * sin) * x + sin / d * s)
                nextS = decay * (-omega * omega / d * sin * x + (cos - r * sin) * s)
            }
            if (abs(nextX) < near[i] && abs(nextS) < near[i] * 24) {
                position[i] = target[i]
                velocity[i] = 0f
            } else {
                position[i] = (target[i] + nextX).toFloat()
                velocity[i] = nextS.toFloat()
                if (!ambient[i]) still = false
            }
        }
        return still
    }
}
