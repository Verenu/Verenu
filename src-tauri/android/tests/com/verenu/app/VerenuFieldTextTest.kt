package com.verenu.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VerenuFieldTextTest {
    private fun field(text: String?, start: Int, end: Int = start, hint: String? = null, showingHint: Boolean = false) =
        VerenuFieldText(text, hint, showingHint, start, end)

    @Test
    fun unreadableTextIsNeverRewritten() {
        val field = field(null, 5)
        assertFalse(field.canRewrite)
        assertFalse(field.edgesKnown(willRewrite = false))
    }

    @Test
    fun textCutByAndroidIsNeverRewritten() {
        assertFalse(field("a".repeat(100_000), 3).canRewrite)
        assertTrue(field("a".repeat(99_999), 3).canRewrite)
    }

    @Test
    fun hintReportedAsTextIsNotTreatedAsTypedText() {
        val field = field("Message", 0, hint = "Message")
        assertFalse(field.canRewrite)
        assertFalse(field.edgesKnown(willRewrite = false))
        val showing = field("Message", -1, hint = "Message", showingHint = true)
        assertTrue(showing.canRewrite)
        assertTrue(showing.edgesKnown(willRewrite = false))
        assertEquals("", showing.before)
    }

    @Test
    fun unknownCaretIsOnlyKnownWhenTheFieldIsRewritten() {
        val field = field("Hello", -1)
        assertEquals("Hello", field.left(200))
        assertTrue(field.edgesKnown(willRewrite = true))
        assertFalse(field.edgesKnown(willRewrite = false))
    }

    @Test
    fun sidesExcludeTheSelectionAndReportCuts() {
        val field = field("one two three", 7, 4)
        assertEquals("one ", field.left(200))
        assertEquals("two", field.selected(200))
        assertEquals(" three", field.right(200))
    }

    @Test
    fun cutsNeverSplitAnEmoji() {
        val field = field("\uD83D\uDE00ab|cd\uD83D\uDE00", 5)
        assertEquals("ab|", field.left(4))
        assertEquals("cd", field.right(3))
    }
}
