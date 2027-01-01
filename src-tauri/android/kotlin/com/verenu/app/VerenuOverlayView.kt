package com.verenu.app

import android.animation.ValueAnimator
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Rect
import android.graphics.RectF
import android.graphics.Region
import android.os.Build
import android.os.SystemClock
import android.text.TextPaint
import android.text.TextUtils
import android.util.TypedValue
import android.view.Choreographer
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.VelocityTracker
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import com.verenu.app.VerenuPillGesture.Event
import com.verenu.app.VerenuPillGlyphs.Glyph
import com.verenu.app.VerenuPillGlyphs.STROKES
import kotlin.math.PI
import kotlin.math.abs
import kotlin.math.ceil
import kotlin.math.cos
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt
import kotlin.math.sin
import kotlin.math.tan

/**
 * The dictation pill: the desktop pill's capsule and twelve strokes
 * (`src/lib/pill/engine.ts`) at thumb size, without words. It draws itself and
 * runs only while something moves. The service owns the window; the view asks
 * for a new window size once per change instead of once per frame.
 */
class VerenuOverlayView(context: Context) : ViewGroup(context) {

    interface Listener {
        fun onPillTap()
        /** Someone wants to hear something, although another device asked for silence. They tapped at [uptimeMs]. */
        fun onPillUnmute(uptimeMs: Long)
        fun onPillCancel()
        fun onPillHoldStart()
        fun onPillHoldEnd()
        fun onPillHoldAbort()
        fun onPillDragStart(downX: Float, downY: Float, rawX: Float, rawY: Float)
        fun onPillDragMove(rawX: Float, rawY: Float)
        /** With the speed the finger let go at, in pixels a second. */
        fun onPillDragEnd(speedX: Float, speedY: Float, cancelled: Boolean)
        /** The capsule needs a window that holds this many pixels. */
        fun onPillResized()
    }

    enum class State { IDLE, STARTING, RECORDING, TRANSCRIBING, CLEANING, INSERTING, DONE, ERROR }

    /**
     * Another device keeps this one silent. [who] names it, [heard] is the moment after the user
     * turned the sound back on, and [alone] means there is nothing to dictate into, so the
     * speaker does not share the pill with the microphone.
     */
    data class Muted(val who: String, val heard: Boolean, val alone: Boolean)

    private class Palette(val body: Int, val line: Int, val ink: Int, val danger: Int, val shade: Float)

    companion object {
        /** Thickness of the pill, in dp. */
        const val SIZE_DP = 38f

        /** Room around the capsule for its shadow and for springs that overshoot. */
        private const val PAD_DP = 8f

        // Capsule units, where the capsule is 32 thick, as on the desktop.
        private const val SHORT = 32f
        private const val VOICE = 72f
        private const val HANDS = 110f

        private const val X = 0
        private const val Y = STROKES
        private const val ANGLE = STROKES * 2
        private const val HALF = STROKES * 3
        private const val THICK = STROKES * 4
        private const val GLOW = STROKES * 5
        private const val BEND = STROKES * 6
        private const val W = STROKES * 7
        private const val H = W + 1
        private const val SHOWN = W + 2
        private const val VEIL = W + 3
        private const val BUTTONS = W + 4
        private const val LIFT = W + 5
        private const val INK = W + 6
        private const val RIM = W + 9
        private const val SIZE = W + 12
        /** Which end of a longer capsule the mark is at, how much of the name and of the second mark shows, and how far its cross has turned into waves. */
        private const val END = W + 13
        private const val LABEL = W + 14
        private const val PAIR = W + 15
        private const val HEARD = W + 16
        private const val COUNT = W + 17

        /** The microphone and the speaker side by side. */
        private const val BOTH = 66f
        private const val NAMED_MS = 2_000L

        private val GROW = VerenuFeel(18.5, 0.82)
        private val SHRINK = VerenuFeel(23.0, 0.9)
        private val INKS = listOf(28.0, 26.0, 24.0, 22.0).map { VerenuFeel(it, 0.84) }
        private val VOICED = VerenuFeel(60.0, 1.0)
        private val GLOWS = VerenuFeel(30.0, 1.0)
        private val ENTER = VerenuFeel(40.0, 1.0)
        private val POP = VerenuFeel(22.0, 0.8)
        private val LEAVE = VerenuFeel(34.0, 1.0)

        /** How far the pill comes in from its edge, and how far it sinks into the hide area. */
        private const val SLIDE_DP = 16f
        private const val SINK_DP = 44f
        private val TINT = VerenuFeel(26.0, 1.0)

        private const val DONE_MS = 650L

        /** The entrance is over well before this. Still unseen by then, it got no frames. */
        private const val ENTRANCE_TIMEOUT_MS = 400L
        private const val RETRY_AFTER_MS = 900L
    }

