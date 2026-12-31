package com.verenu.app

import android.content.Intent
import android.content.pm.ActivityInfo
import android.os.Bundle
import android.content.res.Configuration
import android.graphics.Color
import android.view.View
import android.webkit.JavascriptInterface
import android.webkit.WebView
import android.net.wifi.WifiManager
import android.util.Log
import androidx.activity.enableEdgeToEdge
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

class MainActivity : TauriActivity() {
  private var webView: WebView? = null
  @Volatile private var navOverlapPx = 0
  @Volatile private var imeVisible = false
  private var navBarPx = 0
  private var shown = false
  private val showSync = java.util.concurrent.atomic.AtomicBoolean(false)
  private var syncMulticastLock: WifiManager.MulticastLock? = null

  override fun onStart() {
    super.onStart()
    // Android filters multicast by default. Nearby sync discovery needs it
    // only while the app is visible; direct paired connections use unicast.
    try {
      val wifi = applicationContext.getSystemService(WIFI_SERVICE) as? WifiManager
      syncMulticastLock = wifi?.createMulticastLock("verenu-sync-discovery")?.apply {
        setReferenceCounted(false)
        acquire()
      }
    } catch (error: RuntimeException) {
      Log.w("VerenuSync", "Nearby discovery multicast unavailable", error)
    }
  }

  override fun onStop() {
    syncMulticastLock?.let { if (it.isHeld) it.release() }
    syncMulticastLock = null
    super.onStop()
  }

  override fun onWebViewCreate(webView: WebView) {
    this.webView = webView
    webView.addJavascriptInterface(object {
      @JavascriptInterface
      fun bottomInsetCssPx(): Float = navOverlapPx / resources.displayMetrics.density

      @JavascriptInterface
      fun imeVisible(): Boolean = this@MainActivity.imeVisible

      /** For a page that was not there yet when the user tapped the notification. */
      @JavascriptInterface
      fun takeShowSync(): Boolean = showSync.getAndSet(false)
    }, "VerenuInsets")
    VerenuShell(this, webView)
    webView.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> updateNavOverlap() }
  }

  private fun updateNavOverlap() {
    val view = webView ?: return
    val root = view.rootView ?: return
    val location = IntArray(2)
    view.getLocationInWindow(location)
    val bottom = location[1] + view.height
    navOverlapPx = (bottom - (root.height - navBarPx)).coerceAtLeast(0)
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    if (java.io.File(dataDir, "legal-deletion-pending").isFile) {
      VerenuKeystore(this).deleteProviderCredentials()
    }
    VerenuPendingDeletion.wipeBeforeWebView(dataDir, android.os.Process.myPid())
    theme.applyStyle(R.style.VerenuAccent, true)
    enableEdgeToEdge()
    // Android brings back a task from Recents with the intent that first started it.
    val fromRecents = (intent?.flags ?: 0) and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
    if (savedInstanceState == null && !fromRecents && intent?.getBooleanExtra(EXTRA_SHOW_SYNC, false) == true) showSync.set(true)
    super.onCreate(savedInstanceState)
    // Portrait only: Verenu has no landscape layout. (Android 16 ignores this on
    // large screens such as an unfolded foldable.)
    requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
    installSystemBarInsets()
    if (intent?.getBooleanExtra(EXTRA_BACKGROUND_START, false) == true) {
      moveTaskToBack(true)
    }
  }

  // Android recreates a task it kept in Recents with its old intent, then delivers the
  // background start here.
  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    if (!shown && intent.getBooleanExtra(EXTRA_BACKGROUND_START, false)) moveTaskToBack(true)
    if (intent.getBooleanExtra(EXTRA_SHOW_SYNC, false)) openSync()
    // A page that is still loading checks for updates by itself.
    if (intent.getBooleanExtra(EXTRA_SHOW_UPDATE, false)) {
      webView?.evaluateJavascript("window.dispatchEvent(new Event('verenu-show-update'))", null)
    }
  }

  private fun openSync() {
    showSync.set(true)
    webView?.evaluateJavascript("window.dispatchEvent(new Event('verenu-show-sync'))", null)
  }

  override fun onResume() {
    super.onResume()
    shown = true
  }

  companion object {
    const val EXTRA_BACKGROUND_START = "verenu_background_start"
    const val EXTRA_SHOW_UPDATE = "verenu_show_update"
    const val EXTRA_SHOW_SYNC = "verenu_show_sync"
  }

  private fun installSystemBarInsets() {
    val content = findViewById<View>(android.R.id.content) ?: return
    val night = (resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
      Configuration.UI_MODE_NIGHT_YES
    if (!VerenuShell.paintLast(this)) {
      content.setBackgroundColor(Color.parseColor(if (night) "#161514" else "#fcfcfa"))
    }
    val baseLeft = content.paddingLeft
    val baseTop = content.paddingTop
    val baseRight = content.paddingRight
    val baseBottom = content.paddingBottom

    ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
      val bars = insets.getInsets(
        WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
      )
      navBarPx = insets.getInsets(WindowInsetsCompat.Type.navigationBars()).bottom
      val nowVisible = insets.isVisible(WindowInsetsCompat.Type.ime())
      if (nowVisible != imeVisible) {
        imeVisible = nowVisible
        webView?.post { webView?.evaluateJavascript("window.dispatchEvent(new Event('verenu-ime'))", null) }
      }
      updateNavOverlap()
      view.setPadding(
        baseLeft + bars.left,
        baseTop + bars.top,
        baseRight + bars.right,
        if (insets.isVisible(WindowInsetsCompat.Type.ime())) {
          insets.getInsets(WindowInsetsCompat.Type.ime()).bottom
        } else {
          baseBottom
        },
      )
      insets
    }
    ViewCompat.requestApplyInsets(content)
  }
}
