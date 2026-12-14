package com.resonance.music.update

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build

/**
 * The updater's two notifications, on their own "App updates" channel so the
 * person can silence them without silencing the player's:
 *
 * * a downloaded update that needs the person's yes, when the app was not on
 *   screen to ask (tapping it opens Android's own install prompt);
 * * an update that went through while nobody was looking.
 *
 * Nothing else is announced: a failed or skipped check is written on the
 * Settings screen, not pushed.
 */
internal object UpdateNotices {
    private const val CHANNEL = "updates"
    private const val ID_CONFIRM = 4101
    private const val ID_UPDATED = 4102

    fun confirm(context: Context, confirm: Intent, version: String) {
        val tap = PendingIntent.getActivity(
            context, ID_CONFIRM,
            confirm.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT
        )
        post(
            context, ID_CONFIRM,
            builder(context)
                .setContentTitle("Resonance $version is ready")
                .setContentText("Tap to install the update.")
                .setContentIntent(tap)
                .setAutoCancel(true)
                .build()
        )
    }

    fun updated(context: Context, version: String) {
        val open = context.packageManager.getLaunchIntentForPackage(context.packageName)?.let {
            PendingIntent.getActivity(context, ID_UPDATED, it, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        }
        post(
            context, ID_UPDATED,
            builder(context)
                .setContentTitle("Resonance was updated to $version")
                .setContentText("The new version is installed.")
                .apply { if (open != null) setContentIntent(open) }
                .setAutoCancel(true)
                .build()
        )
    }

    fun clearConfirm(context: Context) {
        manager(context)?.cancel(ID_CONFIRM)
    }

    private fun builder(context: Context): Notification.Builder {
        val b = if (Build.VERSION.SDK_INT >= 26) {
            ensureChannel(context)
            Notification.Builder(context, CHANNEL)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(context)
        }
        return b.setSmallIcon(android.R.drawable.stat_sys_download_done)
    }

    private fun ensureChannel(context: Context) {
        if (Build.VERSION.SDK_INT < 26) return
        val m = manager(context) ?: return
        if (m.getNotificationChannel(CHANNEL) != null) return
        m.createNotificationChannel(
            NotificationChannel(CHANNEL, "App updates", NotificationManager.IMPORTANCE_DEFAULT).apply {
                description = "A new version of Resonance that is ready to install, or was installed."
            }
        )
    }

    /** A missing notification permission (Android 13+, refused) is not an
     *  error: Settings still says the update is ready. */
    private fun post(context: Context, id: Int, n: Notification) {
        runCatching { manager(context)?.notify(id, n) }
    }

    private fun manager(context: Context): NotificationManager? =
        context.getSystemService(Context.NOTIFICATION_SERVICE) as? NotificationManager
}
