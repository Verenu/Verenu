package com.verenu.app

import android.content.Context
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Handler
import android.os.Looper
import android.util.Log

/**
 * Pauses what plays by borrowing audio focus, the way a navigation prompt does. The apps pause and
 * resume by themselves, so nothing starts that was already paused, or that was paused meanwhile.
 */
internal class VerenuMediaPause(
    private val mayBeInCall: () -> Boolean,
    private val takeFocus: () -> Boolean,
    private val giveBackFocus: () -> Unit,
) {
    private var holding = false

    @Synchronized
    fun update(pause: Boolean) {
        if (pause == holding) return
        if (!pause) {
            holding = false
            giveBackFocus()
        } else if (!mayBeInCall()) {
            // A call holds the focus itself, and taking it would put the call on hold.
            holding = takeFocus()
        }
    }

    /** Someone pressed play. It is theirs until the next dictation. */
    @Synchronized
    fun lost() {
        if (!holding) return
        holding = false
        giveBackFocus()
    }

    companion object {
        fun forDevice(context: Context): VerenuMediaPause {
            val audio = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
            lateinit var media: VerenuMediaPause
            val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
                .setAudioAttributes(
                    AudioAttributes.Builder()
                        .setUsage(AudioAttributes.USAGE_MEDIA)
                        .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                        .build(),
                )
                .setOnAudioFocusChangeListener(
                    // A short loss, such as a notification or a call, comes back. Letting go then would resume too early.
                    { change -> if (change == AudioManager.AUDIOFOCUS_LOSS) media.lost() },
                    Handler(Looper.getMainLooper()),
                )
                .build()
            media = VerenuMediaPause(
                mayBeInCall = {
                    audio.mode != AudioManager.MODE_NORMAL || audio.activeRecordingConfigurations.isNotEmpty()
                },
                takeFocus = {
                    val granted = audio.requestAudioFocus(request) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
                    if (!granted) Log.i("VerenuMediaPause", "Audio focus was refused, so sound is only muted")
                    granted
                },
                giveBackFocus = { audio.abandonAudioFocusRequest(request) },
            )
            return media
        }
    }
}
