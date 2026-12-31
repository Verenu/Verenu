package com.verenu.app

import com.verenu.app.VerenuPillGlyphs.Glyph
import kotlin.math.abs
import kotlin.math.hypot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VerenuPillDrawingTest {
    @Test fun everyMarkFitsTheCapsule() {
        for (glyph in Glyph.entries) {
            val mark = VerenuPillGlyphs.of(glyph)
            for (i in 0 until VerenuPillGlyphs.STROKES) {
                val o = i * VerenuPillGlyphs.FIELDS
                val across = if (glyph == Glyph.COLUMN) mark[o] else mark[o + 1]
                assertTrue("$glyph stroke $i", abs(across) + mark[o + 3] < 14f)
                assertTrue("$glyph stroke $i", mark.slice(o until o + VerenuPillGlyphs.FIELDS).all { it.isFinite() })
            }
        }
    }

    @Test fun onlyTheCrossBesideTheSpeakerTurnsIntoWaves() {
        val silent = VerenuPillGlyphs.of(Glyph.SILENT)
        val sound = VerenuPillGlyphs.of(Glyph.SOUND)
        for (i in 0 until VerenuPillGlyphs.STROKES) {
            val stroke = i * VerenuPillGlyphs.FIELDS until i * VerenuPillGlyphs.FIELDS + 5
            assertEquals("stroke $i", i < 7, silent.slice(stroke) == sound.slice(stroke))
        }
        assertTrue("quieter while it is silent", silent[5] < sound[5])
    }

    @Test fun theRetryArrowheadStaysClearOfItsCircle() {
        val mark = VerenuPillGlyphs.of(Glyph.RETRY)
        val leg = 11 * VerenuPillGlyphs.FIELDS
        val radius = hypot(mark[0], mark[1])
        val inner = hypot(mark[leg] - mark[leg + 3], mark[leg + 1])
        assertTrue("gap ${radius - inner}", radius - inner > mark[leg + 4] * 1.3f)
    }

    @Test fun springsArriveAndStop() {
        val springs = VerenuSprings(1)
        springs.aim(0, 100f, VerenuFeel(18.5, 0.82))
        var frames = 0
        while (!springs.advance(1 / 120.0) && frames < 600) frames++
        assertEquals(100f, springs.position[0])
        assertTrue("settled after $frames frames", frames in 20..110)
    }

    @Test fun aLateFrameLandsWhereTheMotionShouldBe() {
        val smooth = VerenuSprings(1).apply { aim(0, 100f, VerenuFeel(18.5, 0.82)) }
        val late = VerenuSprings(1).apply { aim(0, 100f, VerenuFeel(18.5, 0.82)) }
        repeat(6) { smooth.advance(1 / 120.0) }
        late.advance(6 / 120.0)
        assertEquals(smooth.position[0], late.position[0], 0.01f)
    }

    @Test fun aTurnInTheMiddleKeepsItsSpeed() {
        val springs = VerenuSprings(1).apply { aim(0, 100f, VerenuFeel(18.5, 0.82)) }
        repeat(6) { springs.advance(1 / 120.0) }
        val before = springs.position[0]
        springs.aim(0, 0f, VerenuFeel(23.0, 0.9))
        springs.advance(1 / 240.0)
        assertTrue("it still moves on for a moment", springs.position[0] > before)
    }

    @Test fun aVoiceThatNeverStopsDoesNotKeepThePillMoving() {
        val springs = VerenuSprings(2)
        springs.ambient[0] = true
        springs.aim(0, 100f, VerenuFeel(30.0, 1.0))
        assertTrue(springs.advance(1 / 120.0))
        springs.aim(1, 100f, VerenuFeel(30.0, 1.0))
        assertFalse(springs.advance(1 / 120.0))
    }

    @Test fun barsFollowTheVoiceAndRestWithoutIt() {
        val bars = VerenuVoiceBars()
        var now = 1_000_000_000L
        assertEquals(0f, bars.height(5, now))
        repeat(40) {
            now += 50_000_000L
            bars.pushEnvelope(FloatArray(5) { 0.3f }, now)
        }
        assertTrue(bars.height(5, now) > 0.5f)
        assertTrue("a steady loud voice is not a solid block", bars.height(0, now) < bars.height(5, now) / 2)
        assertEquals("both ends match", bars.height(0, now), bars.height(11, now))
        assertEquals("a stalled feed goes flat", 0f, bars.height(5, now + 1_000_000_000L))
    }
}
