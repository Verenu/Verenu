package com.verenu.app

import android.app.Activity
import android.speech.RecognizerIntent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class VerenuDictateContractTest {
    @Test fun answersOnlyItsTwoActions() {
        assertTrue(VerenuDictateContract.handles("com.verenu.app.action.DICTATE"))
        assertTrue(VerenuDictateContract.handles("android.speech.action.RECOGNIZE_SPEECH"))
        assertFalse(VerenuDictateContract.handles("android.speech.action.WEB_SEARCH"))
        assertFalse(VerenuDictateContract.handles(null))
    }

    @Test fun mapsCodesToStandardResults() {
        for (code in listOf("permission_required", "cancelled_by_user", "cancelled_by_app", "client_gone", "revoked")) {
            assertEquals(code, Activity.RESULT_CANCELED, VerenuDictateContract.resultCode(code))
        }
        for (code in listOf("too_short", "too_quiet", "no_speech")) {
            assertEquals(code, RecognizerIntent.RESULT_NO_MATCH, VerenuDictateContract.resultCode(code))
        }
        assertEquals(RecognizerIntent.RESULT_AUDIO_ERROR, VerenuDictateContract.resultCode("capture_failed"))
        assertEquals(RecognizerIntent.RESULT_SERVER_ERROR, VerenuDictateContract.resultCode("transcription_failed"))
        for (code in listOf("unauthorized", "busy", "not_ready", "invalid", "anything_new")) {
            assertEquals(code, RecognizerIntent.RESULT_CLIENT_ERROR, VerenuDictateContract.resultCode(code))
        }
    }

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
