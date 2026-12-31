package com.verenu.app

import kotlin.math.PI
import kotlin.math.atan2
import kotlin.math.cos
import kotlin.math.hypot
import kotlin.math.sin

/**
 * The twelve strokes the pill draws everything with, ported from
 * `src/lib/pill/glyphs.ts` with finer lines. Units are those of a 32-unit thick capsule.
 */
internal object VerenuPillGlyphs {
    const val STROKES = 12

    /** Values per stroke: centre x, centre y, angle, half length, thickness, strength, bend in radians. */
    const val FIELDS = 7
    const val BAR = 1.9f
    const val PITCH = 4f

    enum class Glyph { MIC, ROW, COLUMN, SPOKES, RING, CHECK, BANG, RETRY, SILENT, SOUND }

    /** A loudspeaker, open towards its right side. Comes before [glyphs], which draws with it. */
    private val SPEAKER = arrayOf(-7.0, -2.3, -4.4, -2.3, -1.0, -5.2, -1.0, 0.0, -1.0, 5.2, -4.4, 2.3, -7.0, 2.3, -7.0, -2.3)

    /** The strokes beside it: a cross while it is silent, and the waves that the cross turns into. */
    private val CROSS = arrayOf(
        doubleArrayOf(2.0, -2.5, 4.5, 0.0), doubleArrayOf(4.5, 0.0, 7.0, 2.5),
        doubleArrayOf(7.0, -2.5, 4.5, 0.0), doubleArrayOf(4.5, 0.0, 2.0, 2.5), doubleArrayOf(4.5, 0.0, 4.5, 0.0),
    )
    private val WAVES = arrayOf(
        doubleArrayOf(4.4, -0.75, 0.0), doubleArrayOf(4.4, 0.0, 0.75),
        doubleArrayOf(8.0, -0.85, -0.28), doubleArrayOf(8.0, -0.28, 0.28), doubleArrayOf(8.0, 0.28, 0.85),
    )

    private val glyphs = Glyph.entries.associateWith(::build)

    fun of(glyph: Glyph): FloatArray = glyphs.getValue(glyph)

    private fun stroke(x: Double, y: Double, angle: Double, half: Double, thickness: Double, strength: Double = 1.0, bend: Double = 0.0) =
        doubleArrayOf(x, y, angle, half, thickness, strength, bend)

    private fun line(x1: Double, y1: Double, x2: Double, y2: Double, thickness: Double) =
        stroke((x1 + x2) / 2, (y1 + y2) / 2, atan2(y2 - y1, x2 - x1), hypot(x2 - x1, y2 - y1) / 2, thickness)

    /** The [i]th of [n] equal pieces of a line. */
    private fun piece(x1: Double, y1: Double, x2: Double, y2: Double, n: Int, i: Int, thickness: Double) = line(
        x1 + (x2 - x1) * i / n, y1 + (y2 - y1) * i / n,
        x1 + (x2 - x1) * (i + 1) / n, y1 + (y2 - y1) * (i + 1) / n, thickness,
    )

    /** The [i]th of [n] equal pieces of an arc, from one angle to another. */
    private fun arc(radius: Double, from: Double, to: Double, n: Int, i: Int, thickness: Double, dy: Double = 0.0): DoubleArray {
        val a = from + (to - from) * i / n
        val b = from + (to - from) * (i + 1) / n
        return line(cos(a) * radius, sin(a) * radius + dy, cos(b) * radius, sin(b) * radius + dy, thickness)
            .also { it[6] = b - a }
    }

    private fun clock(i: Int) = PI - (i + 0.5) * PI * 2 / STROKES
    private fun offset(i: Int) = (i - (STROKES - 1) / 2.0) * PITCH

    private fun speaker(i: Int, silent: Boolean): DoubleArray {
        // Quieter than the marks of a dictation, because it is not about one.
        val strength = if (silent) 0.74 else 1.0
        return when {
            i < 7 -> line(SPEAKER[i * 2], SPEAKER[i * 2 + 1], SPEAKER[i * 2 + 2], SPEAKER[i * 2 + 3], 1.5)
            silent -> CROSS[i - 7].let { line(it[0], it[1], it[2], it[3], 1.5) }
            else -> WAVES[i - 7].let { arc(it[0], it[1], it[2], 1, 0, 1.5) }.also { it[0] -= 1.0 }
        }.also { it[5] = strength }
    }

    private fun build(glyph: Glyph): FloatArray {
        val out = FloatArray(STROKES * FIELDS)
        for (i in 0 until STROKES) {
            stroke(glyph, i).forEachIndexed { field, value -> out[i * FIELDS + field] = value.toFloat() }
        }
        return out
    }

    private fun stroke(glyph: Glyph, i: Int): DoubleArray = when (glyph) {
        Glyph.MIC -> when {
            i < 6 -> arc(5.0, PI, 0.0, 6, i, 1.6, dy = -0.8)
            i == 6 -> line(0.0, 4.2, 0.0, 6.8, 1.6)
            // The body, with the spare strokes folded away inside it.
            else -> stroke(0.0, -2.7, PI / 2, if (i == 7) 2.0 else 0.5, 4.4, if (i == 7) 1.0 else 0.0)
        }
        Glyph.ROW -> stroke(offset(i), 0.0, PI / 2, 0.0, BAR.toDouble())
        Glyph.COLUMN -> stroke(0.0, offset(i), 0.0, 0.0, BAR.toDouble())
        Glyph.SPOKES -> stroke(cos(clock(i)) * 5.8, sin(clock(i)) * 5.8, clock(i), 1.2, 1.5)
        Glyph.RING -> stroke(cos(clock(i)) * 6.2, sin(clock(i)) * 6.2, clock(i) - PI / 2, 1.62, 1.6, bend = -PI * 2 / STROKES)
        Glyph.CHECK ->
            if (i < 4) piece(-5.0, 0.3, -1.6, 3.8, 4, i, 1.8)
            else piece(-1.6, 3.8, 5.2, -3.8, 8, i - 4, 1.8)
        Glyph.BANG ->
            if (i < 9) piece(0.0, -5.6, 0.0, 1.1, 9, i, 2.1)
            else stroke(0.0, 5.2, PI / 2, 0.05, 2.4)
        Glyph.SILENT -> speaker(i, silent = true)
        Glyph.SOUND -> speaker(i, silent = false)
        // The arc leaves its circle for a corner outside it, so the arrowhead does not run into it.
        Glyph.RETRY -> {
            val end = -0.26 * PI
            val x = 6.66
            val y = -2.96
            when {
                i < 9 -> arc(6.66, -1.92 * PI, end, 9, i, 1.5)
                i == 9 -> line(cos(end) * 6.66, sin(end) * 6.66, x, y, 1.5)
                i == 10 -> line(x, y, x, y - 3.55, 1.5)
                else -> line(x, y, x - 3.55, y, 1.5)
            }
        }
    }
}