    var listener: Listener? = null

    private val density = resources.displayMetrics.density
    private val springs = VerenuSprings(COUNT)
    private val p = springs.position
    private val t = springs.target
    private val bars = VerenuVoiceBars()
    private val reduced = !ValueAnimator.areAnimatorsEnabled()

    private var palette = paletteFor(dark = false)
    private var dark = false
    private var size = SIZE_DP * density
    private var coverSize = 0
    private var state = State.IDLE
    private var retry = false
    private var held = false
    private var muted: Muted? = null
    /** Says who it was for a moment, then folds to the mark. */
    private var named = false
    private var label = ""
    private var glyph = Glyph.MIC
    private var alignX = 0.5f
    private var alignY = 0.5f
    private var upright = false

    /** Pixels per capsule unit. A pill that covers a bigger keyboard key is thicker, but draws the same marks. */
    private val unit = SIZE_DP * density / SHORT
    private val pad = ceil(PAD_DP * density).toInt()

    /**
     * From Android 13 a window can say which part of it takes touches, so it keeps
     * one size, with the resting circle always in the middle. Resizing it instead
     * shows one frame of the old drawing at the new place.
     */
    private val steady = Build.VERSION.SDK_INT >= 33
    private val touch = Rect()

    /** The window the capsule needs, with its padding. Read by the service. */
    var windowWidth = 0
        private set
    var windowHeight = 0
        private set

    /** The resting capsule, in pixels. */
    val restWidth get() = t[W]
    val restHeight get() = t[H]

    /** The capsule as drawn now, in pixels. */
    val shownWidth get() = p[W]
    val shownHeight get() = p[H]

    private val main = button("Dictate") { if (speaking()?.alone == true) unmute() else listener?.onPillTap() }
    private val sound = button("Unmute") { unmute() }
    private val cancel = button("Cancel dictation") { listener?.onPillCancel() }
    private val confirm = button("Stop and type") { listener?.onPillTap() }

    private val gesture = VerenuPillGesture(
        slop = ViewConfiguration.get(context).scaledTouchSlop.toFloat(),
        holdSlop = 24 * density,
    )
    private var downX = 0f
    private var downY = 0f
    private var lastRawX = 0f
    private var lastRawY = 0f
    private var downRawX = 0f
    private var downRawY = 0f
    private var speed: VelocityTracker? = null
    /** The button under the thumb when it came down, and whether that was the speaker on its own. */
    private var target: View? = null
    private var onSpeaker = false
    private val longPress = Runnable {
        val canDictate = (state == State.IDLE || state == State.DONE) && pressedStill() === main && !onSpeaker
        gesture.longPress(canDictate, SystemClock.uptimeMillis()).forEach(::dispatch)
    }

    init {
        setWillNotDraw(false)
        for (i in ANGLE until HALF) springs.near[i] = 0.012f
        for (i in GLOW until W) springs.near[i] = 0.01f
        for (i in SHOWN..LIFT) springs.near[i] = 0.006f
        for (i in INK until END) springs.near[i] = 0.5f
        for (i in END until COUNT) springs.near[i] = 0.01f
        springs.snap(SHOWN, 0f)
        springs.snap(VEIL, 1f)
        aim(jump = true)
    }

    private fun button(label: String, press: () -> Unit) = View(context).apply {
        contentDescription = label
        isFocusable = false
        setOnClickListener { press() }
        this@VerenuOverlayView.addView(this)
    }

    // ---------- what to show ----------

    fun updateState(next: State, canRetry: Boolean = false) {
        if (state == next && retry == canRetry) return
        if ((next == State.STARTING || next == State.RECORDING) && !listening()) bars.reset()
        state = next
        retry = canRetry
        removeCallbacks(settle)
        if (next == State.DONE) postDelayed(settle, DONE_MS)
        if (next == State.ERROR && canRetry) postDelayed(settle, RETRY_AFTER_MS)
        aim()
    }

    /** The check makes way for the microphone, and the error mark for the retry arrow. */
    private val settle = Runnable {
        if (state == State.DONE) state = State.IDLE else retryShown = true
        aim()
        retryShown = false
    }
    private var retryShown = false

    /** Shows who keeps this device silent. A dictation here comes first. */
    fun setMuted(next: Muted?) {
        val before = muted
        if (before == next) return
        muted = next
        if (next != null && before == null && next.alone) {
            named = true
            postDelayed(fold, NAMED_MS)
        } else if (next == null || next.heard || !next.alone) {
            named = false
            removeCallbacks(fold)
        }
        if (next != null) {
            val most = resources.displayMetrics.widthPixels * 0.75f - size * 1.5f
            // In the middle, because the end tells two devices with the same name apart.
            label = TextUtils.ellipsize("Muted by ${next.who}", words, most, TextUtils.TruncateAt.MIDDLE).toString()
        }
        aim(jump = p[SHOWN] < 0.05f)
    }

