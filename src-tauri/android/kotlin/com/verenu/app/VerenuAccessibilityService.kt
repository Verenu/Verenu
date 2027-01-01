package com.verenu.app

import android.accessibilityservice.AccessibilityService
import android.animation.ValueAnimator
import android.app.KeyguardManager
import android.content.BroadcastReceiver
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.PixelFormat
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.View
import android.view.WindowManager
import android.view.accessibility.AccessibilityEvent
import android.view.accessibility.AccessibilityNodeInfo
import android.view.accessibility.AccessibilityWindowInfo
import android.widget.Toast
import androidx.core.content.ContextCompat
import com.verenu.app.VerenuPillPlacement.Box
import com.verenu.app.VerenuPillPlacement.Spot
import kotlin.math.roundToInt

class VerenuAccessibilityService : AccessibilityService(), VerenuOverlayView.Listener {

    companion object {
        private const val IME_SETTLE_MS = 40L
        private const val CONTEXT_CHARS = 200
        /** A throw lands where the pill would be after this many seconds at the speed it was let go. */
        private const val THROW_S = 0.14f
        private const val SINK_MS = 160L
        /** How long the pill shows that the sound is back. */
        private const val HEARD_MS = 800L
        private const val SNOOZE_MS = 15L * 60_000L
        private const val FIELD_LOOKUP_MS = 100L
        private const val FIELD_FORGET_MS = 1_000L
        private const val PLACEMENT_SYNC_MAX_AGE_MS = 750L
        private const val PLACEMENT_PREFS = "verenu_pill_placement"
        private const val PREF_POSITION = "position"
        private const val PREF_DOCK_POSITION = "dock_position"
        private const val PREF_COVER_MIC = "cover_keyboard_mic"
        private val BROWSER_URL_BAR_IDS = mapOf(
            "com.android.chrome" to listOf("url_bar"),
            "com.chrome.beta" to listOf("url_bar"),
            "com.chrome.dev" to listOf("url_bar"),
            "com.chrome.canary" to listOf("url_bar"),
            "com.brave.browser" to listOf("url_bar"),
            "com.microsoft.emmx" to listOf("url_bar"),
            "com.vivaldi.browser" to listOf("url_bar"),
            "com.kiwibrowser.browser" to listOf("url_bar"),
            "com.opera.browser" to listOf("url_bar", "url_field"),
            "com.sec.android.app.sbrowser" to listOf("location_bar_edit_text"),
            "org.mozilla.firefox" to listOf("mozac_browser_toolbar_url_view"),
            "org.mozilla.firefox_beta" to listOf("mozac_browser_toolbar_url_view"),
            "org.mozilla.fenix" to listOf("mozac_browser_toolbar_url_view"),
            "com.duckduckgo.mobile.android" to listOf("omnibarTextInput"),
        )

        internal fun hostFromAddressText(raw: String): String {
            val text = raw.trim().lowercase()
            if (text.isEmpty() || text.any { it.isWhitespace() }) return ""
            val host = text.substringAfter("://").substringBefore('/').substringBefore('?')
                .substringBefore('#').substringAfterLast('@').substringBefore(':')
                .removePrefix("www.")
            return if (host.contains('.')) host else ""
        }

        private val MIC_LABEL = Regex("voice|dictat|microphone|speech|\\bmic\\b", RegexOption.IGNORE_CASE)
        private val MIC_EXCLUDE = Regex("permission|settings|language|\\bsend\\b", RegexOption.IGNORE_CASE)
        const val TAG = "VerenuA11y"
        const val POLL_VISIBLE_MS = 250L
        const val POLL_IDLE_MS = 2000L
        const val POLL_MUTING_MS = 100L
        const val INSERT_RETRY_MS = 2000L
        const val PENDING_MAX_AGE_MS = 60_000L
        const val BACKEND_LAUNCH_COOLDOWN_MS = 20_000L
        const val BACKEND_START_WAIT_MS = 12_000L
        const val HIDE_DEBOUNCE_MS = 450L
        const val MIC_MISS_RETRY_MS = 120L
        const val BROWSER_SITE_TTL_MS = 10L * 60_000L
        const val BROWSER_SCAN_INTERVAL_MS = 1_500L
        const val POLL_RECORDING_MS = 60L
        const val INSERT_ATTEMPT_MS = 350L
        const val INSERT_WAIT_FOR_FIELD_MS = 6_000L
        const val INSERT_GIVE_UP_MS = 12_000L

        /** The service that is running in this process, if the user turned it on. */
        @Volatile private var running: VerenuAccessibilityService? = null

        /** How long the pill stays hidden after it was dropped on the hide area. */
        fun hiddenForMs(): Long =
            ((running?.snoozedUntilMs ?: 0L) - SystemClock.elapsedRealtime()).coerceAtLeast(0L)

        fun showHiddenPill() {
            running?.let { service -> service.mainHandler.post { service.endSnooze() } }
        }

        /** Where the pill is on the screen, for the app's own pages to keep clear of it. Null while it is hidden. */
        internal fun pillOnScreen(): Box? {
            val service = running ?: return null
            val view = service.overlay?.takeIf { it.isAttachedToWindow } ?: return null
            return service.capsule(view).takeUnless { it.empty }
        }

        private const val NO_ANSWER = "Verenu did not answer. Try again."

        /** What the app says went wrong. [fallback] is for when it says nothing, which is never the network. */
        internal fun failureReason(reported: String?, fallback: String): String =
            reported?.trim()?.ifEmpty { null } ?: fallback

        internal fun nextPollDelayMs(
            recording: Boolean,
            audioMuteActive: Boolean,
            overlayAttached: Boolean,
            syncMutingEnabled: Boolean,
        ): Long = when {
            recording -> POLL_RECORDING_MS
            audioMuteActive || overlayAttached -> POLL_VISIBLE_MS
            syncMutingEnabled -> POLL_MUTING_MS
            else -> POLL_IDLE_MS
        }

        fun isServiceEnabled(context: Context): Boolean {
            val expected = "${context.packageName}/${VerenuAccessibilityService::class.java.name}"
            val enabled = Settings.Secure.getString(
                context.contentResolver,
                Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES,
            ) ?: return false
            return enabled.split(':').any { it.equals(expected, ignoreCase = true) }
        }
    }

    private lateinit var bridge: VerenuBridge
    private lateinit var keystore: VerenuKeystore
    private lateinit var windowManager: WindowManager
    private var overlay: VerenuOverlayView? = null
    private var overlayAttached = false

    private var worker: HandlerThread? = null
    private var poller: Handler? = null
    @Volatile private var audioMuteActive = false
    private var requestWorker: HandlerThread? = null
    private var requester: Handler? = null
    private val mainHandler = Handler(Looper.getMainLooper())
    private val imeVisibilityCheck = Runnable { refreshKeyboardVisibilityFromWindows() }

    @Volatile private var keyboardVisible = false
    @Volatile private var hasEditableFocus = false
    @Volatile private var foregroundPackage = ""
    @Volatile private var supportsSetText = false
    @Volatile private var deviceLocked = false

    @Volatile private var overlayState = VerenuOverlayView.State.IDLE
    private enum class ErrorAction {
        RETRY_START,
        RETRY_STOP,
        RETRY_CANCEL,
        RETRY_TRANSCRIPTION,
        RETRY_INSERTION,
        DISMISS,
    }
    @Volatile private var errorAction = ErrorAction.RETRY_TRANSCRIPTION
    @Volatile private var stopRequestInFlight = false
    @Volatile private var cancelRequestInFlight = false
    @Volatile private var lastSeenPendingSeq = -1L
    @Volatile private var lastInsertAttemptMs = 0L
    @Volatile private var lastInsertedSeq = -1L
    @Volatile private var lastInsertedStrategy = "direct_accessibility"
    @Volatile private var lastInsertedPackage = ""
    @Volatile private var lastInsertionAckAttemptMs = 0L
    @Volatile private var errorShownAtMs = 0L

    /** Who keeps this phone silent, as the app last said. On the main thread. */
    private var mutedBy: String? = null
    /** The sound was turned back on just now. */
    private var heard = false
    /** When the app answered that. A state read before then still names the device. */
    @Volatile private var unmuteAnsweredAtMs = 0L

    /** When the app answered the last retry. A state read before that knows nothing about it. */
    @Volatile private var retryAnsweredAtMs = 0L
    @Volatile private var backendRecording = false
    @Volatile private var lastBackendLaunchMs = 0L
    private var overlayParams: WindowManager.LayoutParams? = null
    private var hideArea: VerenuHideArea? = null
    private lateinit var notices: VerenuPillNotices

    /** Where the pill rests, and where it is on its way there. */
    private var spot: Spot? = null
    private val motion = VerenuPillMotion(::applyWindow)
    private var fieldBounds: Box? = null
    private var fieldBoundsAtMs = 0L
    private var belowField = false
    private var besideField = false
    @Volatile private var pillPosition = VerenuPillPlacement.DEFAULT_POSITION
    @Volatile private var pillDockPosition = VerenuPillPlacement.DEFAULT_DOCK_POSITION
    @Volatile private var coverKeyboardMic = true
    @Volatile private var hidePillOffline = true
    private val pendingPlacementSaves = java.util.concurrent.atomic.AtomicInteger(0)
    @Volatile private var lastPlacementSyncMs = 0L
    private var coverBounds: android.graphics.Rect? = null
    private var lastCoverState = ""
    private var coverSizePx = 0

