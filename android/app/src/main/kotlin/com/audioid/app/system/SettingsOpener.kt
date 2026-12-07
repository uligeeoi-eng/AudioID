package com.audioid.app.system

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import com.audioid.app.diag.AppLog

/** `app.open_system_settings` (03 §10). Battery opens the optimisation LIST, never the request dialog (D-29). */
class SettingsOpener(private val ctx: Context, private val log: AppLog) {
    fun open(target: String) {
        val intent = when (target) {
            "battery" -> Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)
            "notifications" -> Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, ctx.packageName)
            else -> appDetails()
        }.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        try {
            ctx.startActivity(intent)
        } catch (e: ActivityNotFoundException) {
            log.w(TAG, "settings screen '$target' not available, falling back to app details", e)
            try {
                ctx.startActivity(appDetails().addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            } catch (e2: ActivityNotFoundException) {
                log.e(TAG, "no settings activity at all", e2)
            }
        }
    }

    private fun appDetails() =
        Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", ctx.packageName, null))

    private companion object {
        const val TAG = "settings"
    }
}
