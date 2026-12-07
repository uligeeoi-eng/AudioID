package com.audioid.app.system

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.Context
import androidx.annotation.RequiresApi
import com.audioid.app.diag.AppLog
import org.json.JSONArray
import org.json.JSONObject

data class ExitRecord(val reason: Int, val reasonName: String, val timestampMs: Long, val importance: Int)

/**
 * `ApplicationExitInfo` (API 30+, 03 §12): causes of recent process deaths, for `diag.info` and the
 * W_BATTERY_OPT decision. On API 28–29 it is empty and the heuristic from the table in 03 §12 is used.
 */
class ExitInfoReader(private val ctx: Context, private val log: AppLog) {
    @Volatile var records: List<ExitRecord> = emptyList()
        private set

    fun capture() {
        if (!ApiCaps.hasExitInfo) return
        records = try {
            Api30.read(ctx)
        } catch (t: Throwable) {
            log.w(TAG, "getHistoricalProcessExitReasons failed", t)
            emptyList()
        }
        records.firstOrNull { it.reason == REASON_CRASH_NATIVE }?.let {
            log.e(TAG, "previous process died from a native crash at ${it.timestampMs}")
        }
    }

    fun toJson(): JSONArray {
        val a = JSONArray()
        for (r in records) {
            a.put(JSONObject().put("reason", r.reasonName).put("timestamp_ms", r.timestampMs).put("importance", r.importance))
        }
        return a
    }

    /** System/OEM kills and resource-limit exits (not user swipes or our own `exit`). */
    fun hasSuspiciousKill(): Boolean = records.any { it.reason in SUSPICIOUS }

    @RequiresApi(30)
    private object Api30 {
        fun read(ctx: Context): List<ExitRecord> {
            val am = ctx.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
            return am.getHistoricalProcessExitReasons(null, 0, 5).map {
                ExitRecord(it.reason, reasonName(it.reason), it.timestamp, it.importance)
            }
        }
    }

    companion object {
        private const val TAG = "exitinfo"
        const val REASON_SIGNALED = ApplicationExitInfo.REASON_SIGNALED
        const val REASON_LOW_MEMORY = ApplicationExitInfo.REASON_LOW_MEMORY
        const val REASON_CRASH_NATIVE = ApplicationExitInfo.REASON_CRASH_NATIVE
        const val REASON_EXCESSIVE_RESOURCE_USAGE = ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE
        const val REASON_OTHER = ApplicationExitInfo.REASON_OTHER
        const val REASON_FREEZER = 14   // ApplicationExitInfo.REASON_FREEZER (API 33)

        val SUSPICIOUS = setOf(REASON_SIGNALED, REASON_LOW_MEMORY, REASON_EXCESSIVE_RESOURCE_USAGE, REASON_OTHER, REASON_FREEZER)

        fun reasonName(reason: Int): String = when (reason) {
            0 -> "UNKNOWN"
            1 -> "EXIT_SELF"
            2 -> "SIGNALED"
            3 -> "LOW_MEMORY"
            4 -> "CRASH"
            5 -> "CRASH_NATIVE"
            6 -> "ANR"
            7 -> "INITIALIZATION_FAILURE"
            8 -> "PERMISSION_CHANGE"
            9 -> "EXCESSIVE_RESOURCE_USAGE"
            10 -> "USER_REQUESTED"
            11 -> "USER_STOPPED"
            12 -> "DEPENDENCY_DIED"
            13 -> "OTHER"
            14 -> "FREEZER"
            15 -> "PACKAGE_STATE_CHANGE"
            16 -> "PACKAGE_UPDATED"
            else -> "REASON_$reason"
        }
    }
}
