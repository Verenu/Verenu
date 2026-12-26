package com.verenu.app

import android.app.Activity
import android.speech.RecognizerIntent
import android.view.MotionEvent

/** What other apps can rely on when they ask Verenu to dictate. See docs/ANDROID.md. */
internal object VerenuDictateContract {
    const val ACTION_DICTATE = "com.verenu.app.action.DICTATE"
    const val EXTRA_TEXT = "com.verenu.app.extra.TEXT"
    const val EXTRA_ERROR = "com.verenu.app.extra.ERROR"
    const val EXTRA_REASON = "com.verenu.app.extra.REASON"

    private const val MAX_PROMPT_CHARS = 120
    private const val MAX_NAME_CHARS = 40

    fun handles(action: String?): Boolean =
        action == ACTION_DICTATE || action == RecognizerIntent.ACTION_RECOGNIZE_SPEECH

    /** The standard RecognizerIntent result for one of Verenu's own codes. */
    fun resultCode(error: String): Int = when (error) {
        "permission_required", "cancelled_by_user", "cancelled_by_app", "client_gone", "revoked" ->
            Activity.RESULT_CANCELED
        "too_short", "too_quiet", "no_speech" -> RecognizerIntent.RESULT_NO_MATCH
        "capture_failed" -> RecognizerIntent.RESULT_AUDIO_ERROR
        "transcription_failed", "internal" -> RecognizerIntent.RESULT_SERVER_ERROR
        else -> RecognizerIntent.RESULT_CLIENT_ERROR
    }

    /** Only Android 12 and later can hide other apps' windows over the sheet. */
    fun hidesOverlays(sdk: Int): Boolean = sdk >= 31

    /** A recording that ended by itself behind another app's window must not send text. */
    fun mayDeliver(sdk: Int, userTappedStop: Boolean): Boolean = userTappedStop || hidesOverlays(sdk)

    fun isCovered(touchFlags: Int): Boolean =
        touchFlags and (MotionEvent.FLAG_WINDOW_IS_OBSCURED or MotionEvent.FLAG_WINDOW_IS_PARTIALLY_OBSCURED) != 0

    /** The app's label without what Rust refuses. Rust has the last word on the name that is shown. */
    fun label(raw: String): String = plainText(raw.replace('·', ' '), MAX_NAME_CHARS).orEmpty()

    fun prompt(raw: String?): String? = plainText(raw, MAX_PROMPT_CHARS)

    /** One line without invisible or direction-changing characters, or null if nothing is left. */
    private fun plainText(raw: String?, maxChars: Int): String? {
        val visible = StringBuilder()
        raw?.take(maxChars * 8)?.codePoints()?.forEach { point ->
            when {
                Character.isWhitespace(point) || Character.isSpaceChar(point) -> visible.append(' ')
                !isHidden(point) -> visible.appendCodePoint(point)
            }
        }
        val line = visible.trim().replace(Regex(" +"), " ")
        if (line.isEmpty()) return null
        if (line.codePointCount(0, line.length) <= maxChars) return line
        return line.substring(0, line.offsetByCodePoints(0, maxChars - 1)).trimEnd() + "…"
    }

    // The character class of MISLEADING_NAME in src-tauri/src/app_access.rs.
    private fun isHidden(point: Int): Boolean = when (Character.getType(point).toByte()) {
        Character.CONTROL, Character.FORMAT, Character.SURROGATE, Character.PRIVATE_USE, Character.UNASSIGNED -> true
        else -> point in 0xFE00..0xFE0F || point in 0x180B..0x180F || point in 0xE0000..0xE0FFF ||
            point in intArrayOf(0x034F, 0x115F, 0x1160, 0x17B4, 0x17B5, 0x2800, 0x3164, 0xFFA0)
    }
}
