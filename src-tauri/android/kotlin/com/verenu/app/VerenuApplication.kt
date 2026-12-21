package com.verenu.app

import android.app.Application
import java.io.File

class VerenuApplication : Application() {
  private val audioMute by lazy { VerenuAudioMute(this) }

  fun updateMediaMute(muted: Boolean) = audioMute.update(muted)

  override fun onCreate() {
    super.onCreate()
    updateMediaMute(false)
    removeOldAnalyticsData()
  }

  /** Older versions kept a second analytics identity and event queue outside the Rust backend. */
  private fun removeOldAnalyticsData() {
    val preferences = File(applicationInfo.dataDir, "shared_prefs").list().orEmpty()
      .filter { it.endsWith(".xml") }
      .map { it.removeSuffix(".xml") }
    oldAnalyticsPreferences(preferences).forEach(::deleteSharedPreferences)
    for (directory in OLD_ANALYTICS_CACHES) File(cacheDir, directory).deleteRecursively()
  }

  companion object {
    val OLD_ANALYTICS_CACHES = listOf("posthog-disk-queue", "posthog-disk-replay-queue")

    fun oldAnalyticsPreferences(names: List<String>): List<String> =
      names.filter { it == "verenu_analytics_identity" || it.startsWith("posthog-android") }
  }
}
