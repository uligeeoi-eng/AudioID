package com.audioid.app.notify

import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import android.app.Notification
import com.audioid.app.R

/** Notification channels (03 §9). Created idempotently in `AudioIdApp.onCreate`. */
object Channels {
    const val RECOGNITION = "recognition"
    const val LISTEN = "listen_status"
    const val COMPILE = "compile_status"
    const val ALERTS = "alerts"

    // notification ids (03 §9)
    const val ID_LISTEN_FGS = 1001
    const val ID_COMPILE_FGS = 1002
    const val ID_RECOGNITION_BASE = 1100   // ring 1100..1109
    const val ID_ALERT = 1200

    fun ensure(ctx: Context) {
        val nm = ctx.getSystemService(NotificationManager::class.java)
        nm.createNotificationChannel(
            NotificationChannel(RECOGNITION, ctx.getString(R.string.shell_channel_recognition), NotificationManager.IMPORTANCE_HIGH).apply {
                lockscreenVisibility = Notification.VISIBILITY_PUBLIC
            }
        )
        nm.createNotificationChannel(
            NotificationChannel(LISTEN, ctx.getString(R.string.shell_channel_listen), NotificationManager.IMPORTANCE_LOW).apply { setShowBadge(false) }
        )
        nm.createNotificationChannel(
            NotificationChannel(COMPILE, ctx.getString(R.string.shell_channel_compile), NotificationManager.IMPORTANCE_LOW).apply { setShowBadge(false) }
        )
        nm.createNotificationChannel(
            NotificationChannel(ALERTS, ctx.getString(R.string.shell_channel_alerts), NotificationManager.IMPORTANCE_DEFAULT)
        )
    }
}
