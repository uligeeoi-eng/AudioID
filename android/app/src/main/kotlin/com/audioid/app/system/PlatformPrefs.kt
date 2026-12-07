package com.audioid.app.system

import android.content.Context

/** Tiny platform-only state (03 §0: "permission was requested before"). No domain data lives here. */
class PlatformPrefs(ctx: Context) {
    private val prefs = ctx.getSharedPreferences("audioid_platform", Context.MODE_PRIVATE)

    fun wasAsked(permission: String): Boolean = prefs.getBoolean("asked_$permission", false)
    fun markAsked(permission: String) = prefs.edit().putBoolean("asked_$permission", true).apply()
}
