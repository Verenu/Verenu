package com.verenu.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class VerenuDictateContractTest {
    @Test fun labelsCannotHideOrReorderText() {
        assertEquals("Notes app", VerenuDictateContract.label(" \u202ENotes\u200B\n app\u2066 "))
        assertEquals("Timer Tabata", VerenuDictateContract.label("Timer · Tabata"))
        assertEquals("", VerenuDictateContract.label("\u200B\u3164\u2800"))
        assertEquals("ကျွန်ုပ်တို့", VerenuDictateContract.label("ကျွန်ုပ်တို့"))
    }

    @Test fun labelsFitTheGrantStore() {
        assertEquals("N".repeat(40), VerenuDictateContract.label("N".repeat(40)))
        val long = VerenuDictateContract.label("😀".repeat(60))
        assertEquals(40, long.codePointCount(0, long.length))
    }

    @Test fun whereOverlaysCannotBeHiddenOnlyStopSendsText() {
        for (sdk in 26..30) {
            assertFalse(VerenuDictateContract.mayDeliver(sdk, userTappedStop = false))
            assertTrue(VerenuDictateContract.mayDeliver(sdk, userTappedStop = true))
        }
        assertTrue(VerenuDictateContract.mayDeliver(31, userTappedStop = false))
    }

    @Test fun fullyAndPartlyCoveredTouchesAreRecognized() {
        assertFalse(VerenuDictateContract.isCovered(0))
        assertTrue(VerenuDictateContract.isCovered(1))
        assertTrue(VerenuDictateContract.isCovered(2))
    }

    @Test fun promptsAreOneShortPlainLine() {
        assertEquals("Say a title", VerenuDictateContract.prompt("Say\n\n a title"))
        assertEquals(120, VerenuDictateContract.prompt("x".repeat(5000))!!.length)
        assertNull(VerenuDictateContract.prompt("  \u200B "))
        assertNull(VerenuDictateContract.prompt(null))
    }
}
