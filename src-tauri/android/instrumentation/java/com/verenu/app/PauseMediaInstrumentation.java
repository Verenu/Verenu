package com.verenu.app;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Context;
import android.content.Intent;
import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import java.lang.reflect.Method;

/** Another player on the real Android audio focus, while another device wants this one quiet. */
public final class PauseMediaInstrumentation extends Instrumentation {
    /** Does what Android asks of a media player. */
    private static final class Player implements AudioManager.OnAudioFocusChangeListener {
        final AudioManager audio;
        final AudioFocusRequest request;
        volatile boolean playing;
        private volatile boolean resumes;

        Player(AudioManager audio, Handler handler) {
            this.audio = audio;
            request = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                .setAudioAttributes(new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE).build())
                .setWillPauseWhenDucked(true)
                .setOnAudioFocusChangeListener(this, handler).build();
        }
        void play() { playing = audio.requestAudioFocus(request) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED; }
        void pauseByHand() { playing = false; resumes = false; }
        @Override public void onAudioFocusChange(int change) {
            if (change == AudioManager.AUDIOFOCUS_GAIN) { if (resumes) playing = true; resumes = false; }
            else { resumes = playing && change != AudioManager.AUDIOFOCUS_LOSS; playing = false; }
        }
    }

    private Object application;
    private Method updatePause;

    @Override public void onCreate(Bundle arguments) { super.onCreate(arguments); start(); }

    @Override public void onStart() {
        Bundle outcome = new Bundle();
        int status = Activity.RESULT_CANCELED;
        HandlerThread thread = new HandlerThread("player");
        thread.start();
        Player player = null;
        AudioManager audio = null;
        try {
            if (!"ranchu".equals(Build.HARDWARE) && !"goldfish".equals(Build.HARDWARE)) {
                throw new AssertionError("This fixture only runs on an isolated emulator");
            }
            Context context = getTargetContext();
            Intent launch = context.getPackageManager().getLaunchIntentForPackage(context.getPackageName());
            startActivitySync(launch.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            application = context.getApplicationContext();
            updatePause = application.getClass().getMethod("updateMediaPause", boolean.class);
            audio = (AudioManager) context.getSystemService(Context.AUDIO_SERVICE);
            player = new Player(audio, new Handler(thread.getLooper()));

            player.play();
            expect(player, true, "The player starts");
            quiet(true);
            expect(player, false, "Playing media pauses");
            quiet(false);
            expect(player, true, "It resumes afterwards");

            player.pauseByHand();
            quiet(true);
            quiet(false);
            expect(player, false, "Media that was already paused stays paused");

            player.play();
            quiet(true);
            expect(player, false, "Playing media pauses again");
            player.pauseByHand();
            quiet(false);
            expect(player, false, "Media stopped by hand meanwhile stays stopped");

            player.play();
            quiet(true);
            expect(player, false, "Playing media pauses once more");
            player.play();
            expect(player, true, "Pressing play wins");
            quiet(false);
            expect(player, true, "The end does not touch it");

            audio.setMode(AudioManager.MODE_IN_COMMUNICATION);
            quiet(true);
            expect(player, true, "Nothing is paused during a call");
            quiet(false);
            outcome.putString("stream", "Pausing media passed");
            status = Activity.RESULT_OK;
        } catch (Throwable error) {
            outcome.putString("stream", "Pausing media failed: " + error.getClass().getSimpleName() + ": " + error.getMessage());
        } finally {
            if (audio != null) audio.setMode(AudioManager.MODE_NORMAL);
            if (player != null) audio.abandonAudioFocusRequest(player.request);
            thread.quitSafely();
        }
        finish(status, outcome);
    }

    private void quiet(boolean on) throws Exception { updatePause.invoke(application, on); }

    /** Long enough to notice a change that comes late and should not. */
    private void expect(Player player, boolean playing, String step) throws Exception {
        Thread.sleep(700);
        if (player.playing != playing) throw new AssertionError(step);
        Bundle update = new Bundle();
        update.putString("stream", step + "\n");
        sendStatus(0, update);
    }
}
