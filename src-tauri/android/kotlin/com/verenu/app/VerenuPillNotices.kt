package com.verenu.app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import android.util.Log
import android.widget.Toast
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat

/** Says what went wrong in a notification that leaves on its own, so the pill needs no words. */
internal class VerenuPillNotices(private val context: Context) {
    companion object {
        const val ACTION_RETRY = "com.verenu.app.action.PILL_RETRY"

        /** How long a problem stays, in the notification and on the pill. */
        const val SHOWN_MS = 6_000L
        private const val CHANNEL_ID = "verenu_dictation_problems"
        private const val NOTIFICATION_ID = 4202
    }

    private val manager = NotificationManagerCompat.from(context)

    fun show(message: String, canRetry: Boolean) {
        try {
            ensureChannel()
            if (allowed()) {
                clear()
                manager.notify(NOTIFICATION_ID, build(message, canRetry))
                return
            }
        } catch (e: Exception) {
            Log.w(VerenuAccessibilityService.TAG, "cannot post a notification", e)
        }
        Toast.makeText(context, message, Toast.LENGTH_LONG).show()
    }

    fun clear() = manager.cancel(NOTIFICATION_ID)

    private fun allowed(): Boolean =
        manager.areNotificationsEnabled() &&
            manager.getNotificationChannel(CHANNEL_ID)?.importance != NotificationManager.IMPORTANCE_NONE

    private fun ensureChannel() {
        if (manager.getNotificationChannel(CHANNEL_ID) != null) return
        manager.createNotificationChannel(
            NotificationChannel(
                CHANNEL_ID,
                context.getString(R.string.verenu_problem_channel),
                NotificationManager.IMPORTANCE_HIGH,
            ).apply {
                description = context.getString(R.string.verenu_problem_channel_desc)
                setShowBadge(false)
                setSound(null, null)
                enableVibration(false)
            },
        )
    }

    private fun build(message: String, canRetry: Boolean) =
        NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.verenu_ic_notification)
            .setContentTitle(message)
            .setStyle(NotificationCompat.BigTextStyle().setBigContentTitle(message))
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setCategory(NotificationCompat.CATEGORY_ERROR)
            .setAutoCancel(true)
            .setShowWhen(false)
            .setTimeoutAfter(SHOWN_MS)
            .setContentIntent(
                PendingIntent.getActivity(
                    context, 0, Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK), flags(),
                ),
            )
            .apply {
                if (canRetry) {
                    addAction(
                        0,
                        context.getString(R.string.verenu_action_retry),
                        PendingIntent.getBroadcast(
                            context, 0, Intent(ACTION_RETRY).setPackage(context.packageName), flags(),
                        ),
                    )
                }
            }
            .build()

    private fun flags() = PendingIntent.FLAG_UPDATE_CURRENT or
        if (Build.VERSION.SDK_INT >= 23) PendingIntent.FLAG_IMMUTABLE else 0
}
