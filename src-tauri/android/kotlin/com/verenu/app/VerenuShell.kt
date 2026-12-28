package com.verenu.app

import android.animation.ValueAnimator
import android.content.Context
import android.content.Intent
import android.graphics.Color
import android.os.Build
import android.view.HapticFeedbackConstants
import android.view.View
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.BackEventCompat
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.core.graphics.ColorUtils
import androidx.core.view.WindowCompat
import java.util.Locale

/**
 * What the phone layout asks of Android: the back gesture, touch feedback, sharing, the color behind the
 * status bar, and where the dictation pill sits. The page reaches it as `window.VerenuShell`.
 */
class VerenuShell(private val activity: ComponentActivity, private val webView: WebView) {

  /**
   * Always on. Android keeps an app that Back leaves only if the home screen opened it. Dictation or a
   * notification can start this activity too, and Android would then end it and lose the user's place.
   */
  private val back = object : OnBackPressedCallback(true) {
    override fun handleOnBackStarted(backEvent: BackEventCompat) = tell("progress", backEvent.progress)
    override fun handleOnBackProgressed(backEvent: BackEventCompat) = tell("progress", backEvent.progress)
    override fun handleOnBackCancelled() = tell("cancel", 0f)
    override fun handleOnBackPressed() {
      webView.evaluateJavascript("window.__verenuBack ? (window.__verenuBack('back', 0), 1) : 0") { handled ->
        // A page that is still loading has nothing to close.
        if (handled != "1") leaveApp()
      }
    }
  }

  init {
    webView.addJavascriptInterface(this, "VerenuShell")
    activity.onBackPressedDispatcher.addCallback(activity, back)
  }

  private fun tell(phase: String, progress: Float) {
    val at = String.format(Locale.ROOT, "%.4f", progress)
    webView.evaluateJavascript("window.__verenuBack && window.__verenuBack('$phase', $at)", null)
  }

  private fun leaveApp() {
    activity.moveTaskToBack(true)
  }

  @JavascriptInterface
  fun leave() {
    activity.runOnUiThread { leaveApp() }
  }

  /** Uses the system's own effects, so the phone's touch feedback setting decides whether anything is felt. */
  @JavascriptInterface
  fun haptic(kind: String) {
    val effect = when (kind) {
      "tick" -> if (Build.VERSION.SDK_INT >= 34) HapticFeedbackConstants.SEGMENT_TICK else HapticFeedbackConstants.CLOCK_TICK
      "firm" -> HapticFeedbackConstants.LONG_PRESS
      "done" -> if (Build.VERSION.SDK_INT >= 30) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.VIRTUAL_KEY
      else -> HapticFeedbackConstants.VIRTUAL_KEY
    }
    activity.runOnUiThread { webView.performHapticFeedback(effect) }
  }

  @JavascriptInterface
  fun share(text: String) {
    val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text)
    activity.runOnUiThread { activity.startActivity(Intent.createChooser(send, null)) }
  }

  @JavascriptInterface
  fun setTheme(dark: Boolean, color: String) {
    val page = try { Color.parseColor(color) } catch (_: IllegalArgumentException) { return }
    prefs(activity).edit().putInt(COLOR, page).putBoolean(DARK, dark).apply()
    activity.runOnUiThread {
      pageColor = page
      paint(activity, dark, page)
      showDim()
    }
  }

  private var pageColor = Color.BLACK
  private var overlay = Color.TRANSPARENT
  private var dimmed = 0f
  private var dimming: ValueAnimator? = null

  /** The page stops below the status bar, so a sheet that dims the page has to dim the bar here as well. */
  @JavascriptInterface
  fun setDim(on: Boolean, color: String) {
    val shade = try { Color.parseColor(color) } catch (_: IllegalArgumentException) { return }
    activity.runOnUiThread {
      overlay = shade
      dimming?.cancel()
      dimming = ValueAnimator.ofFloat(dimmed, if (on) 1f else 0f).apply {
        duration = DIM_MS
        addUpdateListener { dimmed = it.animatedValue as Float; showDim() }
        start()
      }
    }
  }

  private fun showDim() {
    val shade = ColorUtils.setAlphaComponent(overlay, (Color.alpha(overlay) * dimmed).toInt())
    activity.findViewById<View>(android.R.id.content)?.setBackgroundColor(ColorUtils.compositeColors(shade, pageColor))
  }

  @Volatile private var pill = ""

  /**
   * The pill in CSS pixels of this page as "left,top,right,bottom", or "" while it is hidden. The page asks
   * from its own thread several times a second, so it gets the last answer while the main thread measures again.
   */
  @JavascriptInterface
  fun pillRect(): String {
    activity.runOnUiThread { pill = measurePill() }
    return pill
  }

  private fun measurePill(): String {
    val pill = VerenuAccessibilityService.pillOnScreen() ?: return ""
    val origin = IntArray(2)
    webView.getLocationOnScreen(origin)
    val density = activity.resources.displayMetrics.density
    return listOf(pill.left - origin[0], pill.top - origin[1], pill.right - origin[0], pill.bottom - origin[1])
      .joinToString(",") { (it / density).toInt().toString() }
  }

  companion object {
    private const val COLOR = "page_color"
    private const val DARK = "dark"
    private const val DIM_MS = 260L
    private fun prefs(context: Context) = context.getSharedPreferences("verenu_shell", Context.MODE_PRIVATE)

    /** Colors the bars like the page was last time, so the app does not open in the other theme for a moment. */
    fun paintLast(activity: ComponentActivity): Boolean {
      val saved = prefs(activity)
      if (!saved.contains(COLOR)) return false
      paint(activity, saved.getBoolean(DARK, true), saved.getInt(COLOR, Color.BLACK))
      return true
    }

    private fun paint(activity: ComponentActivity, dark: Boolean, page: Int) {
      activity.findViewById<View>(android.R.id.content)?.setBackgroundColor(page)
      WindowCompat.getInsetsController(activity.window, activity.window.decorView).run {
        isAppearanceLightStatusBars = !dark
        isAppearanceLightNavigationBars = !dark
      }
    }
  }
}