    @Volatile private var snoozedUntilMs = 0L
    private var dragging = false
    private var hideZone: VerenuHideZone? = null
    private var hideHit = VerenuHideZone.Hit.OUTSIDE
    private var dragFrom = Box(0, 0, 0, 0)
    private var talkingByHold = false
    private val retryReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (overlayState == VerenuOverlayView.State.ERROR) onPillRetry()
        }
    }
    @Volatile private var online = true
    private var netCallback: android.net.ConnectivityManager.NetworkCallback? = null
    private var micCache: android.graphics.Rect? = null
    private var micCacheKey: android.graphics.Rect? = null
    private var micCacheAtMs = 0L
    @Volatile private var appearanceMode = "system"
    @Volatile private var backendWasUp = false

    /** The next thing on the screen can be the lock screen, where no name belongs. */
    @Volatile private var screenOff = false
    private val screenReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            val alone = mutedAlone()
            screenOff = true
            if (alone || overlay == null) hideOverlay(atOnce = true)
        }
    }

    override fun onServiceConnected() {
        bridge = VerenuBridge(this)
        windowManager = getSystemService(WINDOW_SERVICE) as WindowManager
        notices = VerenuPillNotices(this)
        running = this
        ContextCompat.registerReceiver(
            this, retryReceiver, IntentFilter(VerenuPillNotices.ACTION_RETRY), ContextCompat.RECEIVER_NOT_EXPORTED,
        )
        ContextCompat.registerReceiver(
            this, screenReceiver, IntentFilter(Intent.ACTION_SCREEN_OFF), ContextCompat.RECEIVER_NOT_EXPORTED,
        )
        deviceLocked = isDeviceLocked()
        loadPlacementPrefs()
        try {
            keystore = VerenuKeystore(this)
        } catch (e: Exception) {
            Log.e(TAG, "keystore unavailable at connect", e)
        }
        worker = HandlerThread("verenu-bridge-poll").apply { start() }
        poller = Handler(worker!!.looper)
        requestWorker = HandlerThread("verenu-bridge-request").apply { start() }
        requester = Handler(requestWorker!!.looper)
        // Credential hydration performs authenticated loopback I/O. Keep it
        // off Android's accessibility callback thread; Android will throw
        // NetworkOnMainThreadException here on recent releases.
        if (deviceLocked) {
            requester?.post { bridge.clearCredentials() }
        } else {
            hydrateCredentials()
        }
        schedulePoll(0L)
        requester?.post { ensureBackendRunning(waitMs = 0L) }
        startConnectivityWatch()
        Log.i(TAG, "connected")
    }

    override fun onUnbind(intent: Intent?): Boolean {
        stopConnectivityWatch()
        if (running === this) running = null
        try {
            unregisterReceiver(retryReceiver)
            unregisterReceiver(screenReceiver)
        } catch (_: IllegalArgumentException) {
            // It never connected.
        }
        mainHandler.removeCallbacks(imeVisibilityCheck)
        mainHandler.removeCallbacks(endError)
        mainHandler.removeCallbacks(endSnoozeLater)
        poller?.removeCallbacksAndMessages(null)
        requester?.removeCallbacksAndMessages(null)
        requester?.post {
            if (::bridge.isInitialized) {
                bridge.clearCredentials()
                bridge.invalidate()
            }
        }
        worker?.quitSafely()
        requestWorker?.quitSafely()
        worker = null
        requestWorker = null
        hideOverlay()
        if (::bridge.isInitialized) bridge.invalidate()
        return super.onUnbind(intent)
    }

    override fun onInterrupt() {
        mainHandler.removeCallbacks(imeVisibilityCheck)
        hideOverlay()
    }

    override fun dump(fd: java.io.FileDescriptor?, writer: java.io.PrintWriter, args: Array<out String>?) {
        writer.println("keyboardVisible=$keyboardVisible editable=$hasEditableFocus attached=$overlayAttached state=$overlayState")
        writer.println("position=$pillPosition dock=$pillDockPosition cover=$coverKeyboardMic coverBounds=$coverBounds")
        writer.println("hideOffline=$hidePillOffline online=$online snoozeLeftMs=${hiddenForMs()} backendUp=$backendWasUp")
        writer.println("spot=$spot field=$fieldBounds hide=$hideHit ${overlay?.debugDescribe() ?: "no pill"}")
        writer.println("mutedBy=${mutedBy != null} alone=${mutedAlone()} heard=$heard")
        writer.println("shouldShow=${shouldShowOverlay()} placementSyncAgeMs=${SystemClock.elapsedRealtime() - lastPlacementSyncMs}")
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {
        if (event == null) return
        val pkg = event.packageName?.toString() ?: ""
        val imePackage = defaultImePackage()
        if (Log.isLoggable(TAG, Log.DEBUG)) {
            Log.d(TAG, "event type=${AccessibilityEvent.eventTypeToString(event.eventType)} pkg=$pkg ime=$imePackage")
        }
        foregroundPackage = VerenuFocusPackages.eventTarget(
            foregroundPackage, pkg, event.eventType == AccessibilityEvent.TYPE_VIEW_FOCUSED,
            packageName, imePackage,
        )
        if (event.eventType == AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED) {
            refreshForegroundPackage(imePackage)
        }
        if (pkg == foregroundPackage && BROWSER_URL_BAR_IDS.containsKey(pkg) &&
            (event.eventType == AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED ||
                event.eventType == AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED ||
                event.eventType == AccessibilityEvent.TYPE_VIEW_FOCUSED)
        ) {
            rememberBrowserDomain(pkg)
        }
        when (event.eventType) {
            AccessibilityEvent.TYPE_VIEW_FOCUSED -> {
                val node = event.source
                try {
                    val editable = node?.isEditable == true && node.isPassword.not()
                    if (!editable && !VerenuFocusPackages.isInsertionField(pkg, imePackage)) return
                    hasEditableFocus = editable
                    if (editable) {
                        val owner = node?.packageName?.toString().orEmpty()
                        if (VerenuFocusPackages.isAppWindow(owner, packageName, imePackage)) {
                            foregroundPackage = owner
                        }
                    }
                    supportsSetText = editable &&
                        node?.actionList?.any { it.id == AccessibilityNodeInfo.ACTION_SET_TEXT } == true
                    if (editable) onKeyboardChanged(true)
                    refreshOverlayVisibility()
                } finally {
                    node?.recycle()
                }
            }
            AccessibilityEvent.TYPE_VIEW_TEXT_SELECTION_CHANGED,
            AccessibilityEvent.TYPE_VIEW_TEXT_CHANGED,
            -> {
            }
            AccessibilityEvent.TYPE_WINDOW_STATE_CHANGED -> {
                if (pkg.isNotEmpty() && pkg == imePackage) {
                    onKeyboardChanged(true)
                } else if (pkg != packageName) {
                    val node = findInputFocus()
                    val editable = node?.isEditable == true && node.isPassword.not()
                    node?.recycle()
                    if (editable || !keyboardVisible) hasEditableFocus = editable
                }
            }
        }
        if (event.eventType == AccessibilityEvent.TYPE_WINDOWS_CHANGED) noteKeyboardLeaving()
        scheduleKeyboardVisibilityCheck()
    }

    private var keyboardStood = false
    private var keyboardLeaving = false

    /**
     * The pill leaves as the keyboard starts to slide away. The window itself goes
     * much later, and until then the pill would float over the app on its own.
     */
    private fun noteKeyboardLeaving() {
        if (!overlayAttached) return
        val stands = imeBoundsPx() != null && !imeIsSliding()
        if (stands) {
            keyboardStood = true
            if (!keyboardLeaving) return
            keyboardLeaving = false
            refreshOverlayVisibility()
        } else if (keyboardStood && !keyboardLeaving) {
            keyboardLeaving = true
            if (!shouldShowOverlay()) hideOverlay()
        }
    }

    private fun scheduleKeyboardVisibilityCheck() {
        mainHandler.removeCallbacks(imeVisibilityCheck)
        mainHandler.postDelayed(imeVisibilityCheck, if (keyboardVisible && !overlayAttached) 16L else 100L)
    }

    private fun defaultImePackage(): String? = Settings.Secure.getString(
        contentResolver,
        Settings.Secure.DEFAULT_INPUT_METHOD,
    )?.substringBefore('/')

    private fun refreshForegroundPackage(imePackage: String?) {
        val interactiveWindows = windows
        try {
            for (window in interactiveWindows) {
                if (window.type != AccessibilityWindowInfo.TYPE_APPLICATION || !window.isFocused) continue
                val root = window.root ?: continue
                try {
                    val owner = root.packageName?.toString().orEmpty()
                    if (VerenuFocusPackages.isAppWindow(owner, packageName, imePackage)) {
                        foregroundPackage = owner
                    }
                } finally {
                    root.recycle()
                }
            }
        } finally {
            interactiveWindows.forEach { it.recycle() }
        }
    }

    private fun isDeviceLocked(): Boolean =
        (getSystemService(KEYGUARD_SERVICE) as? KeyguardManager)?.isKeyguardLocked == true

    private fun hydrateCredentials() {
        requester?.post {
            try {
                if (::keystore.isInitialized && !isDeviceLocked()) keystore.pushAll(bridge)
            } catch (e: Exception) {
                Log.e(TAG, "keystore hydration failed", e)
            }
        }
    }

    private fun syncDeviceLockState() {
        val locked = isDeviceLocked()
        if (locked == deviceLocked) return
        deviceLocked = locked
        if (locked) {
            runOnBridge {
                bridge.cancelRecording()
                bridge.clearCredentials()
            }
            mainHandler.post {
                stopDictationService()
                setOverlayState(VerenuOverlayView.State.IDLE)
                hideOverlay(atOnce = true)
            }
        } else {
            hydrateCredentials()
        }
    }

    private fun findInputFocus(
        budget: VerenuInsertionBudget = VerenuInsertionBudget(SystemClock::elapsedRealtime, 350L),
    ): AccessibilityNodeInfo? {
        val direct = findFocus(AccessibilityNodeInfo.FOCUS_INPUT)
        if (direct != null && direct.isEditable) return direct
        direct?.recycle()
        if (budget.expired) return null
        val root = rootInActiveWindow ?: return null
        var nodesLeft = 64
        fun walk(node: AccessibilityNodeInfo): AccessibilityNodeInfo? {
            if (budget.expired || nodesLeft-- <= 0) return null
            if (node.isFocused && node.isEditable) return AccessibilityNodeInfo.obtain(node)
            for (i in 0 until node.childCount) {
                if (budget.expired || nodesLeft <= 0) return null
                val child = node.getChild(i) ?: continue
                val found = try { walk(child) } finally { child.recycle() }
                if (found != null) return found
            }
            return null
        }
        return try { walk(root) } finally { root.recycle() }
    }

    private fun refreshKeyboardVisibilityFromWindows() {
        val imeVisible = try {
            windows.any {
                it.type == android.view.accessibility.AccessibilityWindowInfo.TYPE_INPUT_METHOD
            }
        } catch (e: Exception) {
            Log.w(TAG, "IME window state unavailable", e)
            return
        }
        if (imeVisible && (!keyboardVisible || !hasEditableFocus)) {
            val node = findInputFocus()
            val editable = node?.isEditable == true && node.isPassword.not()
            supportsSetText = editable &&
                node?.actionList?.any { it.id == AccessibilityNodeInfo.ACTION_SET_TEXT } == true
            node?.recycle()
            if (editable) {
                hasEditableFocus = true
                if (!keyboardVisible) {
                    onKeyboardChanged(true)
                } else {
                    runOnBridge { bridge.postFocus(true, true) }
                    refreshOverlayVisibility()
                }
            }
        } else if (!imeVisible && !isDictationActive()) {
            if (keyboardVisible) onKeyboardChanged(false) else refreshOverlayVisibility()
        }
        noteKeyboardLeaving()
        if (keyboardVisible) {
            if (overlayAttached) applyOverlayPresentation() else refreshOverlayVisibility()
            mainHandler.postDelayed(imeVisibilityCheck, if (overlayAttached) 60L else 30L)
        }
    }

    private fun onKeyboardChanged(visible: Boolean) {
        if (Log.isLoggable(TAG, Log.DEBUG)) Log.d(TAG, "keyboardChanged visible=$visible editable=$hasEditableFocus")
        if (keyboardVisible == visible && visible) return
        keyboardVisible = visible
        keyboardStood = false
        keyboardLeaving = false
        if (!visible) hasEditableFocus = false
        runOnBridge { bridge.postFocus(visible, hasEditableFocus) }
        refreshOverlayVisibility()
        if (visible) refreshPlacementSettings()
    }

    private fun applyPlacementSettings(snapshot: BridgeStateSnapshot) {
        lastPlacementSyncMs = SystemClock.elapsedRealtime()
        val placementChanged = pendingPlacementSaves.get() == 0 &&
            (snapshot.pillPosition != pillPosition ||
                snapshot.pillDockPosition != pillDockPosition ||
                snapshot.coverKeyboardMic != coverKeyboardMic)
        if (!placementChanged &&
            snapshot.appearanceMode == appearanceMode &&
            snapshot.hidePillOffline == hidePillOffline
        ) {
            return
        }
        if (placementChanged) {
            coverKeyboardMic = snapshot.coverKeyboardMic
            pillPosition = snapshot.pillPosition
            pillDockPosition = snapshot.pillDockPosition
            savePlacementPrefs()
        }
        hidePillOffline = snapshot.hidePillOffline
        appearanceMode = snapshot.appearanceMode
        mainHandler.post {
            refreshOverlayVisibility()
            applyOverlayPresentation()
        }
    }

    private fun refreshPlacementSettings() {
        if (SystemClock.elapsedRealtime() - lastPlacementSyncMs < PLACEMENT_SYNC_MAX_AGE_MS) return
        runOnBridge { bridge.getState()?.let { applyPlacementSettings(it) } }
    }

    private fun placementPrefs() = getSharedPreferences(PLACEMENT_PREFS, Context.MODE_PRIVATE)

    private fun loadPlacementPrefs() {
        try {
            val prefs = placementPrefs()
            pillPosition = VerenuPillPlacement.sanitizePosition(prefs.getString(PREF_POSITION, null))
            pillDockPosition = VerenuPillPlacement.sanitizeDockPosition(prefs.getString(PREF_DOCK_POSITION, null))
            coverKeyboardMic = prefs.getBoolean(PREF_COVER_MIC, true)
        } catch (e: Exception) {
            Log.w(TAG, "placement prefs unavailable", e)
        }
    }

    private fun savePlacementPrefs() {
        try {
            placementPrefs().edit()
                .putString(PREF_POSITION, pillPosition)
                .putString(PREF_DOCK_POSITION, pillDockPosition)
                .putBoolean(PREF_COVER_MIC, coverKeyboardMic)
                .apply()
        } catch (e: Exception) {
            Log.w(TAG, "placement prefs not saved", e)
        }
    }

    private fun ensureBackendRunning(waitMs: Long): Boolean {
        if (bridge.getState() != null) return true
        val now = System.currentTimeMillis()
        if (now - lastBackendLaunchMs > BACKEND_LAUNCH_COOLDOWN_MS) {
            lastBackendLaunchMs = now
            try {
                startActivity(
                    Intent(this, MainActivity::class.java)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                        .putExtra(MainActivity.EXTRA_BACKGROUND_START, true),
                )
            } catch (e: Exception) {
                Log.w(TAG, "cannot start backend", e)
            }
        }
        val deadline = now + waitMs
        while (System.currentTimeMillis() < deadline) {
            try {
                Thread.sleep(300L)
            } catch (_: InterruptedException) {
                return false
            }
            if (bridge.getState() != null) return true
        }
        return false
    }

    private fun runOnBridge(block: () -> Unit) {
        val handler = requester
        if (handler == null) {
            Log.w(TAG, "bridge worker unavailable")
            return
        }
        handler.post {
            try {
                block()
            } catch (e: Exception) {
                Log.w(TAG, "bridge request failed", e)
            }
        }
    }

    private fun shouldShowOverlay(): Boolean = when {
        SystemClock.elapsedRealtime() < snoozedUntilMs -> false
        isDictationActive() || overlayState == VerenuOverlayView.State.ERROR -> true
        // Never take the pill out from under a finger that is moving it.
        dragging -> true
        canDictate() -> true
        else -> mutedAlone()
    }

    private fun canDictate() = keyboardVisible && !keyboardLeaving && hasEditableFocus && (online || !hidePillOffline)

    /** Another device keeps this one silent, and there is nothing here to dictate into. */
    private fun mutedAlone() = mutedBy != null && !deviceLocked && !screenOff && !canDictate() &&
        overlayState == VerenuOverlayView.State.IDLE && !holdRelease.startInFlight

    /** Shows who keeps this phone silent, or that nobody does any more. */
    private fun showMutedBy(who: String?) {
        if (who == mutedBy) return
        val alone = mutedAlone()
        mutedBy = who
        // It leaves as it is, instead of turning into a microphone on the way out.
        if (alone && !shouldShowOverlay()) hideOverlay() else refreshOverlayVisibility()
    }

    private val endHeard = Runnable {
        heard = false
        showMutedBy(null)
    }

    override fun onPillUnmute(uptimeMs: Long) {
        if (heard || mutedBy == null) return
        heard = true
        unmuteAnsweredAtMs = Long.MAX_VALUE
        applyOverlayPresentation()
        mainHandler.postDelayed(endHeard, HEARD_MS)
        runOnBridge {
            try {
                bridge.unmute(uptimeMs)
            } finally {
                // If it did not work, the next state names the device again.
                unmuteAnsweredAtMs = SystemClock.elapsedRealtime()
            }
        }
    }

    private fun startConnectivityWatch() {
        val cm = getSystemService(android.net.ConnectivityManager::class.java) ?: return
        online = cm.getNetworkCapabilities(cm.activeNetwork)?.let { hasInternet(it) } ?: false
        // Judge the default network from the callback itself. activeNetwork is
        // null while this app is network-blocked in the background, and no
        // callback here fires when that block lifts, so it can leave the pill
        // hidden while the phone is online.
        val callback = object : android.net.ConnectivityManager.NetworkCallback() {
            private fun update(now: Boolean) {
                if (now == online) return
                online = now
                mainHandler.post { refreshOverlayVisibility() }
            }
            override fun onLost(network: android.net.Network) = update(false)
            override fun onCapabilitiesChanged(
                network: android.net.Network,
                capabilities: android.net.NetworkCapabilities,
            ) = update(hasInternet(capabilities))
        }
        try {
            cm.registerDefaultNetworkCallback(callback)
            netCallback = callback
        } catch (e: Exception) {
            Log.w(TAG, "connectivity watch unavailable", e)
        }
    }

    private fun stopConnectivityWatch() {
        val callback = netCallback ?: return
        netCallback = null
        try {
            getSystemService(android.net.ConnectivityManager::class.java)?.unregisterNetworkCallback(callback)
        } catch (e: Exception) {
            Log.w(TAG, "connectivity watch stop failed", e)
        }
    }

    private fun hasInternet(caps: android.net.NetworkCapabilities): Boolean {
        return caps.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_INTERNET) &&
            (caps.hasTransport(android.net.NetworkCapabilities.TRANSPORT_WIFI) ||
                caps.hasTransport(android.net.NetworkCapabilities.TRANSPORT_CELLULAR) ||
                caps.hasTransport(android.net.NetworkCapabilities.TRANSPORT_ETHERNET))
    }

    private fun refreshOverlayVisibility() {
        if (Looper.myLooper() != Looper.getMainLooper()) {
            mainHandler.post { refreshOverlayVisibility() }
            return
        }
        if (shouldShowOverlay()) {
            mainHandler.removeCallbacks(hideOverlayRunnable)
            hideScheduled = false
            showOverlay()
            applyOverlayPresentation()
        } else if (overlayAttached) {
            if (!hideScheduled) {
                hideScheduled = true
                mainHandler.postDelayed(hideOverlayRunnable, HIDE_DEBOUNCE_MS)
            }
        }
    }

    private var hideScheduled = false

    private val hideOverlayRunnable = Runnable {
        hideScheduled = false
        if (!shouldShowOverlay()) hideOverlay()
    }

    private fun isDictationActive(): Boolean = when (overlayState) {
        VerenuOverlayView.State.RECORDING,
        VerenuOverlayView.State.TRANSCRIBING,
        VerenuOverlayView.State.CLEANING,
        VerenuOverlayView.State.INSERTING,
        -> true
        else -> false
    }

    private fun cutoutRect(): android.graphics.Rect? {
        if (Build.VERSION.SDK_INT < 28) return null
        val cutout = try {
            if (Build.VERSION.SDK_INT >= 30) {
                windowManager.currentWindowMetrics.windowInsets.displayCutout
            } else {
                @Suppress("DEPRECATION")
                windowManager.defaultDisplay?.cutout
            }
        } catch (e: Exception) {
            null
        } ?: return null
        return cutout.boundingRects.firstOrNull { !it.isEmpty }
    }

    private fun statusBarHeightPx(): Int {
        val resourceId = resources.getIdentifier("status_bar_height", "dimen", "android")
        return if (resourceId != 0) resources.getDimensionPixelSize(resourceId) else 0
    }

    private fun seeksKeyboardMic() =
        VerenuPillPlacement.seeksKeyboardMic(coverKeyboardMic, keyboardVisible && !mutedAlone(), isDocked())

    private fun isDocked(): Boolean =
        (isDictationActive() || mutedAlone()) && !(keyboardVisible && hasEditableFocus && imeTopPx() != null)

    /** Where the pill belongs right now. */
    private fun restingSpot(): Spot {
        val density = resources.displayMetrics.density
        val gap = 8 * density
        val docked = isDocked()
        val keyboard = if (keyboardVisible) imeBoundsPx()?.toBox() else null
        val cover = coverBounds
        val size = if (coverSizePx > 0) coverSizePx.toFloat() else VerenuOverlayView.SIZE_DP * density
        val safe = safeArea()
        if (mutedAlone()) {
            // There is no field to be at, so it waits where the pill waits without a keyboard.
            besideField = false
            belowField = false
            val home = if (VerenuPillPlacement.followsKeyboard(pillPosition)) pillDockPosition else pillPosition
            return screenSpot(home, aboveKeyboard(safe, gap))
        }
        // It stays with the field when the keyboard closes during a dictation.
        val beside = if (pillPosition == VerenuPillPlacement.FIELD) besideField(size, gap, safe, keyboard) else null
        besideField = beside != null
        belowField = beside?.alignY == 0f
        return when {
            cover != null && !docked && keyboard != null -> {
                val edge = (2 * density).toInt()
                VerenuPillPlacement.micSpot(
                    cover.toBox(), size, Box(edge, 0, realScreenWidthPx() - edge, realScreenHeightPx()),
                )
            }
            !VerenuPillPlacement.followsKeyboard(pillPosition) -> screenSpot(pillPosition, safe)
            beside != null -> beside
            docked || keyboard == null -> screenSpot(pillDockPosition, safe)
            pillPosition == VerenuPillPlacement.FIELD ->
                VerenuPillPlacement.keyboardSpot("keyboard-right", keyboard, size, gap, safe)
            else -> VerenuPillPlacement.keyboardSpot(pillPosition, keyboard, size, gap, safe)
        }
    }

    /** A keyboard can be up without a field to dictate into, as for a password. Its keys stay free. */
    private fun aboveKeyboard(safe: Box, gap: Float): Box {
        val top = imeTopPx() ?: return safe
        return safe.copy(bottom = minOf(safe.bottom, (top - gap).toInt()).coerceAtLeast(safe.top))
    }

    private fun besideField(size: Float, gap: Float, safe: Box, keyboard: Box?): Spot? {
        val margin = (4 * resources.displayMetrics.density).toInt()
        val bottom = if (keyboard == null) safe.bottom else minOf(safe.bottom, keyboard.top - margin)
        val open = Box(safe.left, safe.top, safe.right, bottom)
        return focusedFieldBounds()?.let { VerenuPillPlacement.fieldSpot(it, size, gap, open, belowField) }
    }

    private fun screenSpot(position: String, safe: Box): Spot {
        val cutout = if (position == "punch-hole") cutoutRect() else null
        if (cutout == null) {
            return VerenuPillPlacement.screenSpot(if (position == "punch-hole") "screen-top" else position, safe)
        }
        val density = resources.displayMetrics.density
        val size = VerenuOverlayView.SIZE_DP * density
        return VerenuPillPlacement.spotAt(cutout.centerX() - size / 2, cutout.bottom + 4 * density, 0f, size, safe)
    }

    private fun android.graphics.Rect.toBox() = Box(left, top, right, bottom)

    /** The screen without the status bar, the navigation bar and a margin. */
    private fun safeArea(): Box {
        val margin = (8 * resources.displayMetrics.density).toInt()
        var left = 0
        var right = 0
        if (Build.VERSION.SDK_INT >= 30) {
            val sides = windowManager.currentWindowMetrics.windowInsets.getInsetsIgnoringVisibility(
                android.view.WindowInsets.Type.systemBars() or android.view.WindowInsets.Type.displayCutout(),
            )
            left = sides.left
            right = sides.right
        }
        return Box(
            left + margin,
            statusBarHeightPx() + margin,
            realScreenWidthPx() - right - margin,
            realScreenHeightPx() - navigationBarHeightPx() - margin,
        )
    }

    private fun focusedFieldBounds(): Box? {
        val now = SystemClock.elapsedRealtime()
        if (now - fieldBoundsAtMs < FIELD_LOOKUP_MS) return fieldBounds
        val node = focusedEditable(VerenuInsertionBudget(SystemClock::elapsedRealtime, 40L))
        if (node == null) {
            // Apps drop their focus for a moment while they lay out again.
            if (now - fieldBoundsAtMs > FIELD_FORGET_MS) fieldBounds = null
            return fieldBounds
        }
        fieldBoundsAtMs = now
        fieldBounds = try {
            android.graphics.Rect().also { node.getBoundsInScreen(it) }.toBox()
        } finally {
            node.recycle()
        }
        return fieldBounds
    }

    private fun navigationBarHeightPx(): Int = try {
        if (Build.VERSION.SDK_INT >= 30) {
            windowManager.currentWindowMetrics.windowInsets
                .getInsetsIgnoringVisibility(android.view.WindowInsets.Type.navigationBars()).bottom
        } else {
            val id = resources.getIdentifier("navigation_bar_height", "dimen", "android")
            if (id != 0) resources.getDimensionPixelSize(id) else 0
        }
    } catch (e: Exception) {
        0
    }

    private fun applyOverlayPresentation() {
        val view = overlay ?: return
        if (keyboardVisible && imeBoundsSettled()) imeBoundsPx()?.let { rememberImeHeight(it) }
        view.setDark(resolveDark())
        view.setMuted(shownMute())
        if (dragging) return
        refreshCover(view)
        moveTo(restingSpot(), VerenuPillMotion.FOLLOW)
    }

    private fun shownMute() = mutedBy?.takeUnless { deviceLocked || screenOff }
        ?.let { VerenuOverlayView.Muted(it, heard, alone = !canDictate()) }

    private fun refreshCover(view: VerenuOverlayView, preferPrediction: Boolean = false) {
        val rect = if (seeksKeyboardMic()) {
            if (preferPrediction) predictedMicBounds() ?: keyboardMicBounds() else keyboardMicBounds()
        } else {
            null
        }
        if (Log.isLoggable(TAG, Log.DEBUG)) {
            val state = "$rect/$coverKeyboardMic/$pillPosition/${isDocked()}/$keyboardVisible"
            if (state != lastCoverState) {
                lastCoverState = state
                Log.d(TAG, "cover state rect/enabled/position/docked/kb=$state")
            }
        }
        coverBounds = rect
        val density = resources.displayMetrics.density
        val size = rect?.let {
            minOf(minOf(it.width(), it.height()) + (2 * density).toInt(), (56 * density).toInt())
        } ?: 0
        coverSizePx = size
        view.setCoverSize(size)
    }

    private fun keyboardMicBounds(): android.graphics.Rect? {
        val ime = imeBoundsPx() ?: return null
        if (imeIsSliding()) return null
        val now = SystemClock.elapsedRealtime()
        val ttl = if (micCache == null) MIC_MISS_RETRY_MS else 600L
        val fresh = micCacheKey == ime && now - micCacheAtMs < ttl
        if (fresh) return micCache
        micCacheKey = android.graphics.Rect(ime)
        micCacheAtMs = now
        micCache = try {
            val visibleWindows = windows
            try {
                val imeWindow = visibleWindows.firstOrNull {
                    it.type == android.view.accessibility.AccessibilityWindowInfo.TYPE_INPUT_METHOD
                } ?: return null
                val root = imeWindow.root ?: return null
                try {
                    findMicNode(root, ime.width(), 0)
                } finally {
                    root.recycle()
                }
            } finally {
                visibleWindows.forEach { it.recycle() }
            }
        } catch (e: Exception) {
            Log.w(TAG, "keyboard mic lookup failed", e)
            null
        }
        if (Log.isLoggable(TAG, Log.DEBUG)) Log.d(TAG, "keyboard mic lookup ime=$ime found=$micCache")
        micCache?.let { rememberMicPlacement(ime, it) }
        return micCache
    }

    private val placementPrefs by lazy { getSharedPreferences("verenu_overlay_placement", MODE_PRIVATE) }

    private fun placementKey(ime: android.graphics.Rect) =
        "mic:${defaultImePackage().orEmpty()}:${ime.width()}"

    private fun rememberMicPlacement(ime: android.graphics.Rect, mic: android.graphics.Rect) {
        if (!android.graphics.Rect(ime).contains(mic)) return
        val value = "${mic.left - ime.left},${ime.bottom - mic.top},${mic.width()},${mic.height()}"
        if (placementPrefs.getString(placementKey(ime), null) != value) {
            placementPrefs.edit().putString(placementKey(ime), value).apply()
        }
    }

    private var lastRememberedImeHeight = -1

    private fun imeHeightKey(ime: android.graphics.Rect) =
        "h:${defaultImePackage().orEmpty()}:${ime.width()}"

    private fun rememberImeHeight(ime: android.graphics.Rect) {
        if (ime.height() == lastRememberedImeHeight) return
        lastRememberedImeHeight = ime.height()
        placementPrefs.edit().putInt(imeHeightKey(ime), ime.height()).apply()
    }

    private fun imeLayoutKnown(): Boolean {
        val ime = imeBoundsPx() ?: return false
        return placementPrefs.getInt(imeHeightKey(ime), -1) == ime.height()
    }

    private fun predictedMicBounds(): android.graphics.Rect? {
        val ime = imeBoundsPx() ?: return null
        val parts = placementPrefs.getString(placementKey(ime), null)?.split(',')?.mapNotNull { it.toIntOrNull() }
        if (parts == null || parts.size != 4) return null
        val (dx, fromBottom, w, h) = parts
        val rect = android.graphics.Rect(ime.left + dx, ime.bottom - fromBottom, ime.left + dx + w, ime.bottom - fromBottom + h)
        return if (ime.contains(rect)) rect else null
    }

    private fun findMicNode(node: AccessibilityNodeInfo, imeWidth: Int, depth: Int): android.graphics.Rect? {
        if (depth > 14) return null
        val label = "${node.contentDescription ?: ""} ${node.text ?: ""} ${node.viewIdResourceName ?: ""}"
        if (node.isVisibleToUser && MIC_LABEL.containsMatchIn(label) && !MIC_EXCLUDE.containsMatchIn(label)) {
            val rect = android.graphics.Rect()
            node.getBoundsInScreen(rect)
            if (rect.width() > 0 && rect.height() > 0 && rect.width() < imeWidth / 3) return rect
        }
        for (i in 0 until node.childCount) {
            val child = node.getChild(i) ?: continue
            val found = try {
                findMicNode(child, imeWidth, depth + 1)
            } finally {
                child.recycle()
            }
            if (found != null) return found
        }
        return null
    }

    private fun resolveDark(): Boolean = when (appearanceMode) {
        "dark" -> true
        "light" -> false
        else -> (resources.configuration.uiMode and android.content.res.Configuration.UI_MODE_NIGHT_MASK) ==
            android.content.res.Configuration.UI_MODE_NIGHT_YES
    }

    /** Moves the resting place. The capsule keeps its spot on the screen while its alignment changes. */
    private fun moveTo(next: Spot, how: VerenuFeel) {
        val view = overlay ?: return
        val from = spot
        if (next == from) return
        spot = next
        if (from != null) {
            motion.shift(
                (next.alignX - from.alignX) * view.shownWidth,
                (next.alignY - from.alignY) * view.shownHeight,
            )
        }
        view.setAlign(next.alignX, next.alignY, next.upright)
        if (from == null || !ValueAnimator.areAnimatorsEnabled()) {
            motion.jumpTo(next.x, next.y)
        } else {
            motion.glideTo(next.x, next.y, how)
        }
    }

    private fun fitParams(params: WindowManager.LayoutParams, view: VerenuOverlayView) {
        if (spot == null) return
        params.width = view.windowWidth
        params.height = view.windowHeight
        params.x = (motion.x - view.homeX).roundToInt()
        params.y = (motion.y - view.homeY).roundToInt()
    }

    private fun applyWindow() {
        val view = overlay ?: return
        val params = overlayParams ?: return
        fitParams(params, view)
        try {
            if (overlayAttached) windowManager.updateViewLayout(view, params)
        } catch (e: Exception) {
            Log.w(TAG, "cannot move overlay", e)
        }
    }

    private fun imeBoundsPx(): android.graphics.Rect? = try {
        val rect = android.graphics.Rect()
        windows
            .firstOrNull { it.type == android.view.accessibility.AccessibilityWindowInfo.TYPE_INPUT_METHOD }
            ?.let {
                it.getBoundsInScreen(rect)
                val overhang = slideOverhang(rect)
                if (overhang > 0) rect.offset(0, -overhang)
                if (rect.height() > 0) rect else null
            }
    } catch (e: Exception) {
        null
    }

    private fun slideOverhang(raw: android.graphics.Rect): Int {
        val overhang = raw.bottom - realScreenHeightPx()
        return if (overhang > 2 && overhang < raw.height()) overhang else 0
    }

    private fun imeIsSliding(): Boolean = try {
        val rect = android.graphics.Rect()
        windows
            .firstOrNull { it.type == android.view.accessibility.AccessibilityWindowInfo.TYPE_INPUT_METHOD }
            ?.let { it.getBoundsInScreen(rect); slideOverhang(rect) > 0 } ?: false
    } catch (e: Exception) {
        false
    }

    private fun imeTopPx(): Int? = imeBoundsPx()?.top

    private var settleBounds: android.graphics.Rect? = null
    private var settleSinceMs = 0L

    private fun imeBoundsSettled(): Boolean {
        val bounds = imeBoundsPx()
        if (bounds == null) {
            settleBounds = null
            return false
        }
        if (bounds.bottom > realScreenHeightPx() + 2) {
            settleBounds = null
            return false
        }
        val now = SystemClock.elapsedRealtime()
        if (settleBounds != bounds) {
            settleBounds = android.graphics.Rect(bounds)
            settleSinceMs = now
            return false
        }
        return now - settleSinceMs >= IME_SETTLE_MS
    }

    private fun realScreenWidthPx(): Int =
        if (Build.VERSION.SDK_INT >= 30) {
            windowManager.currentWindowMetrics.bounds.width()
        } else {
            val metrics = android.util.DisplayMetrics()
            @Suppress("DEPRECATION")
            windowManager.defaultDisplay.getRealMetrics(metrics)
            metrics.widthPixels
        }

    override fun onConfigurationChanged(newConfig: android.content.res.Configuration) {
        super.onConfigurationChanged(newConfig)
        mainHandler.post {
            if (overlayAttached) applyOverlayPresentation()
            mainHandler.postDelayed({ if (overlayAttached) applyOverlayPresentation() }, 250)
        }
    }

    private fun realScreenHeightPx(): Int =
        if (Build.VERSION.SDK_INT >= 30) {
            windowManager.currentWindowMetrics.bounds.height()
        } else {
            val metrics = android.util.DisplayMetrics()
            @Suppress("DEPRECATION")
            windowManager.defaultDisplay.getRealMetrics(metrics)
            metrics.heightPixels
        }

    private fun showOverlay() {
        if (overlayAttached) return
        if ((VerenuPillPlacement.followsKeyboard(pillPosition) || seeksKeyboardMic()) &&
            !isDictationActive() && !mutedAlone() && !imeLayoutKnown() && !imeBoundsSettled()
        ) {
            if (Log.isLoggable(TAG, Log.DEBUG)) Log.d(TAG, "overlay waiting for keyboard bounds ime=${imeBoundsPx()}")
            return
        }
        try {
            val view = VerenuOverlayView(this).apply {
                listener = this@VerenuAccessibilityService
                setDark(resolveDark())
                refreshCover(this, preferPrediction = true)
            }
            val params = WindowManager.LayoutParams(
                0,
                0,
                WindowManager.LayoutParams.TYPE_ACCESSIBILITY_OVERLAY,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                    WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
                    WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
                    WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                PixelFormat.TRANSLUCENT,
            ).apply {
                gravity = Gravity.TOP or Gravity.LEFT
                // The pill animates itself. Left alone, Android also slides the window
                // each time it moves or resizes, which throws the pill sideways.
                windowAnimations = 0
                stopMoveAnimation(this)
                if (Build.VERSION.SDK_INT >= 30) fitInsetsTypes = 0
                if (Build.VERSION.SDK_INT >= 28) {
                    layoutInDisplayCutoutMode = if (Build.VERSION.SDK_INT >= 30) {
                        WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                    } else {
                        WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
                    }
                }
            }
            belowField = false
            val at = restingSpot()
            spot = at
            motion.jumpTo(at.x, at.y)
            view.setAlign(at.alignX, at.alignY, at.upright)
            view.updateState(shownState(), canRetry = errorAction != ErrorAction.DISMISS)
            view.setMuted(shownMute())
            fitParams(params, view)
            val area = VerenuHideArea(this, windowManager).also { it.attach() }
            hideArea = area
            windowManager.addView(view, params)
            overlay = view
            overlayParams = params
            overlayAttached = true
            view.animateIn()
            if (Log.isLoggable(TAG, Log.DEBUG)) Log.d(TAG, "overlay attached ${view.debugDescribe()}")
        } catch (e: Exception) {
            hideArea?.detach()
            hideArea = null
            Log.e(TAG, "cannot attach overlay", e)
        }
    }

    private fun stopMoveAnimation(params: WindowManager.LayoutParams) {
        if (Build.VERSION.SDK_INT >= 34) {
            params.setCanPlayMoveAnimation(false)
            return
        }
        // PRIVATE_FLAG_NO_MOVE_ANIMATION, which had no public setter before Android 14.
        runCatching {
            val flags = WindowManager.LayoutParams::class.java.getField("privateFlags")
            flags.setInt(params, flags.getInt(params) or 0x40)
        }
    }

    /** The overlay on its way off the screen. */
    private var leavingOverlay: VerenuOverlayView? = null

    /**
     * [sink] is for a pill dropped on the hide area, which goes down into it. [atOnce] is for a
     * screen that must not show it for another moment, so it does not move away.
     */
    private fun hideOverlay(sink: Boolean = false, atOnce: Boolean = false) {
        if (Looper.myLooper() != Looper.getMainLooper()) {
            mainHandler.post { hideOverlay(sink, atOnce) }
            return
        }
        mainHandler.removeCallbacks(hideOverlayRunnable)
        hideScheduled = false
        motion.stop()
        dragging = false
        val area = hideArea
        hideArea = null
        area?.hide()
        hideHit = VerenuHideZone.Hit.OUTSIDE
        if (atOnce) leavingOverlay?.finishLeaving()
        val view = overlay ?: return
        overlay = null
        overlayParams = null
        overlayAttached = false
        spot = null
        leavingOverlay = view
        view.animateOut(sink) {
            if (leavingOverlay === view) leavingOverlay = null
            if (sink) mainHandler.postDelayed({ area?.detach() }, SINK_MS * 2) else area?.detach()
            try {
                windowManager.removeView(view)
            } catch (e: Exception) {
                Log.w(TAG, "overlay already detached", e)
            }
        }
        if (atOnce) view.finishLeaving()
    }

    private fun shownState(): VerenuOverlayView.State =
        if (overlayState == VerenuOverlayView.State.IDLE && holdRelease.startInFlight) {
            VerenuOverlayView.State.STARTING
        } else {
            overlayState
        }

    /** [done] shows the check for a moment on the way back to idle. */
    private fun setOverlayState(next: VerenuOverlayView.State, done: Boolean = false) {
        if (Looper.myLooper() != Looper.getMainLooper()) {
            mainHandler.post { setOverlayState(next, done) }
            return
        }
        if (overlayState == VerenuOverlayView.State.ERROR && next != overlayState) {
            mainHandler.removeCallbacks(endError)
            notices.clear()
        }
        overlayState = next
        if (next != VerenuOverlayView.State.ERROR) errorAction = ErrorAction.RETRY_TRANSCRIPTION
        overlay?.updateState(
            if (done) VerenuOverlayView.State.DONE else shownState(),
            canRetry = next == VerenuOverlayView.State.ERROR && errorAction != ErrorAction.DISMISS,
        )
        refreshOverlayVisibility()
    }

    /** The pill only shows that something went wrong. A notification says what, and both leave together. */
    private fun showOverlayError(
        message: String,
        action: ErrorAction = ErrorAction.RETRY_TRANSCRIPTION,
    ) {
        errorAction = action
        errorShownAtMs = SystemClock.elapsedRealtime()
        setOverlayState(VerenuOverlayView.State.ERROR)
        notices.show(
            message.trim().ifEmpty { "Something went wrong" }.take(240),
            canRetry = action != ErrorAction.DISMISS,
        )
        mainHandler.removeCallbacks(endError)
        mainHandler.postDelayed(endError, VerenuPillNotices.SHOWN_MS)
    }

    private val endError = Runnable {
        if (overlayState != VerenuOverlayView.State.ERROR) return@Runnable
        setOverlayState(
            // A stop or cancel that failed leaves the recording running.
            if (backendRecording) VerenuOverlayView.State.RECORDING else VerenuOverlayView.State.IDLE,
        )
    }

    override fun onPillTap() {
        when (overlayState) {
            VerenuOverlayView.State.IDLE -> startDictation()
            VerenuOverlayView.State.RECORDING -> stopDictation()
            VerenuOverlayView.State.ERROR -> onPillRetry()
            else -> Unit
        }
    }

    private val holdRelease = VerenuHoldRelease()

    override fun onPillHoldStart() {
        if (!holdRelease.holdStart(overlayState == VerenuOverlayView.State.IDLE)) return
        talkingByHold = true
        startDictation()
    }

    override fun onPillHoldEnd() {
        talkingByHold = false
        if (holdRelease.holdEnd(overlayState == VerenuOverlayView.State.RECORDING)) stopDictation()
    }

    override fun onPillHoldAbort() {
        talkingByHold = false
        onPillCancel()
    }

    override fun onPillCancel() {
        if (holdRelease.cancel(overlayState == VerenuOverlayView.State.RECORDING)) requestCancel()
        else if (holdRelease.startInFlight) overlay?.updateState(VerenuOverlayView.State.IDLE)
    }

    private fun capsule(view: VerenuOverlayView): Box {
        val at = spot ?: return Box(0, 0, 0, 0)
        val left = (motion.x - at.alignX * view.restWidth).roundToInt()
        val top = (motion.y - at.alignY * view.restHeight).roundToInt()
        return Box(left, top, left + view.restWidth.roundToInt(), top + view.restHeight.roundToInt())
    }

    override fun onPillDragStart(downX: Float, downY: Float, rawX: Float, rawY: Float) {
        val view = overlay ?: return
        dragging = true
        dragFrom = capsule(view)
        motion.grab(downX, downY, rawX, rawY)
        hideHit = VerenuHideZone.Hit.OUTSIDE
        hideZone = VerenuHideZone(realScreenHeightPx(), resources.displayMetrics.density).apply { start(downY) }
        onPillDragMove(rawX, rawY)
    }

    override fun onPillDragMove(rawX: Float, rawY: Float) {
        val view = overlay ?: return
        val zone = hideZone ?: return
        if (!dragging) return
        motion.drag(rawX, rawY)
        val hit = zone.hit(rawY)
        if (hit == hideHit) return
        hideHit = hit
        val armed = hit == VerenuHideZone.Hit.ARMED
        view.setLifted(true, overHideArea = armed)
        if (armed) view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        if (hit == VerenuHideZone.Hit.OUTSIDE) {
            hideArea?.hide()
            return
        }
        val recording = overlayState == VerenuOverlayView.State.RECORDING || holdRelease.startInFlight
        hideArea?.show(
            getString(
                when {
                    !armed -> R.string.verenu_hide_further
                    recording -> R.string.verenu_hide_release_recording
                    else -> R.string.verenu_hide_release
                },
            ),
            armed = armed,
            dark = resolveDark(),
            height = realScreenHeightPx() - zone.top,
            bottomInset = navigationBarHeightPx(),
        )
    }

    override fun onPillDragEnd(speedX: Float, speedY: Float, cancelled: Boolean) {
        val view = overlay
        if (!dragging || view == null) return
        dragging = false
        motion.letGo(speedX, speedY)
        val hideTop = hideZone?.top ?: realScreenHeightPx()
        hideZone = null
        if (hideHit == VerenuHideZone.Hit.ARMED && !cancelled) {
            hideArea?.hide(afterMs = SINK_MS)
            if (overlayState == VerenuOverlayView.State.RECORDING || holdRelease.startInFlight) onPillCancel()
            snooze()
            return
        }
        hideArea?.hide()
        // Carrying the pill while talking is not a request to move it, and neither
        // is letting go after the keyboard it belonged to has closed.
        if (!cancelled && !talkingByHold && shouldShowOverlay()) {
            val at = capsule(view)
            // A throw never reaches the part of the screen that hides the pill.
            val throwY = minOf(speedY * THROW_S, maxOf(0, hideTop - at.bottom).toFloat())
            VerenuPillPlacement.dropFor(dragFrom, at, dropContext(), speedX * THROW_S, throwY)?.let(::adoptDrop)
        }
        spot = spot?.copy(x = motion.x, y = motion.y)
        refreshCover(view)
        moveTo(restingSpot(), VerenuPillMotion.THROWN)
        refreshOverlayVisibility()
    }

    private fun dropContext(): VerenuPillPlacement.DropContext {
        val density = resources.displayMetrics.density
        val mic = if (keyboardVisible) keyboardMicBounds() ?: predictedMicBounds() else null
        return VerenuPillPlacement.DropContext(
            safe = safeArea(),
            docked = isDocked() && !besideField,
            position = pillPosition,
            covering = coverBounds != null,
            mic = mic?.toBox(),
            reach = 40 * density,
            magnet = 28 * density,
        )
    }

    private fun adoptDrop(drop: VerenuPillPlacement.Drop) {
        val dock = drop.target == VerenuPillPlacement.TARGET_DOCK
        val oldPosition = if (dock) pillDockPosition else pillPosition
        val oldCover = coverKeyboardMic
        setPlacement(dock, drop.position, drop.cover ?: oldCover)
        val handler = requester ?: return
        pendingPlacementSaves.incrementAndGet()
        handler.post {
            var saved = false
            try {
                saved = bridge.savePillPosition(drop.target, drop.position, drop.cover)
            } catch (e: Exception) {
                Log.w(TAG, "pill position save failed", e)
            } finally {
                pendingPlacementSaves.decrementAndGet()
            }
            if (!saved) {
                mainHandler.post {
                    if ((if (dock) pillDockPosition else pillPosition) == drop.position) {
                        setPlacement(dock, oldPosition, oldCover)
                    }
                    Toast.makeText(this, "Couldn't save the pill position", Toast.LENGTH_SHORT).show()
                    applyOverlayPresentation()
                }
            }
        }
    }

    private fun setPlacement(dock: Boolean, position: String, cover: Boolean) {
        if (dock) pillDockPosition = position else pillPosition = position
        coverKeyboardMic = cover
        savePlacementPrefs()
    }

    private val endSnoozeLater = Runnable { endSnooze() }

    private fun snooze() {
        snoozedUntilMs = SystemClock.elapsedRealtime() + SNOOZE_MS
        mainHandler.postDelayed({ Toast.makeText(this, R.string.verenu_hidden, Toast.LENGTH_LONG).show() }, SINK_MS * 2)
        hideOverlay(sink = true)
        mainHandler.removeCallbacks(endSnoozeLater)
        mainHandler.postDelayed(endSnoozeLater, SNOOZE_MS)
    }

    private fun endSnooze() {
        mainHandler.removeCallbacks(endSnoozeLater)
        snoozedUntilMs = 0L
        refreshOverlayVisibility()
    }

    private fun requestCancel() {
        if (cancelRequestInFlight) return
        val handler = requester
        if (handler == null) {
            showOverlayError("Could not cancel recording", ErrorAction.RETRY_CANCEL)
            return
        }
        cancelRequestInFlight = true
        // Going back to the microphone says enough, so there is no "cancelled" notice.
        overlay?.updateState(VerenuOverlayView.State.IDLE)
        handler.post {
            val resp = try {
                bridge.cancelRecording()
            } catch (e: Exception) {
                Log.w(TAG, "cancel failed", e)
                null
            }
            mainHandler.post {
                cancelRequestInFlight = false
                if (resp?.optBoolean("ok") == true) {
                    stopDictationService()
                    setOverlayState(VerenuOverlayView.State.IDLE)
                } else {
                    showOverlayError(failureReason(resp?.optString("error"), "Couldn't cancel. $NO_ANSWER"), ErrorAction.RETRY_CANCEL)
                }
            }
        }
    }

    private fun onPillRetry() {
        when (errorAction) {
            ErrorAction.RETRY_START -> {
                setOverlayState(VerenuOverlayView.State.IDLE)
                startDictation()
                return
            }
            ErrorAction.RETRY_STOP -> {
                setOverlayState(VerenuOverlayView.State.RECORDING)
                stopDictation()
                return
            }
            ErrorAction.RETRY_CANCEL -> {
                requestCancel()
                return
            }
            ErrorAction.RETRY_INSERTION -> {
                lastInsertAttemptMs = 0L
                setOverlayState(VerenuOverlayView.State.INSERTING)
                return
            }
            ErrorAction.DISMISS -> {
                setOverlayState(VerenuOverlayView.State.IDLE)
                return
            }
            ErrorAction.RETRY_TRANSCRIPTION -> Unit
        }
        val handler = requester
        if (handler == null) {
            showOverlayError(NO_ANSWER, ErrorAction.RETRY_TRANSCRIPTION)
            return
        }
        retryAnsweredAtMs = Long.MAX_VALUE
        // At once, so a second tap cannot ask for another retry.
        setOverlayState(VerenuOverlayView.State.TRANSCRIBING)
        handler.post {
            val resp = try {
                bridge.retryTranscription()
            } catch (e: Exception) {
                Log.w(TAG, "retry failed", e)
                null
            }
            mainHandler.post {
                if (resp?.optBoolean("ok") != true) {
                    showOverlayError(failureReason(resp?.optString("error"), NO_ANSWER), ErrorAction.RETRY_TRANSCRIPTION)
                }
                retryAnsweredAtMs = SystemClock.elapsedRealtime()
            }
        }
    }

    override fun onPillResized() = applyWindow()

    private var lastBrowserSite: Triple<String, String, Long>? = null
    private var lastBrowserScanMs = 0L

    private fun readBrowserDomain(pkg: String): String {
        if (!BROWSER_URL_BAR_IDS.containsKey(pkg)) return ""
        val live = scanAddressBar(pkg)
        if (live.isNotEmpty()) {
            lastBrowserSite = Triple(pkg, live, SystemClock.elapsedRealtime())
            return live
        }
        val seen = lastBrowserSite
        return if (seen != null && seen.first == pkg &&
            SystemClock.elapsedRealtime() - seen.third < BROWSER_SITE_TTL_MS
        ) seen.second else ""
    }

    private fun rememberBrowserDomain(pkg: String) {
        val now = SystemClock.elapsedRealtime()
        if (now - lastBrowserScanMs < BROWSER_SCAN_INTERVAL_MS) return
        lastBrowserScanMs = now
        val host = scanAddressBar(pkg)
        if (host.isNotEmpty()) lastBrowserSite = Triple(pkg, host, now)
    }

    private fun scanAddressBar(pkg: String): String {
        val ids = BROWSER_URL_BAR_IDS[pkg] ?: return ""
        try {
            val root = browserApplicationRoot(pkg) ?: return ""
            try {
                for (id in ids) {
                    val nodes = root.findAccessibilityNodeInfosByViewId("$pkg:id/$id") ?: continue
                    var found = ""
                    for (node in nodes) {
                        try {
                            if (found.isEmpty()) {
                                val raw = node.text?.toString()?.trim().orEmpty()
                                found = hostFromAddressText(raw)
                            }
                        } finally {
                            node.recycle()
                        }
                    }
                    if (found.isNotEmpty()) return found
                }
            } finally {
                root.recycle()
            }
        } catch (e: Exception) {
            Log.w(TAG, "address bar unreadable", e)
        }
        return ""
    }

    private fun browserApplicationRoot(pkg: String): AccessibilityNodeInfo? {
        val active = rootInActiveWindow
        if (active?.packageName?.toString() == pkg) return active
        active?.recycle()

        val interactiveWindows = windows
        try {
            for (window in interactiveWindows) {
                if (window.type != AccessibilityWindowInfo.TYPE_APPLICATION) continue
                val root = window.root ?: continue
                if (root.packageName?.toString() == pkg) return root
                root.recycle()
            }
        } finally {
            interactiveWindows.forEach { it.recycle() }
        }
        return null
    }

    private fun startDictation() {
        if (!holdRelease.beginStart()) return
        overlay?.updateState(VerenuOverlayView.State.STARTING)
        val pkg = foregroundPackage
        val editable = hasEditableFocus
        val setText = supportsSetText
        val handler = requester
        if (handler == null) {
            holdRelease.startFinished(recording = false)
            showOverlayError("Could not start recording", ErrorAction.RETRY_START)
            return
        }
        val domain = readBrowserDomain(pkg)
        if (Log.isLoggable(TAG, Log.DEBUG)) Log.d(TAG, "dictation target browser=${BROWSER_URL_BAR_IDS.containsKey(pkg)} siteFound=${domain.isNotEmpty()}")
        handler.post {
            val backendUp = ensureBackendRunning(waitMs = BACKEND_START_WAIT_MS)
            if (!backendUp) {
                mainHandler.post {
                    holdRelease.startFinished(recording = false)
                    showOverlayError("Verenu is still starting — try again", ErrorAction.RETRY_START)
                }
                return@post
            }
            if (!startDictationService()) {
                bridge.reportServiceFailure()
                mainHandler.post {
                    holdRelease.startFinished(recording = false)
                    showOverlayError("Could not start the microphone", ErrorAction.RETRY_START)
                }
                return@post
            }
            val resp = try {
                bridge.startRecording(pkg, editable, setText, domain)
            } catch (e: Exception) {
                Log.w(TAG, "start recording failed", e)
                null
            }
            mainHandler.post {
                if (resp?.optBoolean("ok") == true) {
                    when (holdRelease.startFinished(recording = true)) {
                        VerenuHoldRelease.After.NOTHING -> setOverlayState(VerenuOverlayView.State.RECORDING)
                        VerenuHoldRelease.After.STOP -> {
                            setOverlayState(VerenuOverlayView.State.RECORDING)
                            stopDictation()
                        }
                        VerenuHoldRelease.After.CANCEL -> {
                            overlayState = VerenuOverlayView.State.RECORDING
                            requestCancel()
                        }
                    }
                } else {
                    holdRelease.startFinished(recording = false)
                    stopDictationService()
                    showOverlayError(
                        failureReason(resp?.optString("error"), "Could not start recording. $NO_ANSWER"),
                        ErrorAction.RETRY_START,
                    )
                }
            }
        }
    }

    private fun stopDictation() {
        if (stopRequestInFlight) return
        val handler = requester
        if (handler == null) {
            showOverlayError("Couldn't stop recording. $NO_ANSWER", ErrorAction.RETRY_STOP)
            return
        }
        stopRequestInFlight = true
        handler.post {
            val resp = try {
                bridge.stopRecording()
            } catch (e: Exception) {
                Log.w(TAG, "stop recording failed", e)
                null
            }
            mainHandler.post {
                stopRequestInFlight = false
                if (resp?.optBoolean("ok") == true) {
                    stopDictationService()
                    setOverlayState(VerenuOverlayView.State.TRANSCRIBING)
                } else {
                    showOverlayError(
                        failureReason(resp?.optString("error"), "Couldn't stop recording. $NO_ANSWER"),
                        ErrorAction.RETRY_STOP,
                    )
                }
            }
        }
    }

    private fun startDictationService(): Boolean {
        try {
            val intent = Intent(this, VerenuDictationService::class.java)
                .setAction(VerenuDictationService.ACTION_ACTIVE)
            if (Build.VERSION.SDK_INT >= 29) {
                startForegroundService(intent)
            } else {
                startService(intent)
            }
            return true
        } catch (e: Exception) {
            Log.w(TAG, "cannot start dictation service", e)
            return false
        }
    }

    private fun stopDictationService() {
        try {
            stopService(Intent(this, VerenuDictationService::class.java))
        } catch (e: Exception) {
            Log.w(TAG, "cannot stop dictation service", e)
        }
    }

    private fun focusedEditable(
        budget: VerenuInsertionBudget = VerenuInsertionBudget(SystemClock::elapsedRealtime, 350L),
    ): AccessibilityNodeInfo? {
        return try {
            val focus = findInputFocus(budget)
            if (focus != null && focus.isEditable) focus else {
                focus?.recycle()
                null
            }
        } catch (e: Exception) {
            Log.w(TAG, "focus read failed", e)
            null
        }
    }

    private fun performInsertion(
        node: AccessibilityNodeInfo,
        budget: VerenuInsertionBudget,
        seq: Long,
        dictated: String,
    ): Pair<String, Boolean> {
        if (node.isPassword) return Pair("blocked_password", false)
        if (budget.expired) return Pair("clipboard_fallback", false)
        val actions = node.actionList.map { it.id }
        // The node may be older than the last edit.
        node.refresh()
        val field = VerenuFieldText(
            text = node.text?.toString(),
            hint = if (Build.VERSION.SDK_INT >= 26) node.hintText?.toString() else null,
            showingHint = Build.VERSION.SDK_INT >= 26 && node.isShowingHintText,
            selectionStart = node.textSelectionStart,
            selectionEnd = node.textSelectionEnd,
        )
        val rewrite = field.canRewrite && actions.contains(AccessibilityNodeInfo.ACTION_SET_TEXT)
        val before = field.before
        val from = field.from
        val to = field.to
        val known = field.edgesKnown(rewrite)
        val text = bridge.formatInsertion(
            seq,
            VerenuBridge.CaretText(
                left = field.left(CONTEXT_CHARS),
                right = field.right(CONTEXT_CHARS),
                selected = field.selected(CONTEXT_CHARS),
                leftReliable = known,
                rightReliable = known,
                field = VerenuBridge.FieldNames(
                    viewId = node.viewIdResourceName?.substringAfterLast('/') ?: "",
                    webRole = node.extras.getCharSequence("AccessibilityNodeInfo.chromeRole")?.toString() ?: "",
                    hint = if (Build.VERSION.SDK_INT >= 26) node.hintText?.toString() ?: "" else "",
                    description = node.contentDescription?.toString() ?: "",
                    multiline = node.isMultiLine,
                ),
            ),
            timeoutMs = budget.remainingMs.coerceAtMost(500L).toInt(),
        ) ?: dictated

        if (budget.expired) return Pair("clipboard_fallback", false)
        val edit = VerenuInsertionEdit(before, from, to, text)
        // SET_TEXT and PASTE can both report success while Android silently
        // truncates the edit (Samsung launcher search has a 100-unit limit).
        // Preserve the field and copy the full dictation instead of leaving
        // a partial insertion that the user might then paste again.
        if (!edit.fits(node.maxTextLength, node.viewIdResourceName)) return Pair("blocked_length", false)
        val merged = edit.text
        if (!rewrite) {
            return Pair("clipboard_fallback", pasteAtCaret(node, budget, text, before, merged, canConfirm = field.canRewrite))
        }
        val set = node.performAction(
            AccessibilityNodeInfo.ACTION_SET_TEXT,
            Bundle().apply {
                putCharSequence(
                    AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, merged,
                )
            },
        )
        val confirmation = if (set) confirmInsertion(node, budget, before, merged)
            else if (budget.expired) VerenuInsertionBudget.Confirmation.UNAVAILABLE
            else VerenuInsertionBudget.Confirmation.UNCHANGED
        if (confirmation == VerenuInsertionBudget.Confirmation.LANDED) {
            val cursor = edit.cursor
            if (!budget.expired) node.performAction(
                AccessibilityNodeInfo.ACTION_SET_SELECTION,
                Bundle().apply {
                    putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, cursor)
                    putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, cursor)
                },
            )
            return Pair("direct_accessibility", true)
        }
        if (confirmation == VerenuInsertionBudget.Confirmation.UNAVAILABLE) {
            return Pair("clipboard_fallback", false)
        }
        return Pair("clipboard_fallback", pasteAtCaret(node, budget, text, before, merged))
    }

    private fun confirmInsertion(
        node: AccessibilityNodeInfo,
        budget: VerenuInsertionBudget,
        before: String,
        expected: String,
    ): VerenuInsertionBudget.Confirmation = budget.confirm(
        before,
        expected,
        refreshText = {
            if (node.refresh()) {
                if (Build.VERSION.SDK_INT >= 26 && node.isShowingHintText) ""
                else node.text?.toString()
            } else null
        },
        pause = { Thread.sleep(50L) },
    )

    private fun pasteAtCaret(
        node: AccessibilityNodeInfo,
        budget: VerenuInsertionBudget,
        text: String,
        before: String,
        expected: String,
        canConfirm: Boolean = true,
    ): Boolean {
        return try {
            if (budget.expired) return false
            val clipboard = getSystemService(CLIPBOARD_SERVICE) as ClipboardManager
            clipboard.setPrimaryClip(ClipData.newPlainText("Verenu dictation", text))
            val pasted = node.performAction(AccessibilityNodeInfo.ACTION_PASTE)
            // A field that hides its text can only report that the paste was accepted.
            val landed = pasted && (!canConfirm || confirmInsertion(node, budget, before, expected) ==
                VerenuInsertionBudget.Confirmation.LANDED)
            if (landed) clipboard.clearPrimaryClip()
            landed
        } catch (e: Exception) {
            Log.w(TAG, "paste at caret failed", e)
            false
        }
    }

    private fun copyToClipboard(text: String): Boolean = try {
        val clipboard = getSystemService(CLIPBOARD_SERVICE) as ClipboardManager
        clipboard.setPrimaryClip(ClipData.newPlainText("Verenu dictation", text))
        true
    } catch (e: Exception) {
        Log.w(TAG, "clipboard fallback failed", e)
        false
    }

    private fun schedulePoll(delayMs: Long) {
        poller?.postDelayed({ poll() }, delayMs)
    }

    private fun poll() {
        syncDeviceLockState()
        var syncMutingEnabled = false
        try {
            val askedAtMs = SystemClock.elapsedRealtime()
            val snapshot = bridge.getState()
            syncMutingEnabled = snapshot?.syncMutingEnabled == true
            audioMuteActive = snapshot?.audioMuteRequested ?: false
            val up = snapshot != null
            if (up && !backendWasUp) {
                hydrateCredentials()
            }
            backendWasUp = up
            val who = snapshot?.mutedBy?.takeIf { VerenuAudioMute.holds(this) }
            mainHandler.post {
                // The answer can take seconds, and the phone can have been locked meanwhile.
                syncDeviceLockState()
                screenOff = getSystemService(PowerManager::class.java)?.isInteractive == false
                if (!heard && askedAtMs > unmuteAnsweredAtMs) {
                    showMutedBy(who)
                }
                // It has no keyboard to follow, so nothing else puts it in its place.
                if (mutedAlone()) refreshOverlayVisibility()
            }
            if (snapshot != null) {
                onBridgeState(snapshot, askedAtMs)
            } else if (!keyboardVisible) {
                ensureBackendRunning(waitMs = 0L)
            }
        } catch (e: Exception) {
            audioMuteActive = false
            Log.w(TAG, "bridge poll failed", e)
        }
        schedulePoll(
            nextPollDelayMs(
                recording = overlayState == VerenuOverlayView.State.RECORDING,
                audioMuteActive = audioMuteActive,
                overlayAttached = overlayAttached,
                syncMutingEnabled = syncMutingEnabled,
            ),
        )
    }

    private fun onBridgeState(snapshot: BridgeStateSnapshot, askedAtMs: Long) {
        applyPlacementSettings(snapshot)
        if (snapshot.keystorePending) {
            try {
                val pending = bridge.takeKeystorePending()
                if (pending != null) {
                    try {
                        writeCredentialWithConsent(pending.second, { bridge.hasNetworkConsent() }) {
                            keystore.save(pending.first, pending.second)
                            keystore.pushAll(bridge)
                        }
                    } catch (e: Exception) {
                        Log.e(TAG, "keystore rotation failed", e)
                    }
                }
            } catch (e: Exception) {
                Log.w(TAG, "keystore drain failed", e)
            }
        }

        backendRecording = snapshot.lifecycle == "recording"
        val bridgeError = snapshot.lastError
        if (bridgeError != null && isDictationActive() && bridgeError.ageMs < 120_000L &&
            SystemClock.elapsedRealtime() - bridgeError.ageMs > errorShownAtMs
        ) {
            stopDictationService()
            mainHandler.post {
                showOverlayError(bridgeError.message)
            }
            return
        }

        if (isDictationActive()) {
            when (snapshot.pillStage) {
                "cleaning" -> if (overlayState == VerenuOverlayView.State.TRANSCRIBING) {
                    setOverlayState(VerenuOverlayView.State.CLEANING)
                }
                "pasting" -> setOverlayState(VerenuOverlayView.State.INSERTING)
            }
            val level = snapshot.audioLevel
            val envelope = snapshot.audioEnvelope
            mainHandler.post {
                if (envelope.isNotEmpty()) overlay?.setEnvelope(envelope) else overlay?.setAudioLevel(level)
            }
            if (!snapshot.dictationActive && !cancelRequestInFlight &&
                overlayState == VerenuOverlayView.State.RECORDING
            ) {
                setOverlayState(VerenuOverlayView.State.TRANSCRIBING)
            }

            if (snapshot.lifecycle == "idle" &&
                !snapshot.dictationActive &&
                snapshot.pendingInsertion == null &&
                askedAtMs > retryAnsweredAtMs &&
                overlayState != VerenuOverlayView.State.RECORDING
            ) {
                stopDictationService()
                setOverlayState(VerenuOverlayView.State.IDLE)
                if (!shouldShowOverlay()) hideOverlay()
            }
        }

        val current = snapshot.pendingInsertion
        if (current == null) {
            lastInsertedSeq = -1L
            lastInsertedPackage = ""
            return
        }
        if (current.seq != lastSeenPendingSeq) {
            lastSeenPendingSeq = current.seq
            lastInsertAttemptMs = 0L
        }
        if (current.seq == lastInsertedSeq) {
            val now = System.currentTimeMillis()
            if (now - lastInsertionAckAttemptMs > INSERT_RETRY_MS) {
                lastInsertionAckAttemptMs = now
                val ack = bridge.ackInsertion(
                    current.seq,
                    true,
                    lastInsertedStrategy,
                    null,
                    lastInsertedPackage,
                )
                if (ack?.optBoolean("ok") == true) {
                    lastInsertedSeq = -1L
                    lastInsertedPackage = ""
                }
            }
            return
        }

        val now = System.currentTimeMillis()
        val lookupStartedAt = SystemClock.elapsedRealtime()
        val canAttempt = now - lastInsertAttemptMs > INSERT_ATTEMPT_MS
        if (!canAttempt) return

        val budget = VerenuInsertionBudget(SystemClock::elapsedRealtime)
        val node = focusedEditable(budget)
        if (node != null && insertionTargetAvailable(node)) {
            lastInsertAttemptMs = now
            val insertedPackage = node.packageName?.toString().orEmpty()
            val (strategy, ok) = try {
                performInsertion(node, budget, current.seq, current.text)
            } catch (e: Exception) {
                Log.w(TAG, "insertion target unavailable", e)
                Pair("clipboard_fallback", false)
            } finally {
                node.recycle()
            }
            val blockedPassword = strategy == "blocked_password"
            val lengthLimited = strategy == "blocked_length"
            val manualCopy = !ok && !blockedPassword &&
                copyToClipboard(current.text)
            val ack = bridge.ackInsertion(
                current.seq,
                ok,
                strategy,
                if (blockedPassword) "password_field" else if (lengthLimited) "field_limit" else null,
                insertedPackage,
                discard = blockedPassword || manualCopy,
                copied = manualCopy,
            )
            if (ok || manualCopy) {
                lastInsertedSeq = current.seq
                lastInsertedStrategy = if (ok) strategy else "clipboard_fallback"
                lastInsertedPackage = insertedPackage
                lastInsertionAckAttemptMs = System.currentTimeMillis()
                stopDictationService()
                if (ok) {
                    setOverlayState(VerenuOverlayView.State.IDLE, done = true)
                } else {
                    mainHandler.post {
                        showOverlayError(
                            if (lengthLimited) "Too long for this field — copied instead"
                            else "Couldn't insert — copied instead",
                            ErrorAction.DISMISS,
                        )
                    }
                }
            } else if (ack?.optBoolean("ok") == true || !ok) {
                stopDictationService()
                if (blockedPassword) {
                    mainHandler.post {
                        showOverlayError(
                            "Dictation is disabled in password fields",
                            ErrorAction.DISMISS,
                        )
                    }
                } else {
                    mainHandler.post {
                        showOverlayError(
                            "Couldn't insert — refocus the field and retry",
                            ErrorAction.RETRY_INSERTION,
                        )
                    }
                }
            }
            return
        }
        node?.recycle()

        val waitedMs = current.ageMs + (SystemClock.elapsedRealtime() - lookupStartedAt)
        if (waitedMs >= INSERT_WAIT_FOR_FIELD_MS) {
            lastInsertAttemptMs = now
            val copied = copyToClipboard(current.text)
            bridge.ackInsertion(
                current.seq,
                false,
                "clipboard_fallback",
                if (waitedMs >= INSERT_GIVE_UP_MS) "expired" else "no_target",
                foregroundPackage,
                discard = true,
                copied = copied,
            )
            lastInsertedSeq = current.seq
            lastInsertedStrategy = "clipboard_fallback"
            lastInsertedPackage = foregroundPackage
            stopDictationService()
            mainHandler.post {
                showOverlayError(
                    if (copied) "No text field — copied instead" else "No text field to paste into",
                    ErrorAction.DISMISS,
                )
            }
        }
    }

    private fun insertionTargetAvailable(node: AccessibilityNodeInfo): Boolean {
        val owner = node.packageName?.toString().orEmpty()
        return VerenuFocusPackages.isInsertionField(owner, defaultImePackage())
    }
}
