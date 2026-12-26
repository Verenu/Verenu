package com.verenu.app

/** What an accessibility node tells about the text around its caret. */
internal class VerenuFieldText(
    text: String?,
    hint: String?,
    showingHint: Boolean,
    selectionStart: Int,
    selectionEnd: Int,
) {
    // Web views can report the hint as if it were typed text.
    private val looksLikeHint = !showingHint && !text.isNullOrEmpty() && text == hint
    private val readable = showingHint || (text != null && !looksLikeHint)
    private val selectionKnown = showingHint || selectionStart >= 0
    private val truncated = text != null && text.length >= MAX_ACCESSIBLE_TEXT

    val before: String = if (showingHint) "" else text ?: ""
    val from: Int
    val to: Int

    init {
        val start = if (showingHint) 0 else selectionStart.takeIf { it >= 0 } ?: before.length
        val end = if (showingHint) 0 else selectionEnd.takeIf { it >= 0 } ?: start
        from = minOf(start, end).coerceIn(0, before.length)
        to = maxOf(start, end).coerceIn(0, before.length)
    }

    /**
     * ACTION_SET_TEXT replaces the whole field. That is only safe when the whole
     * text is known: Android cuts what it reports at 100,000 characters.
     */
    val canRewrite: Boolean = readable && !truncated

    /** Without a known caret the text goes to the end, but only a rewrite can promise that. */
    fun edgesKnown(willRewrite: Boolean): Boolean = readable && (selectionKnown || willRewrite)

    fun left(limit: Int): String =
        before.substring(0, from).takeLast(limit).let { if (it.isNotEmpty() && it[0].isLowSurrogate()) it.drop(1) else it }

    fun right(limit: Int): String =
        before.substring(to).take(limit).let { if (it.isNotEmpty() && it.last().isHighSurrogate()) it.dropLast(1) else it }

    fun selected(limit: Int): String = before.substring(from, to).take(limit)


    companion object {
        const val MAX_ACCESSIBLE_TEXT = 100_000
    }
}