    private val fold = Runnable {
        named = false
        aim()
    }

    /** When the finger that is pressing a button left the screen. A screen reader presses without one. */
    private var releasedAtMs: Long? = null

    private fun unmute() {
        if (speaking()?.heard == false) listener?.onPillUnmute(releasedAtMs ?: SystemClock.uptimeMillis())
    }

    private fun speaking() = muted.takeIf { state == State.IDLE }

    /** While the thumb holds the pill there is nothing to press, so it has no buttons. */
    fun setHeld(value: Boolean) {
        if (held == value) return
        held = value
        aim()
    }

    fun setDark(value: Boolean) {
        if (dark == value) return
        dark = value
        palette = paletteFor(value)
        aim()
    }

    /** Matches the pill to the keyboard key it covers. Zero gives it its own size. */
    fun setCoverSize(px: Int) {
        if (coverSize == px) return
        coverSize = px
        size = if (px > 0) px.toFloat() else SIZE_DP * density
        aim(jump = p[SHOWN] < 0.05f)
    }

    fun setAlign(x: Float, y: Float, upright: Boolean) {
        if (alignX == x && alignY == y && this.upright == upright) return
        alignX = x
        alignY = y
        val turned = this.upright != upright
        this.upright = upright
        if (turned || muted != null) {
            aim()
        } else {
            fitWindow()
            wake()
        }
    }

    fun setLifted(lifted: Boolean, overHideArea: Boolean = false) {
        springs.aim(LIFT, if (overHideArea) 0.82f else if (lifted) 1.08f else 1f, GROW)
        springs.aim(VEIL, if (overHideArea) 0.45f else 1f, ENTER)
        if (reduced) springs.snapAll()
        wake()
    }

    fun setEnvelope(samples: FloatArray) = bars.pushEnvelope(samples)

    fun setAudioLevel(level: Float) = bars.pushLevel(level)

    private fun listening() = state == State.STARTING || state == State.RECORDING

    private fun hands() = listening() && !held

    private fun paletteFor(dark: Boolean) = if (dark) {
        Palette(0xFF0F0E0E.toInt(), 0xFF2C2B2B.toInt(), 0xFFFFFFFF.toInt(), 0xFFFF8F80.toInt(), 0.12f)
    } else {
        Palette(0xFFFFFFFF.toInt(), 0xFFE3E3E2.toInt(), 0xFF111110.toInt(), 0xFFB91C1C.toInt(), 0.05f)
    }

    /** Points every spring at where the current state rests. */
    private fun aim(jump: Boolean = false) {
        val before = glyph
        val speaking = speaking()
        val both = speaking != null && !speaking.alone
        glyph = when (state) {
            State.IDLE -> if (speaking?.alone != true) Glyph.MIC else if (speaking.heard) Glyph.SOUND else Glyph.SILENT
            State.STARTING, State.RECORDING -> if (upright) Glyph.COLUMN else Glyph.ROW
            State.TRANSCRIBING -> Glyph.SPOKES
            State.CLEANING, State.INSERTING -> Glyph.RING
            State.DONE -> Glyph.CHECK
            State.ERROR -> if (retry && (retryShown || before == Glyph.RETRY)) Glyph.RETRY else Glyph.BANG
        }
        val long = size + ((if (hands()) HANDS else if (listening()) VOICE else SHORT) - SHORT) * unit
        val w = when {
            speaking != null && named -> size + words.measureText(label) + 6 * unit
            both && !upright -> size + (BOTH - SHORT) * unit
            upright -> size
            else -> long
        }
        val h = if (both && upright) size + (BOTH - SHORT) * unit else if (upright) long else size
        // The mark stays at the end that the capsule grows away from.
        val end = if (speaking == null) 0f else if ((if (both && upright) alignY else alignX) > 0.5f) 1f else -1f
        if (max(p[W], p[H]) - p[SIZE] < unit) springs.snap(END, end) else springs.aim(END, end, GROW)
        springs.aim(LABEL, if (speaking != null && named) 1f else 0f, if (named) GLOWS else LEAVE)
        springs.aim(PAIR, if (both) 1f else 0f, if (both) GLOWS else LEAVE)
        springs.aim(HEARD, if (speaking?.heard == true) 1f else 0f, INKS[0])
        springs.aim(W, w, if (w < p[W]) SHRINK else GROW)
        springs.aim(H, h, if (h < p[H]) SHRINK else GROW)
        springs.aim(SIZE, size, if (size < p[SIZE]) SHRINK else GROW)
        val mark = VerenuPillGlyphs.of(glyph)
        for (i in 0 until STROKES) {
            val o = i * VerenuPillGlyphs.FIELDS
            val feel = INKS[i / 3]
            springs.aim(X + i, mark[o], feel)
            springs.aim(Y + i, mark[o + 1], feel)
            // The nearest equivalent angle, so a stroke never spins to get there.
            val turns = ((p[ANGLE + i] - mark[o + 2]) / PI).roundToInt()
            springs.aim(ANGLE + i, mark[o + 2] + (turns * PI).toFloat(), feel)
            // Drawn from its other end, a stroke bends the other way.
            springs.aim(BEND + i, if (turns % 2 == 0) mark[o + 6] else -mark[o + 6], feel)
            springs.aim(HALF + i, mark[o + 3], if (listening()) VOICED else feel)
            springs.aim(THICK + i, mark[o + 4], feel)
            springs.aim(GLOW + i, mark[o + 5], GLOWS)
            springs.ambient[HALF + i] = listening()
            springs.ambient[GLOW + i] = working()
        }
        val ink = if (state == State.ERROR) palette.danger else palette.ink
        val rim = if (state == State.ERROR) mix(palette.body, palette.danger, 0.55f) else palette.line
        for (c in 0 until 3) {
            springs.aim(INK + c, channel(ink, c).toFloat(), TINT)
            springs.aim(RIM + c, channel(rim, c).toFloat(), TINT)
        }
        springs.aim(BUTTONS, if (hands()) 1f else 0f, if (hands()) GLOWS else LEAVE)
        if (t[LIFT] == 0f) springs.snap(LIFT, 1f)
        if (jump) {
            springs.snapAll()
        } else if (reduced) {
            // Nothing slides: the new mark appears in place and fades in.
            springs.snapAll()
            if (glyph != before) {
                springs.snap(VEIL, 0f)
                springs.aim(VEIL, 1f, TINT)
            }
        }
        describeButtons()
        fitWindow()
        wake()
    }

