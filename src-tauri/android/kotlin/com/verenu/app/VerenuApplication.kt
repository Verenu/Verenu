package com.verenu.app

import android.app.Application
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.UserManager
import java.io.File

class VerenuApplication : Application() {
  private val audioMute by lazy { VerenuAudioMute(this) }
  private val mediaPause by lazy { VerenuMediaPause.forDevice(this) }

  private var started = false
  private var unlockReceiver: BroadcastReceiver? = null
  private var wantsMute = false

  /** A request made before the unlock is kept, and applied by startup. */
  @Synchronized
  fun updateMediaMute(muted: Boolean) {
    wantsMute = muted
    if (started) audioMute.update(muted) else startIfUnlocked()
  }

  /** Another device wants silence, so what plays here waits. */
  fun updateMediaPause(pause: Boolean) = mediaPause.update(pause)

  override fun onCreate() {
    super.onCreate()
    if (!startIfUnlocked()) awaitUnlock()
  }

  /**
   * After a restart, a receiver can start this process before the first unlock.
   * Preferences cannot be read until then, and trying crashes the app.
   */
  private fun awaitUnlock() {
    val receiver = object : BroadcastReceiver() {
      override fun onReceive(context: Context, intent: Intent) {
        startIfUnlocked()
      }
    }
    unlockReceiver = receiver
    registerReceiver(receiver, IntentFilter(Intent.ACTION_USER_UNLOCKED))
    // The unlock can land between the first check and the registration.
    startIfUnlocked()
  }

  /**
   * Runs startup once, as soon as storage is readable. A mute request also goes
   * through here, so a late unlock broadcast cannot undo it.
   */
  @Synchronized
  private fun startIfUnlocked(): Boolean {
    if (started) return true
    if (!getSystemService(UserManager::class.java).isUserUnlocked) return false
    started = true
    unlockReceiver?.let(::unregisterReceiver)
    unlockReceiver = null
    // Restores the volume an earlier process left muted, before any new mute.
    audioMute.update(false)
    if (wantsMute) audioMute.update(true)
    removeOldAnalyticsData()
    VerenuUpdateJob.schedule(this)
    return true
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
