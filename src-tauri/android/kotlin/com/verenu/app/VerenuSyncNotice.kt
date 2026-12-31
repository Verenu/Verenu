package com.verenu.app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat

/** Says once that a sync has started that is much bigger than normal. */
internal object VerenuSyncNotice {
  private const val CHANNEL_ID = "verenu_sync"
  private const val NOTIFICATION_ID = 4303

  /** Never asks for the permission. Without it, nothing is shown. */
  private fun allowed(context: Context): Boolean {
    val manager = NotificationManagerCompat.from(context)
    return manager.areNotificationsEnabled() &&
      manager.getNotificationChannel(CHANNEL_ID)?.importance != NotificationManager.IMPORTANCE_NONE
  }

  fun show(context: Context, title: String, text: String) {
    if (!allowed(context)) return
    val manager = context.getSystemService(NotificationManager::class.java) ?: return
    manager.createNotificationChannel(
      NotificationChannel(
        CHANNEL_ID,
        context.getString(R.string.verenu_sync_channel),
        NotificationManager.IMPORTANCE_LOW,
      ),
    )
    val open = Intent(context, MainActivity::class.java)
      .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
      .putExtra(MainActivity.EXTRA_SHOW_SYNC, true)
    manager.notify(
      NOTIFICATION_ID,
      NotificationCompat.Builder(context, CHANNEL_ID)
        .setContentTitle(title)
        .setContentText(text)
        .setStyle(NotificationCompat.BigTextStyle().bigText(text))
        .setSmallIcon(R.drawable.verenu_ic_notification)
        .setAutoCancel(true)
        .setContentIntent(
          PendingIntent.getActivity(
            context, NOTIFICATION_ID, open, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
          ),
        )
        .build(),
    )
  }
}
