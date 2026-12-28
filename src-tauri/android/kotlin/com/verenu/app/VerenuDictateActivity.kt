package com.verenu.app

import android.Manifest
import android.app.Activity
import android.app.KeyguardManager
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.speech.RecognizerIntent
import android.util.Log
import android.view.MotionEvent
import android.view.View
import android.view.WindowManager
import android.widget.Button
import android.widget.ImageView
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import org.json.JSONObject
import kotlin.concurrent.thread

/**
 * Dictation for another app: approval, visible recording, text back in the result.
 * The contract for callers is in docs/ANDROID.md.
 */
class VerenuDictateActivity : ComponentActivity() {
    private companion object {
        const val TAG = "VerenuDictate"
        const val BACKEND_WAIT_MS = 15_000L
        const val POLL_WAIT_MS = 120
        const val MAX_FAILED_POLLS = 3
        // A tap aimed at the calling app must not land on Allow as the sheet appears.
        const val APPROVAL_GUARD_MS = 600L
    }

    private enum class Stage { PREPARING, APPROVAL, WAITING_FOR_FOCUS, RECORDING, PROCESSING, NOTICE }

    private lateinit var bridge: VerenuBridge
    private var stage = Stage.PREPARING
    private var caller: VerenuCaller? = null
    private var name = ""
    private var prompt: String? = null
    private var resumed = false
    // False until Android reports that the opening animation ended. The app that starts the
    // sheet picks that animation, so until then the sheet can have focus and be invisible.
    private var entered = false
    private var readyAt = 0L
    private var recordingSince = 0L
    private var ended = false
    // Read by the recording thread.
    @Volatile private var stopRequested = false
    @Volatile private var cancelRequested = false

