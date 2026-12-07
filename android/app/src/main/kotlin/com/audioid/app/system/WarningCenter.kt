package com.audioid.app.system

import org.json.JSONObject
import java.util.concurrent.ConcurrentHashMap

/**
 * Tracks shell-generated `system.warning` states (W_NOTIF_DENIED, W_BATTERY_OPT, W_THERMAL, W_STORAGE_LOW)
 * and emits an event only on change — or on every call with `reassert = true` (used after `app.snapshot`
 * so that a freshly created UI store learns about warnings that are still active).
 */
class WarningCenter(private val emit: (name: String, data: JSONObject) -> Unit) {
    private val active = ConcurrentHashMap<String, Boolean>()

    fun set(code: String, on: Boolean, reassert: Boolean = false, message: String? = null) {
        val previous = active.put(code, on) ?: false
        if (previous != on || (reassert && on)) {
            val data = JSONObject().put("code", code).put("active", on)
            if (message != null) data.put("message", message)
            emit("system.warning", data)
        }
    }

    fun isActive(code: String): Boolean = active[code] == true
}