    private fun working() = glyph == Glyph.SPOKES || glyph == Glyph.RING

    private fun describeButtons() {
        main.contentDescription = when (state) {
            State.IDLE -> if (speaking()?.alone == true) unmuteWords() else "Dictate"
            State.STARTING, State.RECORDING -> "Recording. Stop and type"
            State.ERROR -> if (retry) "Dictation failed. Try again" else "Dictation failed"
            State.DONE -> "Done"
            else -> "Writing your text"
        }
        sound.contentDescription = unmuteWords()
        sound.visibility = if (speaking()?.alone == false) VISIBLE else GONE
        val visible = if (hands()) VISIBLE else GONE
        cancel.visibility = visible
        confirm.visibility = visible
    }

    private fun unmuteWords() = muted?.let { if (it.heard) "Sound is back on" else "Muted by ${it.who}. Unmute this device" }

    // ---------- the window ----------

    /** Where the point the pill is anchored to sits in the window. */
    val homeX get() = if (steady) windowWidth / 2f + (alignX - 0.5f) * SIZE_DP * density else pad + (windowWidth - pad * 2) * alignX
    val homeY get() = if (steady) windowHeight / 2f + (alignY - 0.5f) * SIZE_DP * density else pad + (windowHeight - pad * 2) * alignY

    private fun fitWindow(atRest: Boolean = false) {
        if (!steady) return resizeWindow(atRest)
        val side = ceil(max(size, SIZE_DP * density) + max((HANDS - SHORT) * unit, t[W] - size) * 2).toInt() + pad * 2
        val changed = side > windowWidth
        if (changed) {
            windowWidth = side
            windowHeight = side
        }
        if (updateTouch() || changed) requestLayout()
        if (changed) listener?.onPillResized()
    }

    private fun updateTouch(): Boolean {
        val x = homeX - alignX * t[W]
        val y = homeY - alignY * t[H]
        val next = Rect(x.toInt() - pad, y.toInt() - pad, ceil(x + t[W]).toInt() + pad, ceil(y + t[H]).toInt() + pad)
        if (next == touch) return false
        touch.set(next)
        applyTouch()
        return true
    }

    private fun applyTouch() {
        if (Build.VERSION.SDK_INT >= 33) rootSurfaceControl?.setTouchableRegion(Region(touch))
    }

    /** Grows the window before the capsule grows, and shrinks it once the capsule has. */
    private fun resizeWindow(atRest: Boolean) {
        val w = ceil(if (atRest) t[W] else max(t[W], p[W])).toInt() + pad * 2
        val h = ceil(if (atRest) t[H] else max(t[H], p[H])).toInt() + pad * 2
        val fits = if (atRest) w == windowWidth && h == windowHeight else w <= windowWidth && h <= windowHeight
        if (fits) return
        windowWidth = if (atRest) w else max(w, windowWidth)
        windowHeight = if (atRest) h else max(h, windowHeight)
        requestLayout()
        listener?.onPillResized()
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) = setMeasuredDimension(windowWidth, windowHeight)

