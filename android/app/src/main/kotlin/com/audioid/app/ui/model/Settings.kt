package com.audioid.app.ui.model

import androidx.compose.runtime.Immutable
import org.json.JSONObject

/** Setting keys (00 §7.4). */
object SettingKeys {
    const val WINDOW_S = "listen.window_s"
    const val PAUSE_S = "listen.pause_s"
    const val SENSITIVITY = "listen.sensitivity"
    const val REPEAT_GUARD = "listen.repeat_guard"
    const val REPEAT_MIN_GAP_S = "listen.repeat_min_gap_s"
    const val ENERGY_GATE = "listen.energy_gate"
    const val ROBUST = "listen.robust"
    const val MIC_VOICE = "listen.mic_voice"
    const val AUTO_STOP_MIN = "listen.auto_stop_min"
    const val LISTEN_THREADS = "listen.threads"
    const val INDEX_RAM = "listen.index_ram_mb"
    const val CUSTOM_EVAL_MS = "listen.custom.eval_ms"
    const val CUSTOM_MIN_VOTES = "listen.custom.min_votes"
    const val CUSTOM_RATIO_X10 = "listen.custom.ratio_x10"
    const val CUSTOM_MIN_SPAN_MS = "listen.custom.min_span_ms"
    const val CUSTOM_MIN_BUCKETS = "listen.custom.min_buckets"
    const val CUSTOM_CONFIRMATIONS = "listen.custom.confirmations"
    const val CONCURRENCY = "compile.concurrency"
    const val MEMORY_LIMIT = "memory.limit_mb"
    const val ONLY_CHARGING = "compile.only_charging"
    const val AUTO_DUP_SCAN = "compile.auto_dup_scan"
    const val NOTIFY_RECOGNITION = "notify.on_recognition"
    const val NOTIFY_COMPILE_DONE = "notify.on_compile_done"
    const val HISTORY_MAX_ROWS = "history.max_rows"
    const val THEME = "ui.theme"
}

@Immutable
data class IntRangeSpec(val min: Int, val max: Int)

/** Shortest window of a session with `listen.robust` on; the core applies the same floor. */
const val ROBUST_MIN_WINDOW_S = 20

/** `settings.get` / `settings.changed`: values, defaults and ranges all come from the core. */
@Immutable
data class SettingsState(
    val values: Map<String, Any?> = emptyMap(),
    val defaults: Map<String, Any?> = emptyMap(),
    val ranges: Map<String, IntRangeSpec> = emptyMap(),
) {
    fun int(key: String, fallback: Int = 0): Int = (values[key] as? Number)?.toInt() ?: (defaults[key] as? Number)?.toInt() ?: fallback
    fun bool(key: String, fallback: Boolean = false): Boolean = values[key] as? Boolean ?: defaults[key] as? Boolean ?: fallback
    fun str(key: String, fallback: String = ""): String = values[key] as? String ?: defaults[key] as? String ?: fallback
    fun range(key: String, fMin: Int, fMax: Int): IntRangeSpec = ranges[key] ?: IntRangeSpec(fMin, fMax)
    fun withValues(v: Map<String, Any?>) = copy(values = values + v)

    /** Lowest window the slider offers, in seconds. */
    fun windowMinS(): Int {
        val min = range(SettingKeys.WINDOW_S, 8, 60).min
        return if (bool(SettingKeys.ROBUST)) maxOf(min, ROBUST_MIN_WINDOW_S) else min
    }

    /** The window the next listening session uses, in seconds. The stored value is not changed. */
    fun windowS(): Int {
        val stored = int(SettingKeys.WINDOW_S, 10)
        return if (bool(SettingKeys.ROBUST)) maxOf(stored, ROBUST_MIN_WINDOW_S) else stored
    }

    /**
     * The value to store when the window slider is moved to [picked]. While `listen.robust` is on the slider stops at
     * 20 s, so dragging back to that floor must not replace a shorter window the person chose for normal listening:
     * [original] is the stored window from before the slider was touched.
     */
    fun windowToStore(picked: Int, original: Int): Int =
        if (bool(SettingKeys.ROBUST) && picked <= ROBUST_MIN_WINDOW_S && original < ROBUST_MIN_WINDOW_S) original else picked

    companion object {
        val EMPTY = SettingsState()

        private fun JSONObject?.toMap(): Map<String, Any?> {
            if (this == null) return emptyMap()
            val m = LinkedHashMap<String, Any?>()
            val it = keys()
            while (it.hasNext()) { val k = it.next(); m[k] = if (isNull(k)) null else get(k) }
            return m
        }

        fun valuesFromJson(o: JSONObject?): Map<String, Any?> = o.toMap()

        fun fromJson(o: JSONObject?): SettingsState {
            if (o == null) return EMPTY
            val r = LinkedHashMap<String, IntRangeSpec>()
            o.optJSONObject("ranges")?.let { ro ->
                val it = ro.keys()
                while (it.hasNext()) {
                    val k = it.next()
                    val arr = ro.optJSONArray(k)
                    val obj = ro.optJSONObject(k)
                    if (arr != null && arr.length() >= 2) r[k] = IntRangeSpec(arr.optInt(0), arr.optInt(1))
                    else if (obj != null) r[k] = IntRangeSpec(obj.optInt("min"), obj.optInt("max"))
                }
            }
            val values = if (o.has("values")) o.optJSONObject("values").toMap() else o.toMap()
            return SettingsState(values, o.optJSONObject("defaults").toMap(), r)
        }
    }
}
