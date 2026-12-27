package com.verenu.app

import com.verenu.app.VerenuPillPlacement.Box
import com.verenu.app.VerenuPillPlacement.Drop
import com.verenu.app.VerenuPillPlacement.DropContext
import com.verenu.app.VerenuPillPlacement.Free
import com.verenu.app.VerenuPillPlacement.Spot
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class VerenuPillPlacementTest {
    private val safe = Box(20, 100, 1060, 2300)
    private val keyboard = Box(0, 1500, 1080, 2400)
    private val size = 110f
    private val widest = 434f

    private fun Spot.box(width: Float, height: Float = size) =
        Box(left(width).toInt(), top(height).toInt(), (left(width) + width).toInt(), (top(height) + height).toInt())

    private fun assertInside(outer: Box, inner: Box) {
        assertTrue("$inner in $outer", inner.left >= outer.left - 1 && inner.right <= outer.right + 1 &&
            inner.top >= outer.top - 1 && inner.bottom <= outer.bottom + 1)
    }

    @Test fun aFreeSpotSurvivesBeingSaved() {
        assertEquals("free:0.2500,1.0000", VerenuPillPlacement.freePosition(Free(0.25f, 1f)))
        assertEquals(Free(0.25f, 1f), VerenuPillPlacement.free("free:0.2500,1.0000"))
        for (bad in listOf("free:", "free:1", "free:0.2,0.3,0.4", "free:1.2,0", "free:-0.1,0", "free:NaN,0", "free:a,b")) {
            assertNull(bad, VerenuPillPlacement.free(bad))
            assertFalse(bad, VerenuPillPlacement.isKnownPosition(bad))
        }
    }

    @Test fun aFreePillStaysOnTheScreenAtAnySize() {
        for (x in listOf(0f, 0.1f, 0.5f, 0.93f, 1f)) for (y in listOf(0f, 0.4f, 1f)) {
            val spot = VerenuPillPlacement.screenSpot(Free(x, y), safe)
            assertInside(safe, spot.box(size))
            assertInside(safe, if (spot.upright) spot.box(size, widest) else spot.box(widest))
        }
    }

    @Test fun aPillOnASideStandsUpright() {
        assertTrue(VerenuPillPlacement.screenSpot("free:0.0000,0.3000", safe).upright)
        assertTrue(VerenuPillPlacement.screenSpot("screen-right", safe).upright)
        assertFalse(VerenuPillPlacement.screenSpot("free:0.4000,0.3000", safe).upright)
        assertFalse(VerenuPillPlacement.screenSpot("screen-bottom-right", safe).upright)
        assertFalse(VerenuPillPlacement.screenSpot("screen-top", safe).upright)
    }

    @Test fun theFieldPillSitsAboveTheField() {
        val field = Box(40, 1300, 1040, 1420)
        val spot = VerenuPillPlacement.fieldSpot(field, size, 20f, safe.copy(bottom = 1490), below = false)!!
        val box = spot.box(size)
        assertEquals(field.top - 20, box.bottom)
        assertEquals(field.right, box.right)
        assertInside(safe, spot.box(widest))
        assertTrue("it grows upward and sideways, off the text", spot.box(widest).bottom <= field.top)
    }

    @Test fun aFieldAtTheTopOfTheScreenGetsThePillBelow() {
        val field = Box(40, 120, 1040, 240)
        val spot = VerenuPillPlacement.fieldSpot(field, size, 20f, safe.copy(bottom = 1490), below = false)!!
        assertEquals(field.bottom + 20, spot.box(size).top)
    }

    @Test fun thePillStaysOnItsSideWhileTheFieldGrows() {
        val open = safe.copy(bottom = 1490)
        val field = Box(40, 700, 1040, 800)
        assertEquals(0f, VerenuPillPlacement.fieldSpot(field, size, 20f, open, below = true)!!.alignY)
        assertEquals(1f, VerenuPillPlacement.fieldSpot(field, size, 20f, open, below = false)!!.alignY)
        assertEquals("until it no longer fits", 1f,
            VerenuPillPlacement.fieldSpot(field.copy(bottom = 1450), size, 20f, open, below = true)!!.alignY)
    }

    @Test fun aFieldThatFillsTheScreenHasNoRoomBesideIt() {
        val open = safe.copy(bottom = 1490)
        assertNull(VerenuPillPlacement.fieldSpot(Box(0, 150, 1080, 2300), size, 20f, open, below = false))
        assertNull("scrolled away", VerenuPillPlacement.fieldSpot(Box(0, 1600, 1080, 1700), size, 20f, open, below = false))
    }

    @Test fun keyboardPositionsSitOnTopOfTheKeyboard() {
        for ((position, x) in listOf("keyboard-left" to 20, "keyboard-center" to 485, "keyboard-right" to 950)) {
            val box = VerenuPillPlacement.keyboardSpot(position, keyboard, size, 20f, safe).box(size)
            assertEquals(position, x.toFloat(), box.left.toFloat(), 1f)
            assertEquals(1480, box.bottom)
        }
    }

    @Test fun theMicSpotIsCenteredOnTheKeyAndGrowsInward() {
        val mic = Box(965, 1637, 1075, 1753)
        val spot = VerenuPillPlacement.micSpot(mic, size, Box(5, 0, 1075, 2400))
        val box = spot.box(size)
        assertEquals(1020f, (box.left + box.right) / 2f, 2f)
        assertEquals(1695f, (box.top + box.bottom) / 2f, 2f)
        assertTrue(spot.box(widest).right <= 1075)
    }

    private fun context(position: String, covering: Boolean = false, docked: Boolean = false, mic: Box? = null) =
        DropContext(safe, docked, position, covering, mic, reach = 100f, magnet = 70f)

    private fun at(x: Int, y: Int) = Box(x, y, x + 110, y + 110)

    @Test fun droppingLeavesThePillWhereItWasLetGo() {
        val drop = VerenuPillPlacement.dropFor(at(485, 1370), at(400, 700), context("keyboard-center"))!!
        assertEquals("position", drop.target)
        assertNull(drop.cover)
        val box = VerenuPillPlacement.screenSpot(drop.position, safe).box(size)
        assertEquals(400f, box.left.toFloat(), 1f)
        assertEquals(700f, box.top.toFloat(), 1f)
    }

    @Test fun droppingNearASideSticksToIt() {
        val start = at(485, 1370)
        assertEquals(1f, VerenuPillPlacement.free(VerenuPillPlacement.dropFor(start, at(900, 700), context("field"))!!.position)!!.x)
        assertEquals(0f, VerenuPillPlacement.free(VerenuPillPlacement.dropFor(start, at(60, 700), context("field"))!!.position)!!.x)
        assertEquals("off the screen", 1f,
            VerenuPillPlacement.free(VerenuPillPlacement.dropFor(start, at(1200, -90), context("field"))!!.position)!!.x)
    }

    @Test fun aSmallMovePutsThePillBack() {
        assertNull(VerenuPillPlacement.dropFor(at(485, 1370), at(520, 1420), context("keyboard-center")))
    }

    @Test fun draggingOffTheMicKeyFreesThePill() {
        val mic = at(965, 1640)
        val drop = VerenuPillPlacement.dropFor(mic, at(500, 700), context("screen-right", covering = true, mic = mic))!!
        assertEquals("position", drop.target)
        assertEquals(false, drop.cover)
        assertNotNull(VerenuPillPlacement.free(drop.position))
    }

    @Test fun droppingOnTheMicKeyCoversItAgain() {
        val mic = at(965, 1640)
        assertEquals(
            Drop("position", "free:0.5000,0.5000", cover = true),
            VerenuPillPlacement.dropFor(at(500, 700), at(980, 1660), context("free:0.5000,0.5000", mic = mic)),
        )
        assertNull(VerenuPillPlacement.dropFor(at(500, 700), at(980, 1660), context("field", covering = true, mic = mic)))
    }

    @Test fun withoutAKeyboardOnlyTheRestingPlaceMoves() {
        assertEquals("dock", VerenuPillPlacement.dropFor(at(485, 2190), at(485, 700), context("field", docked = true))!!.target)
        val own = VerenuPillPlacement.dropFor(at(485, 2190), at(485, 700), context("screen-top", docked = true, covering = true))!!
        assertEquals("position", own.target)
        assertNull("the mic key is not on screen, so its setting stays", own.cover)
    }

    @Test fun everyDropIsAValueRustAccepts() {
        val shape = Regex("free:[01]\\.\\d{4},[01]\\.\\d{4}")
        for (x in -200..1200 step 90) for (y in -200..2500 step 130) {
            val drop = VerenuPillPlacement.dropFor(at(3000, 3000), at(x, y), context("field"))!!
            assertTrue(drop.position, shape.matches(drop.position))
            assertTrue(VerenuPillPlacement.isScreenPosition(drop.position))
        }
    }

    @Test fun unknownStoredValuesFallBackToDefaults() {
        assertEquals("field", VerenuPillPlacement.sanitizePosition("floating"))
        assertEquals("field", VerenuPillPlacement.sanitizePosition(null))
        assertEquals("field", VerenuPillPlacement.sanitizePosition("field"))
        assertEquals("screen-bottom", VerenuPillPlacement.sanitizeDockPosition("keyboard-left"))
        assertEquals("a field is no place without a keyboard", "screen-bottom", VerenuPillPlacement.sanitizeDockPosition("field"))
        assertEquals("punch-hole", VerenuPillPlacement.sanitizeDockPosition("punch-hole"))
        assertEquals("free:0.1000,0.2000", VerenuPillPlacement.sanitizeDockPosition("free:0.1000,0.2000"))
    }

    @Test fun aSavedScreenPositionDoesNotTurnTheMicCoverOff() {
        assertTrue(VerenuPillPlacement.seeksKeyboardMic(coverEnabled = true, keyboardVisible = true, docked = false))
        assertFalse(VerenuPillPlacement.seeksKeyboardMic(coverEnabled = false, keyboardVisible = true, docked = false))
        assertFalse(VerenuPillPlacement.seeksKeyboardMic(coverEnabled = true, keyboardVisible = false, docked = false))
        assertFalse(VerenuPillPlacement.seeksKeyboardMic(coverEnabled = true, keyboardVisible = true, docked = true))
    }
}