    override fun onLayout(changed: Boolean, l: Int, top: Int, r: Int, b: Int) {
        val x = (homeX - alignX * t[W]).toInt()
        val y = (homeY - alignY * t[H]).toInt()
        val w = t[W].toInt()
        val h = t[H].toInt()
        val end = (size * 1.15f).toInt()
        main.layout(x, y, x + w, y + h)
        if (upright) {
            cancel.layout(x, y, x + w, y + end)
            confirm.layout(x, y + h - end, x + w, y + h)
        } else {
            cancel.layout(x, y, x + end, y + h)
            confirm.layout(x + w - end, y, x + w, y + h)
        }
        if (speaking()?.alone == false) {
            // Across from the microphone.
            val far = t[END] < 0f
            if (upright) {
                sound.layout(x, if (far) y + h / 2 else y, x + w, if (far) y + h else y + h / 2)
            } else {
                sound.layout(if (far) x + w / 2 else x, y, if (far) x + w else x + w / 2, y + h)
            }
        }
        // Pulling the pill off the edge must not also be Android's back gesture.
        if (Build.VERSION.SDK_INT >= 29) {
            systemGestureExclusionRects = listOf(Rect(x - pad, y - pad, x + w + pad, y + h + pad))
        }
    }

    // ---------- touch ----------

    override fun onInterceptTouchEvent(event: MotionEvent) = true

