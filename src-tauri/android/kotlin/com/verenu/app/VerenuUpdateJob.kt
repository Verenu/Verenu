package com.verenu.app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import java.io.File
import java.util.concurrent.TimeUnit

/**
 * Checks for an update about once a day while the app is closed. The check itself is the one in
 * `api/updater.rs` that the app also uses, so the channel, version and asset rules are the same.
 */
class VerenuUpdateJob : JobService() {
  override fun onStartJob(params: JobParameters): Boolean {
    // Without a notification there is nothing to do here: the app checks again when it opens.
    if (!VerenuUpdateNotice.allowed(this)) return false
    Thread {
      val version = try {
        System.loadLibrary("verenu")
        updateToAnnounce(applicationInfo.dataDir)
      } catch (error: UnsatisfiedLinkError) {
        Log.e(TAG, "update check unavailable", error)
        null
      }
      if (version != null) VerenuUpdateNotice.show(this, version)
      jobFinished(params, false)
    }.start()
    return true
  }

  override fun onStopJob(params: JobParameters): Boolean = true

  private external fun updateToAnnounce(dataDir: String): String?

  companion object {
    private const val TAG = "VerenuUpdateJob"
    private const val JOB_ID = 4301

    /** Scheduling again would restart the day, so an existing job is kept. */
    fun schedule(context: Context) {
      val scheduler = context.getSystemService(JobScheduler::class.java) ?: return
      if (scheduler.getPendingJob(JOB_ID) != null) return
      scheduler.schedule(
        JobInfo.Builder(JOB_ID, ComponentName(context, VerenuUpdateJob::class.java))
          .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
          .setPeriodic(TimeUnit.DAYS.toMillis(1))
          .setPersisted(true)
          .build(),
      )
    }
  }
}

internal object VerenuUpdateNotice {
  private const val CHANNEL_ID = "verenu_updates"
  private const val NOTIFICATION_ID = 4302

  fun allowed(context: Context): Boolean {
    val manager = NotificationManagerCompat.from(context)
    return manager.areNotificationsEnabled() &&
      manager.getNotificationChannel(CHANNEL_ID)?.importance != NotificationManager.IMPORTANCE_NONE
  }

  fun show(context: Context, version: String) {
    val manager = context.getSystemService(NotificationManager::class.java) ?: return
    manager.createNotificationChannel(
      NotificationChannel(
        CHANNEL_ID,
        context.getString(R.string.verenu_updates_channel),
        NotificationManager.IMPORTANCE_DEFAULT,
      ),
    )
    val open = Intent(context, MainActivity::class.java)
      .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      .putExtra(MainActivity.EXTRA_SHOW_UPDATE, true)
    val text = context.getString(R.string.verenu_update_text, version)
    manager.notify(
      NOTIFICATION_ID,
      NotificationCompat.Builder(context, CHANNEL_ID)
        .setContentTitle(context.getString(R.string.verenu_update_title))
        .setContentText(text)
        .setStyle(NotificationCompat.BigTextStyle().bigText(text))
        .setSmallIcon(R.drawable.verenu_ic_notification)
        .setAutoCancel(true)
        .setContentIntent(
          PendingIntent.getActivity(
            context, 0, open, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
          ),
        )
        .build(),
    )
  }

  fun clear(context: Context) = NotificationManagerCompat.from(context).cancel(NOTIFICATION_ID)
}

/** Runs in the new version after an update: the downloaded APK and the prompt have done their work. */
class VerenuUpdatedReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    if (intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
    File(context.cacheDir, VerenuUpdatePolicy.DOWNLOAD_DIRECTORY).deleteRecursively()
    VerenuUpdateNotice.clear(context)
  }
}
