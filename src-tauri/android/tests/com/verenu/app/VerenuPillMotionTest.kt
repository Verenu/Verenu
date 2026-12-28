package com.verenu.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class VerenuPillMotionTest {
    private fun furthest(from: Float, to: Float, speed: Float, how: VerenuFeel): Float {
        val springs = VerenuSprings(1)
        springs.snap(0, from)
        springs.aim(0, to, how)
        springs.push(0, VerenuPillMotion.landingSpeed(speed, from, to, how))
        var most = from
        repeat(240) {
            springs.advance(1 / 120.0)
            most = maxOf(most, springs.position[0])
        }
        assertEquals("it arrives", to, springs.position[0], 0.5f)
        return most
    }

    @Test fun aHardThrowLandsAtTheEdgeWithoutLeavingTheScreen() {
        // The pill rests 8 dp from the edge, 21 pixels on this 420 dpi screen.
        assertTrue(furthest(300f, 950f, 20_000f, VerenuPillMotion.THROWN) < 971f)
        assertTrue(furthest(900f, 950f, 20_000f, VerenuPillMotion.THROWN) < 971f)
        assertTrue("away from the edge first", furthest(300f, 950f, -20_000f, VerenuPillMotion.THROWN) < 971f)
    }

    @Test fun followingTheFieldDoesNotBounce() {
        assertEquals(700f, furthest(500f, 700f, 0f, VerenuPillMotion.FOLLOW), 0.5f)
    }
}
