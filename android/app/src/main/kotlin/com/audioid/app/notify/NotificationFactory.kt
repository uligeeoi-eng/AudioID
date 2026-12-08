package com.audioid.app.notify

import android.app.Notification
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import com.audioid.app.R
import com.audioid.app.app.AppIntents
import com.audioid.app.service.CompileService
import com.audioid.app.service.ListenService

/** Builds notifications (03 §8, §9). Posting is done by [AndroidNotifier]. */
class NotificationFactory(private val ctx: Context) {

    fun listen(label: String): Notification =
        NotificationCompat.Builder(ctx, Channels.LISTEN)
            .setSmallIcon(R.drawable.ic_stat_audioid)
            .setContentTitle(label)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .setContentIntent(AppIntents.open(ctx, "listen"))
            .addAction(0, ctx.getString(R.string.shell_action_stop), servicePi(ListenService::class.java, ListenService.ACTION_STOP, 1))
            .build()

    /** "Компіляція N / M" + determinate progress; actions Pause (only while running) and Cancel. */
    fun compile(processed: Int, total: Int, paused: Boolean): Notification {
        val title = when {
            paused -> ctx.getString(R.string.shell_compile_paused)
            total > 0 -> ctx.getString(R.string.shell_compile_progress, processed, total)
            else -> ctx.getString(R.string.shell_compile_starting)
        }
        val b = NotificationCompat.Builder(ctx, Channels.COMPILE)
            .setSmallIcon(R.drawable.ic_stat_audioid)
            .setContentTitle(title)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .setContentIntent(AppIntents.open(ctx, "compile"))
            .setProgress(total.coerceAtLeast(0), processed.coerceIn(0, total.coerceAtLeast(0)), total <= 0 && !paused)
        if (!paused) b.addAction(0, ctx.getString(R.string.shell_action_pause), servicePi(CompileService::class.java, CompileService.ACTION_PAUSE, 2))
        b.addAction(0, ctx.getString(R.string.shell_action_cancel), servicePi(CompileService::class.java, CompileService.ACTION_CANCEL, 3))
        return b.build()
    }

    fun alert(text: String, tap: PendingIntent?): Notification =
        NotificationCompat.Builder(ctx, Channels.ALERTS)
            .setSmallIcon(R.drawable.ic_stat_audioid)
            .setContentTitle(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setAutoCancel(true)
            .setContentIntent(tap)
            .build()

    /**
     * Recognition (D-22, 03 §9): the title is the app name, and the body text is EXACTLY the file name.
     * The name sits in the body, not the title, so smartwatches show it whole instead of scrolling it
     * in the header. No subText, bigText or ticker.
     */
    fun recognition(name: String): Notification =
        NotificationCompat.Builder(ctx, Channels.RECOGNITION)
            .setSmallIcon(R.drawable.ic_stat_audioid)
            .setContentTitle(ctx.getString(R.string.app_name))
            .setContentText(name)
            .setShowWhen(false)
            .setAutoCancel(true)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .setContentIntent(AppIntents.open(ctx, "history"))
            .build()

    private fun servicePi(cls: Class<*>, action: String, requestCode: Int): PendingIntent =
        PendingIntent.getService(
            ctx, requestCode, Intent(ctx, cls).setAction(action),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
}