    override fun onTouchEvent(event: MotionEvent): Boolean {
        lastRawX = event.rawX
        lastRawY = event.rawY
        trackSpeed(event)
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN -> {
                if (!insideCapsule(event.x, event.y)) return false
                downX = event.x
                downY = event.y
                downRawX = event.rawX
                downRawY = event.rawY
                target = pressedButton()
                onSpeaker = speaking()?.alone == true
                gesture.down(event.rawX, event.rawY)
                postDelayed(longPress, holdDelayMs())
                press(true)
            }
            MotionEvent.ACTION_MOVE ->
                if (gesture.dragging) listener?.onPillDragMove(event.rawX, event.rawY)
                else gesture.move(event.rawX, event.rawY, SystemClock.uptimeMillis()).forEach(::dispatch)
            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                removeCallbacks(longPress)
                press(false)
                val cancelled = event.actionMasked == MotionEvent.ACTION_CANCEL
                releasedAtMs = event.eventTime
                gesture.up(cancelled).forEach { dispatch(it, cancelled) }
                releasedAtMs = null
                speed?.recycle()
                speed = null
            }
        }
        return true
    }

    /** The window moves with the finger, so only the place on the screen says how fast it goes. */
    private fun trackSpeed(event: MotionEvent) {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            speed?.recycle()
            speed = VelocityTracker.obtain()
        }
        val onScreen = MotionEvent.obtain(event)
        onScreen.offsetLocation(event.rawX - event.x, event.rawY - event.y)
        speed?.addMovement(onScreen)
        onScreen.recycle()
    }

    /** Quicker than Android's own long press, unless the user asked Android for more time. */
    private fun holdDelayMs(): Long {
        val system = ViewConfiguration.getLongPressTimeout().toLong()
        return if (system > 600L) system else min(system, 300L)
    }

    private fun insideCapsule(x: Float, y: Float): Boolean {
        val slack = pad.toFloat()
        val left = homeX - alignX * p[W]
        val top = homeY - alignY * p[H]
        return x in left - slack..left + p[W] + slack && y in top - slack..top + p[H] + slack
    }

    private fun press(down: Boolean) {
        if (reduced) return
        springs.aim(LIFT, if (down) 0.94f else 1f, ENTER)
        wake()
    }

    private fun dispatch(event: Event) = dispatch(event, cancelled = false)

    private fun dispatch(event: Event, cancelled: Boolean) {
        when (event) {
            Event.TAP -> pressedStill()?.performClick()
            Event.HOLD_START -> {
                performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                setHeld(true)
                listener?.onPillHoldStart()
            }
            Event.HOLD_ABORT -> {
                setHeld(false)
                listener?.onPillHoldAbort()
            }
            Event.HOLD_END -> {
                listener?.onPillHoldEnd()
                setHeld(false)
            }
            Event.DRAG_START -> {
                removeCallbacks(longPress)
                performHapticFeedback(HapticFeedbackConstants.VIRTUAL_KEY)
                setLifted(true)
                listener?.onPillDragStart(downRawX, downRawY, lastRawX, lastRawY)
            }
            Event.DRAG_END -> {
                setLifted(false)
                speed?.computeCurrentVelocity(1000, ViewConfiguration.get(context).scaledMaximumFlingVelocity.toFloat())
                listener?.onPillDragEnd(speed?.xVelocity ?: 0f, speed?.yVelocity ?: 0f, cancelled)
            }
        }
    }

    /** Buttons come and go under a thumb. Then it presses nothing, rather than what took its place. */
    private fun pressedStill() = target?.takeIf { it.visibility == VISIBLE && onSpeaker == (speaking()?.alone == true) }

    private fun pressedButton(): View = when {
        cancel.visibility == VISIBLE && inside(cancel) -> cancel
        confirm.visibility == VISIBLE && inside(confirm) -> confirm
        sound.visibility == VISIBLE && within(sound) -> sound
        else -> main
    }

    /** Without the slack the other two have, because the microphone is right beside it. */
    private fun within(view: View): Boolean {
        val middle = if (upright) (main.top + main.bottom) / 2 else (main.left + main.right) / 2
        val at = if (upright) downY else downX
        return if (t[END] < 0f) at >= middle else at < middle
    }

    private fun inside(view: View) = if (upright) {
        downY >= view.top - pad && downY < view.bottom + pad
    } else {
        downX >= view.left - pad && downX < view.right + pad
    }

    // ---------- coming and going ----------

    fun animateIn() {
        springs.aim(SHOWN, 1f, if (reduced) ENTER else POP)
        wake()
        drawnShown = 0f
        removeCallbacks(finishEntering)
        postDelayed(finishEntering, ENTRANCE_TIMEOUT_MS)
    }

    /**
     * The pill is invisible until a frame moves it in. A Galaxy Z Fold7 sometimes
     * delivers none to the overlay, so put it in place without them.
     */
    private val finishEntering = Runnable {
        if (drawnShown >= 0.5f) return@Runnable
        // A palette change can move it to shown without drawing it.
        if (p[SHOWN] < 0.5f) {
            springs.snapAll()
            fitWindow(atRest = true)
        }
        invalidate()
    }

    /** How far in the pill was the last time it was drawn. */
    private var drawnShown = 0f

    fun animateOut(sink: Boolean = false, onEnd: () -> Unit) {
        removeCallbacks(finishEntering)
        leaving = onEnd
        sinking = sink && !reduced
        springs.aim(SHOWN, 0f, if (sinking) SHRINK else LEAVE)
        wake()
        // A window that is not drawn, as behind the lock screen, gets no frames.
        postDelayed({ finishLeaving() }, 400L)
    }

    private var sinking = false

    private var leaving: (() -> Unit)? = null

    /** Also ends it early. */
    fun finishLeaving() {
        val end = leaving ?: return
        leaving = null
        stop()
        end()
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        // The window can only be told once it exists.
        if (steady) post(::applyTouch)
        wake()
    }

    override fun onDetachedFromWindow() {
        removeCallbacks(longPress)
        removeCallbacks(settle)
        removeCallbacks(fold)
        gesture.up(cancelled = true).forEach { dispatch(it, cancelled = true) }
        stop()
        super.onDetachedFromWindow()
    }

    // ---------- the loop ----------

    private var running = false
    private var lastFrameNs = 0L
    private var turn = 0f
    private val frame = object : Choreographer.FrameCallback {
        override fun doFrame(frameTimeNanos: Long) {
            if (!running) return
            step(frameTimeNanos)
            invalidate()
            if (running) Choreographer.getInstance().postFrameCallback(this)
        }
    }

    private fun wake() {
        if (running || !isAttachedToWindow) return
        running = true
        lastFrameNs = 0L
        Choreographer.getInstance().postFrameCallback(frame)
    }

    private fun stop() {
        running = false
        Choreographer.getInstance().removeFrameCallback(frame)
    }

    private fun step(now: Long) {
        val dt = if (lastFrameNs == 0L) 0.008 else ((now - lastFrameNs) / 1e9).coerceIn(0.001, 0.05)
        lastFrameNs = now
        if (listening()) sampleVoice()
        if (working()) sampleWork(dt.toFloat())
        val still = springs.advance(dt)
        if (leaving != null && p[SHOWN] < 0.02f) finishLeaving()
        if (still) {
            fitWindow(atRest = true)
            if (!listening() && !working()) stop()
        }
    }

    private fun sampleVoice() {
        val now = System.nanoTime()
        val live = state == State.RECORDING
        for (i in 0 until STROKES) {
            t[HALF + i] = if (live) bars.height(i, now) * 6.5f else 0f
            t[GLOW + i] = if (live) 1f else 0.5f
        }
    }

    /** Light runs round the strokes. Nothing rotates. */
    private fun sampleWork(dt: Float) {
        turn += dt / if (reduced) 1.8f else if (glyph == Glyph.SPOKES) 0.95f else 0.8f
        for (i in 0 until STROKES) {
            val f = (turn + i / STROKES.toFloat()) % 1f
            t[GLOW + i] = 0.24f + 0.76f * f * f
        }
    }

    // ---------- painting ----------

    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val pen = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
    }
    private val words = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
        // Larger text in Android's settings must still fit the pill. Not `density`, which is
        // this paint's own in here.
        textSize = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, 13f, resources.displayMetrics).coerceAtMost(17 * resources.displayMetrics.density)
        typeface = android.graphics.Typeface.create("sans-serif-medium", android.graphics.Typeface.NORMAL)
    }
    private val rect = RectF()
    private val curve = Path()

    override fun onDraw(canvas: Canvas) {
        val here = p[SHOWN].coerceAtLeast(0f)
        drawnShown = here
        if (here <= 0f) return
        // It is solid well before it settles, so the spring shows as movement and not as a flicker.
        val shown = if (reduced) here.coerceAtMost(1f) else (here * 1.6f).coerceAtMost(1f)
        val w = p[W]
        val h = p[H]
        val left = homeX - alignX * w
        val top = homeY - alignY * h
        val scale = p[LIFT] * if (reduced) 1f else if (sinking) 0.4f + 0.6f * here else 0.7f + 0.3f * here
        val layer = if (shown < 1f) canvas.saveLayerAlpha(null, (shown * 255).roundToInt()) else canvas.save()
        if (steady && !reduced) slide(canvas, 1f - here)
        canvas.scale(scale, scale, left + w / 2, top + h / 2)
        val radius = min(p[SIZE], min(w, h)) / 2

        rect.set(left, top, left + w, top + h)
        fill.color = palette.body
        // Before Android 9 the hardware canvas skips this; the rim is enough there.
        fill.setShadowLayer(5f * density, 0f, 1.5f * density, (palette.shade * 255).roundToInt() shl 24)
        canvas.drawRoundRect(rect, radius, radius, fill)
        fill.clearShadowLayer()

        val veil = p[VEIL].coerceIn(0f, 1f)
        val end = p[END].coerceIn(-1f, 1f) / 2
        val cx = left + w / 2 + end * (w - p[SIZE])
        val cy = top + h / 2 + end * (h - p[SIZE])
        val u = unit
        for (i in 0 until STROKES) {
            val glow = p[GLOW + i].coerceIn(0f, 1f) * veil
            if (glow < 0.02f) continue
            val half = max(0.02f, p[HALF + i])
            val dx = cos(p[ANGLE + i]) * half * u
            val dy = sin(p[ANGLE + i]) * half * u
            val x = cx + p[X + i] * u
            val y = cy + p[Y + i] * u
            // Mixed with the body instead of see-through, so touching ends never show.
            pen.color = springColor(INK, glow)
            pen.strokeWidth = max(0.5f, p[THICK + i]) * u
            val bend = p[BEND + i]
            if (abs(bend) < 0.05f) {
                canvas.drawLine(x - dx, y - dy, x + dx, y + dy, pen)
            } else {
                val out = tan(bend / 2)
                curve.rewind()
                curve.moveTo(x - dx, y - dy)
                curve.quadTo(x + dy * out, y - dx * out, x + dx, y + dy)
                canvas.drawPath(curve, pen)
            }
        }
        drawName(canvas, left, cx, cy, w, veil)
        drawSpeaker(canvas, left + w - (cx - left), top + h - (cy - top), left + w / 2, top + h / 2, veil)
        drawButtons(canvas, left, top, w, h, u, p[BUTTONS].coerceIn(0f, 1f) * veil)

        val hair = max(1f, density * 0.75f)
        pen.color = springColor(RIM, 1f)
        pen.strokeWidth = hair
        rect.inset(hair / 2, hair / 2)
        canvas.drawRoundRect(rect, radius - hair / 2, radius - hair / 2, pen)
        canvas.restoreToCount(layer)
    }

    /** Comes in from the edge the pill is on and leaves the same way. On a keyboard key it stays put. */
    private fun slide(canvas: Canvas, away: Float) {
        val far = (if (sinking) SINK_DP else SLIDE_DP) * density * away
        when {
            sinking -> canvas.translate(0f, far)
            coverSize > 0 -> Unit
            alignX == 0f || alignX == 1f -> canvas.translate(if (alignX == 1f) far else -far, 0f)
            alignY == 0f || alignY == 1f -> canvas.translate(0f, if (alignY == 1f) far else -far)
        }
    }

    private fun drawName(canvas: Canvas, left: Float, cx: Float, cy: Float, w: Float, shown: Float) {
        // It comes with the room it needs, so it never sits on the mark or outside the capsule.
        val room = ((w - p[SIZE]) / max(1f, words.measureText(label))).coerceIn(0f, 1f)
        val alpha = p[LABEL].coerceIn(0f, 1f) * room * room * shown
        if (alpha < 0.02f) return
        words.color = mix(palette.body, palette.ink, 0.88f * alpha)
        val inner = p[SIZE] / 2 - 2 * unit
        val x = if (p[END] < 0f) cx + inner else cx - inner - words.measureText(label)
        canvas.save()
        canvas.clipRect(left, cy - p[SIZE] / 2, left + w, cy + p[SIZE] / 2)
        canvas.drawText(label, x, cy - (words.ascent() + words.descent()) / 2, words)
        canvas.restore()
    }

    /** The speaker beside the microphone, and the line between them. */
    private fun drawSpeaker(canvas: Canvas, x: Float, y: Float, middleX: Float, middleY: Float, shown: Float) {
        val room = ((max(p[W], p[H]) - p[SIZE]) / ((BOTH - SHORT) * unit)).coerceIn(0f, 1f)
        val alpha = p[PAIR].coerceIn(0f, 1f) * room * room * shown
        if (alpha < 0.02f) return
        pen.color = mix(palette.body, palette.ink, 0.16f * alpha)
        pen.strokeWidth = max(1f, density)
        val reach = 7 * unit
        if (upright) canvas.drawLine(middleX - reach, middleY, middleX + reach, middleY, pen)
        else canvas.drawLine(middleX, middleY - reach, middleX, middleY + reach, pen)

        val heard = p[HEARD].coerceIn(0f, 1f)
        val from = VerenuPillGlyphs.of(Glyph.SILENT)
        val to = VerenuPillGlyphs.of(Glyph.SOUND)
        for (i in 0 until STROKES) {
            val o = i * VerenuPillGlyphs.FIELDS
            fun at(field: Int) = from[o + field] + (to[o + field] - from[o + field]) * heard
            val turn = (to[o + 2] - from[o + 2]).let { it - (it / PI).roundToInt() * PI.toFloat() }
            val angle = from[o + 2] + turn * heard
            pen.color = mix(palette.body, palette.ink, at(5) * alpha)
            pen.strokeWidth = at(4) * unit
            val dx = cos(angle) * at(3) * unit
            val dy = sin(angle) * at(3) * unit
            val sx = x + at(0) * unit
            val sy = y + at(1) * unit
            canvas.drawLine(sx - dx, sy - dy, sx + dx, sy + dy, pen)
        }
    }

    private fun drawButtons(canvas: Canvas, left: Float, top: Float, w: Float, h: Float, u: Float, shown: Float) {
        // They come in as the capsule opens, so they never sit on the voice.
        val room = (((max(w, h) - p[SIZE]) / u - (VOICE - SHORT)) / (HANDS - VOICE)).coerceIn(0f, 1f)
        val alpha = shown * room * room
        if (alpha < 0.02f) return
        val end = p[SIZE] / 2
        val cancelX = if (upright) left + w / 2 else left + end
        val cancelY = if (upright) top + end else top + h / 2
        val confirmX = if (upright) left + w / 2 else left + w - end
        val confirmY = if (upright) top + h - end else top + h / 2

        pen.color = mix(palette.body, palette.ink, 0.85f * alpha)
        pen.strokeWidth = 1.6f * u
        val a = 3.7f * u
        canvas.drawLine(cancelX - a, cancelY - a, cancelX + a, cancelY + a, pen)
        canvas.drawLine(cancelX - a, cancelY + a, cancelX + a, cancelY - a, pen)

        fill.color = mix(palette.body, palette.ink, alpha)
        canvas.drawCircle(confirmX, confirmY, 10f * u, fill)
        pen.color = mix(fill.color, palette.body, alpha)
        canvas.drawLine(confirmX - 4f * u, confirmY + 0.2f * u, confirmX - 1.2f * u, confirmY + 3f * u, pen)
        canvas.drawLine(confirmX - 1.2f * u, confirmY + 3f * u, confirmX + 4.2f * u, confirmY - 3f * u, pen)
    }

    private fun channel(color: Int, c: Int) = color shr (16 - c * 8) and 0xFF

    private fun mix(from: Int, to: Int, amount: Float): Int {
        var out = 0xFF000000.toInt()
        for (c in 0 until 3) {
            val a = channel(from, c)
            out = out or ((a + (channel(to, c) - a) * amount).roundToInt() shl (16 - c * 8))
        }
        return out
    }

    private fun springColor(first: Int, amount: Float): Int {
        var out = 0xFF000000.toInt()
        for (c in 0 until 3) {
            val body = channel(palette.body, c)
            out = out or ((body + (p[first + c] - body) * amount).roundToInt().coerceIn(0, 255) shl (16 - c * 8))
        }
        return out
    }

    fun debugDescribe() =
        "pill state=$state glyph=$glyph muted=${muted?.let { if (it.alone) "alone" else "beside" }} ${p[W].toInt()}x${p[H].toInt()} window=${windowWidth}x$windowHeight shown=${p[SHOWN]} running=$running"
}
