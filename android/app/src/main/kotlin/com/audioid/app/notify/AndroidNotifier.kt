package com.audioid.app.notify

import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context

/** Posts notifications (platform `NotificationManager`: no-ops silently when POST_NOTIFICATIONS is denied). */
class AndroidNotifier(ctx: Context, private val factory: NotificationFactory) : RecognitionPoster {
    private val nm = ctx.getSystemService(NotificationManager::class.java)

    override fun show(id: Int, title: String) {
        nm.notify(id, factory.recognition(title))
    }

    fun alert(text: String, tap: PendingIntent?) {
        nm.notify(Channels.ID_ALERT, factory.alert(text, tap))
    }

    fun update(id: Int, notification: android.app.Notification) {
        nm.notify(id, notification)
    }
}
