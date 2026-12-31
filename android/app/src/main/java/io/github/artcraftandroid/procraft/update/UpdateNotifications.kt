package io.github.artcraftandroid.procraft.update

import android.Manifest
import android.annotation.SuppressLint
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import io.github.artcraftandroid.procraft.MainActivity
import io.github.artcraftandroid.procraft.PocketActivity
import io.github.artcraftandroid.procraft.R
import io.github.artcraftandroid.procraft.tr

/**
 * The updater's notifications: the "App updates" channel, Android 13's permission check, and the
 * "Update available" notice whose tap opens the update dialog through [UpdateManager.handleIntent].
 */
object UpdateNotifications {
    private const val CHANNEL_ID = "app_updates"
    private const val NOTIFICATION_ID = 7331

    /** Creates (or updates) the update channel; called when an activity binds to [UpdateManager]. */
    fun ensureChannel(context: Context) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val manager = context.getSystemService(NotificationManager::class.java) ?: return
        val channel = NotificationChannel(
            CHANNEL_ID,
            tr("App updates"),
            NotificationManager.IMPORTANCE_DEFAULT,
        ).apply {
            description = tr("Notifications when a new version of ProCraft is ready to install")
        }
        manager.createNotificationChannel(channel)
    }

    /** Whether Android 13+'s notification permission is granted (earlier versions need none). */
    fun hasPermission(context: Context): Boolean =
        Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED

    /** Whether a notification can be posted now: the permission is granted and notifications are on. */
    fun canNotify(context: Context): Boolean =
        hasPermission(context) &&
            runCatching { NotificationManagerCompat.from(context).areNotificationsEnabled() }.getOrDefault(false)

    /** Posts the update notice, or does nothing without notification permission. */
    @SuppressLint("MissingPermission")
    fun notifyUpdate(context: Context, update: UpdateInfo) {
        if (!hasPermission(context)) return
        ensureChannel(context)
        val target = if (UpdateManager.flavorFor(context) == UpdateFlavor.POCKET) PocketActivity::class.java else MainActivity::class.java
        val intent = Intent(context, target).apply {
            addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
            putExtra(UpdateManager.EXTRA_SHOW_UPDATE, true)
        }
        val pending = PendingIntent.getActivity(
            context,
            0,
            intent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val title = tr("Update available")
        val body = tr("ProCraft {0} is ready to install.", versionBadge(update.version))
        val notification = NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_update_notification)
            .setContentTitle(title)
            .setContentText(body)
            .setStyle(NotificationCompat.BigTextStyle().bigText(body))
            .setContentIntent(pending)
            .setAutoCancel(true)
            .setOnlyAlertOnce(true)
            .setCategory(NotificationCompat.CATEGORY_STATUS)
            .setPriority(NotificationCompat.PRIORITY_DEFAULT)
            .addAction(R.drawable.ic_update_notification, tr("View Update"), pending)
            .build()
        runCatching { NotificationManagerCompat.from(context).notify(NOTIFICATION_ID, notification) }
    }

    /** Removes the update notice once the dialog is dealt with or the update is under way. */
    fun cancel(context: Context) {
        runCatching { NotificationManagerCompat.from(context).cancel(NOTIFICATION_ID) }
    }
}
