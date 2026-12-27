package com.verenu.app

import kotlin.math.abs
import kotlin.math.log10
import kotlin.math.max
import kotlin.math.pow

/** Turns the recorder's peaks into a height from 0 to 1 for each of the pill's strokes. */
internal class VerenuVoiceBars {
    private companion object {
        const val RING = 256
        const val SAMPLE_NS = 10_000_000L
        const val AGE_STEP_NS = 45_000_000f
        const val LATENCY_NS = 70_000_000L
        const val STALL_NS = 220_000_000L
        const val EDGE_CUT = 0.7f
    }

    private val values = FloatArray(RING)
    private val times = LongArray(RING)
    private var count = 0
    private var head = 0
    private var lastAddedNs = 0L
    private var floorDb = -62f
    private var ceilDb = -32f

    fun reset() {
        count = 0
        head = 0
        floorDb = -62f
        ceilDb = -32f
    }

    fun pushEnvelope(samples: FloatArray, now: Long = System.nanoTime()) {
        for (i in samples.indices) add(normalize(samples[i]), now - (samples.size - 1 - i) * SAMPLE_NS)
    }

    fun pushLevel(level: Float, now: Long = System.nanoTime()) {
        for (i in 0 until 6) add(level.coerceIn(0f, 1f), now - (5 - i) * SAMPLE_NS)
    }

    /** The voice runs from the middle outward, so the outer strokes show older sound. They are shorter, so a steady loud voice is not a solid block. */
    fun height(stroke: Int, now: Long): Float {
        val middle = (VerenuPillGlyphs.STROKES - 1) / 2f
        val steps = abs(stroke - middle)
        val taper = 1f - EDGE_CUT * (steps / middle).pow(1.5f)
        return valueAt(now - LATENCY_NS - (steps * AGE_STEP_NS).toLong()) * taper
    }

    private fun add(value: Float, rawTimeNs: Long) {
        val timeNs = max(rawTimeNs, lastAddedNs + 1_000_000L)
        lastAddedNs = timeNs
        values[head] = value
        times[head] = timeNs
        head = (head + 1) % RING
        if (count < RING) count++
    }

    private fun normalize(peak: Float): Float {
        val db = 20f * log10(max(peak, 1e-5f))
        floorDb += (db - floorDb) * if (db < floorDb) 0.033f else 0.0013f
        ceilDb += (db - ceilDb) * if (db > ceilDb) 0.3f else 0.0066f
        ceilDb = max(ceilDb, floorDb + 14f)
        val low = floorDb + 3f
        return ((db - low) / (ceilDb - low)).coerceIn(0f, 1f).pow(0.85f)
    }

    private fun valueAt(timeNs: Long): Float {
        var newerValue = Float.NaN
        var newerTime = 0L
        for (k in 0 until count) {
            val i = (head - 1 - k + RING * 2) % RING
            val t = times[i]
            if (t <= timeNs) {
                val v = values[i]
                if (newerValue.isNaN()) return if (timeNs - t > STALL_NS) 0f else v
                val span = (newerTime - t).toFloat()
                return v + (newerValue - v) * if (span <= 0f) 1f else (timeNs - t) / span
            }
            newerValue = values[i]
            newerTime = t
        }
        return 0f
    }
}