    private val askForMicrophone = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) startWhenFocused() else notice(R.string.verenu_dictate_no_mic, "not_ready", "mic_unavailable")
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        if (Build.VERSION.SDK_INT >= 34) {
            overrideActivityTransition(OVERRIDE_TRANSITION_OPEN, 0, 0)
        } else {
            @Suppress("DEPRECATION")
            overridePendingTransition(0, 0)
        }
        if (Build.VERSION.SDK_INT >= 31) window.setHideOverlayWindows(true)
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        setContentView(R.layout.verenu_dictate)
        val root = findViewById<View>(R.id.verenu_dictate_root)
        ViewCompat.setOnApplyWindowInsetsListener(root) { view, insets ->
            val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
            view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
            insets
        }
        onBackPressedDispatcher.addCallback(this, object : OnBackPressedCallback(true) {
            override fun handleOnBackPressed() = secondary().performClick().let {}
        })
        bridge = VerenuBridge(this)

        val caller = VerenuCaller.of(this)
        this.caller = caller
        if (caller == null) return notice(R.string.verenu_dictate_unknown_app, "unauthorized")
        findViewById<ImageView>(R.id.verenu_dictate_icon).setImageDrawable(caller.icon)
        text(R.id.verenu_dictate_package, caller.packageName)
        if (!readRequest()) return notice(R.string.verenu_dictate_bad_request, "invalid")
        show(Stage.PREPARING, getString(R.string.verenu_dictate_starting_title))
        text(R.id.verenu_dictate_status, getString(R.string.verenu_dictate_preparing))
        buttons(R.string.verenu_action_cancel, { end("cancelled_by_user") })
        prepare(caller)
    }

    /** Reads the few extras that are honoured. A result must only ever go back to the caller. */
    private fun readRequest(): Boolean = try {
        prompt = VerenuDictateContract.prompt(intent.getStringExtra(RecognizerIntent.EXTRA_PROMPT))
        VerenuDictateContract.handles(intent.action) && !intent.hasExtra(RecognizerIntent.EXTRA_RESULTS_PENDINGINTENT)
    } catch (_: RuntimeException) {
        // The extras hold a class this app does not have.
        false
    }

    private fun prepare(caller: VerenuCaller) = thread(name = "verenu-dictate-prepare") {
        val answer = if (startBackend()) {
            pushCredentials()
            bridge.checkAppDictation(caller.digest, caller.label, caller.packageName)
        } else null
        runOnUiThread {
            if (ended) return@runOnUiThread
            name = answer?.optString("name").orEmpty()
            when {
                answer?.optBoolean("ok") != true || name.isEmpty() -> notice(R.string.verenu_dictate_failed, "internal")
                !answer.optBoolean("ready") -> showNotReady(answer.optString("reason"))
                answer.optBoolean("approved") -> startWhenAllowed()
                else -> askForApproval(caller)
            }
        }
    }

    /** The Rust side lives in MainActivity's process start, so a cold start needs that activity once. */
    private fun startBackend(): Boolean {
        if (bridge.getState() != null) return true
        runOnUiThread {
            if (!ended) startActivity(
                Intent(this, MainActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION)
                    .putExtra(MainActivity.EXTRA_BACKGROUND_START, true),
            )
        }
        val deadline = SystemClock.elapsedRealtime() + BACKEND_WAIT_MS
        while (!cancelRequested && SystemClock.elapsedRealtime() < deadline) {
            Thread.sleep(200L)
            if (bridge.getState() != null) return true
        }
        return false
    }

    /** Without the accessibility service nothing else hands the saved keys to Rust. */
    private fun pushCredentials() {
        if (getSystemService(KeyguardManager::class.java)?.isKeyguardLocked == true) return
        try {
            VerenuKeystore(this).pushAll(bridge)
        } catch (e: Exception) {
            Log.e(TAG, "keystore unavailable", e)
        }
    }

    private fun askForApproval(caller: VerenuCaller) {
        show(Stage.APPROVAL, getString(R.string.verenu_dictate_approve_title, name))
        text(R.id.verenu_dictate_status, getString(R.string.verenu_dictate_approve_text))
        text(R.id.verenu_dictate_prompt, prompt?.let { getString(R.string.verenu_dictate_prompt, name, it) })
        readyAt = SystemClock.uptimeMillis()
        buttons(
            R.string.verenu_dictate_not_now, { end("permission_required") },
            R.string.verenu_dictate_allow, { approve(caller) },
        )
        secondary().requestFocus()
    }

    private fun approve(caller: VerenuCaller) {
        show(Stage.PREPARING, getString(R.string.verenu_dictate_title, name))
        text(R.id.verenu_dictate_status, getString(R.string.verenu_dictate_preparing))
        buttons(R.string.verenu_action_cancel, { end("cancelled_by_user") })
        thread(name = "verenu-dictate-approve") {
            val saved = bridge.approveAppDictation(caller.digest, name)?.optBoolean("ok") == true
            runOnUiThread {
                if (ended) return@runOnUiThread
                if (saved) startWhenAllowed() else notice(R.string.verenu_dictate_not_saved, "internal")
            }
        }
    }

    private fun startWhenAllowed() {
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
            startWhenFocused()
        } else {
            askForMicrophone.launch(Manifest.permission.RECORD_AUDIO)
        }
    }

    private fun startWhenFocused() {
        stage = Stage.WAITING_FOR_FOCUS
        startIfFocused()
    }

    private fun startIfFocused() {
        val caller = caller ?: return
        if (ended || stage != Stage.WAITING_FOR_FOCUS || !entered || !resumed || !hasWindowFocus()) return
        show(Stage.RECORDING, getString(R.string.verenu_dictate_title, name))
        text(R.id.verenu_dictate_prompt, prompt?.let { getString(R.string.verenu_dictate_prompt, name, it) })
        text(R.id.verenu_dictate_status, getString(R.string.verenu_dictate_opening_mic))
        buttons(R.string.verenu_action_cancel, { end("cancelled_by_user") })
        thread(name = "verenu-dictate-record") { record(caller) }
    }

    private fun record(caller: VerenuCaller) {
        val started = bridge.startAppDictation(caller.digest, caller.packageName)
        val session = started?.optString("session").orEmpty()
        if (session.isEmpty()) {
            // Without an answer the microphone may still have opened.
            if (started == null) bridge.cancelAppDictation(caller.digest)
            val error = started?.optString("code").orEmpty().ifEmpty { "internal" }
            runOnUiThread { showFailure(error, started?.optString("reason").orEmpty()) }
            return
        }
        runOnUiThread { showRecording() }
        var seq = 0L
        var stopping = false
        var failedPolls = 0
        while (true) {
            if (cancelRequested) {
                bridge.cancelAppDictation(caller.digest)
                return
            }
            if (stopRequested && !stopping) {
                // Asked again after a failed request, or the microphone would stay open.
                stopping = bridge.stopAppDictation(caller.digest, session) != null
            }
            val status = bridge.appDictationStatus(caller.digest, session, seq, POLL_WAIT_MS)
            if (status == null) {
                failedPolls += 1
                if (failedPolls < MAX_FAILED_POLLS) continue
                bridge.cancelAppDictation(caller.digest)
                runOnUiThread { showFailure("internal", "") }
                return
            }
            failedPolls = 0
            seq = status.optLong("seq", seq)
            val state = status.optString("state")
            if ((state == "processing" || state == "done") &&
                !VerenuDictateContract.mayDeliver(Build.VERSION.SDK_INT, stopRequested)
            ) {
                bridge.cancelAppDictation(caller.digest)
                return runOnUiThread { notice(R.string.verenu_dictate_not_stopped, "capture_failed") }
            }
            when (state) {
                "recording" -> runOnUiThread { updateRecording(status.optDouble("level", 0.0).toFloat()) }
                "processing" -> {
                    stopping = true
                    runOnUiThread { showProcessing() }
                }
                "done" -> return runOnUiThread { deliver(status) }
                "cancelled" -> return runOnUiThread { end(status.optString("code", "cancelled_by_user")) }
                else -> return runOnUiThread { showFailure(status.optString("code").ifEmpty { "internal" }, "") }
            }
        }
    }

    private fun showRecording() {
        if (ended) return
        recordingSince = SystemClock.elapsedRealtime()
        show(Stage.RECORDING, getString(R.string.verenu_dictate_recording_title, name))
        findViewById<View>(R.id.verenu_dictate_meter).visibility = View.VISIBLE
        buttons(
            R.string.verenu_action_cancel, { end("cancelled_by_user") },
            R.string.verenu_action_stop, { stopRequested = true; showProcessing() },
        )
        updateRecording(0f)
    }

    private fun updateRecording(level: Float) {
        if (ended || stage != Stage.RECORDING) return
        val seconds = (SystemClock.elapsedRealtime() - recordingSince) / 1000
        text(R.id.verenu_dictate_status, null)
        findViewById<TextView>(R.id.verenu_dictate_time).text =
            getString(R.string.verenu_dictate_time, seconds / 60, seconds % 60)
        findViewById<VerenuLevelView>(R.id.verenu_dictate_level).push(level)
    }

    private fun showProcessing() {
        if (ended || stage == Stage.PROCESSING) return
        show(Stage.PROCESSING, getString(R.string.verenu_dictate_title, name))
        text(R.id.verenu_dictate_status, getString(R.string.verenu_dictate_processing))
        buttons(R.string.verenu_action_cancel, { end("cancelled_by_user") })
    }

    private fun showNotReady(reason: String) {
        val message = when (reason) {
            "consent_required" -> R.string.verenu_dictate_no_terms
            "mic_unavailable" -> R.string.verenu_dictate_no_input
            else -> R.string.verenu_dictate_not_set_up
        }
        notice(message, "not_ready", reason, offerVerenu = reason != "mic_unavailable")
    }

    private fun showFailure(error: String, reason: String) {
        when (error) {
            "not_ready" -> showNotReady(reason)
            "busy" -> notice(R.string.verenu_dictate_busy, error)
            "permission_required", "revoked" -> end(error)
            "too_short", "too_quiet", "no_speech" -> notice(R.string.verenu_dictate_nothing_heard, error)
            "capture_failed" -> notice(R.string.verenu_dictate_no_input, error)
            "transcription_failed" -> notice(R.string.verenu_dictate_not_transcribed, error)
            else -> notice(R.string.verenu_dictate_failed, error)
        }
    }

    private fun notice(message: Int, error: String, reason: String = "", offerVerenu: Boolean = false) {
        if (ended) return
        show(Stage.NOTICE, getString(R.string.verenu_dictate_notice_title))
        text(R.id.verenu_dictate_status, getString(message))
        // Set now, so the caller learns the reason however the sheet closes.
        setResult(VerenuDictateContract.resultCode(error), failure(error, reason))
        if (offerVerenu) {
            buttons(R.string.verenu_dictate_close, { end(error, reason) }, R.string.verenu_dictate_open_verenu, {
                startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                end(error, reason)
            })
        } else {
            buttons(R.string.verenu_dictate_close, { end(error, reason) })
        }
    }

    private fun failure(error: String, reason: String): Intent =
        Intent().putExtra(VerenuDictateContract.EXTRA_ERROR, error).apply {
            if (reason.isNotEmpty()) putExtra(VerenuDictateContract.EXTRA_REASON, reason)
        }

    private fun deliver(status: JSONObject) {
        if (ended) return
        ended = true
        val text = status.optString("text")
        setResult(
            Activity.RESULT_OK,
            Intent()
                .putStringArrayListExtra(RecognizerIntent.EXTRA_RESULTS, arrayListOf(text))
                .putExtra(VerenuDictateContract.EXTRA_TEXT, text),
        )
        finish()
    }

    private fun end(error: String, reason: String = "") {
        if (ended) return
        ended = true
        cancelRequested = true
        setResult(VerenuDictateContract.resultCode(error), failure(error, reason))
        finish()
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        startIfFocused()
    }

    // Also runs when the screen turns off.
    override fun onPause() {
        resumed = false
        if (stage == Stage.RECORDING) end("cancelled_by_user")
        super.onPause()
    }

    // Shown again later means another opening animation.
    override fun onStop() {
        entered = false
        super.onStop()
    }

    override fun onEnterAnimationComplete() {
        super.onEnterAnimationComplete()
        entered = true
        readyAt = SystemClock.uptimeMillis()
        startIfFocused()
    }

    override fun onDestroy() {
        ended = true
        cancelRequested = true
        super.onDestroy()
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (!hasFocus) return
        readyAt = SystemClock.uptimeMillis()
        startIfFocused()
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (!entered) return true
        val covered = VerenuDictateContract.isCovered(event.flags)
        val inFront = resumed && hasWindowFocus()
        if (stage == Stage.APPROVAL && (covered || !inFront || event.downTime - readyAt < APPROVAL_GUARD_MS)) return true
        if (stage == Stage.RECORDING && covered && !VerenuDictateContract.hidesOverlays(Build.VERSION.SDK_INT)) {
            end("cancelled_by_user")
            return true
        }
        return super.dispatchTouchEvent(event)
    }

    private fun show(next: Stage, title: String) {
        stage = next
        text(R.id.verenu_dictate_title, title)
        findViewById<View>(R.id.verenu_dictate_meter).visibility = View.GONE
        findViewById<View>(R.id.verenu_dictate_icon).visibility = if (caller == null) View.GONE else View.VISIBLE
    }

    private fun text(id: Int, value: String?) = findViewById<TextView>(id).run {
        visibility = if (value == null) View.GONE else View.VISIBLE
        if (text.toString() != value.orEmpty()) text = value
    }

    private fun secondary(): Button = findViewById(R.id.verenu_dictate_secondary)

    private fun buttons(
        secondaryLabel: Int,
        onSecondary: () -> Unit,
        primaryLabel: Int? = null,
        onPrimary: () -> Unit = {},
    ) {
        secondary().run {
            setText(secondaryLabel)
            setOnClickListener { onSecondary() }
        }
        findViewById<Button>(R.id.verenu_dictate_primary).run {
            visibility = if (primaryLabel == null) View.GONE else View.VISIBLE
            primaryLabel?.let(::setText)
            setOnClickListener { onPrimary() }
        }
    }
}
