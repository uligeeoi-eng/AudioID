package com.audioid.app.ui.model

import androidx.compose.runtime.Immutable
import org.json.JSONObject

enum class QueueRun(val wire: String) {
    Idle("idle"), Running("running"), Pausing("pausing"), Paused("paused"), Cancelling("cancelling");

    companion object {
        fun from(s: String?) = values().firstOrNull { it.wire == s } ?: Idle
    }
}

@Immutable
data class CurrentItem(val id: Long, val name: String, val pct: Float)

/** 00 §8.2 `QueueState` (counters are for the current run; `remaining` is always the DB truth). */
@Immutable
data class QueueState(
    val state: QueueRun = QueueRun.Idle,
    val total: Int = 0, val done: Int = 0, val failed: Int = 0, val skipped: Int = 0, val remaining: Int = 0,
    val current: CurrentItem? = null,
    val startedAtMs: Long? = null,
    val etaMs: Long? = null,
) {
    val processed: Int get() = done + failed + skipped
    val progress: Float get() = if (total > 0) processed.toFloat() / total else 0f

    companion object {
        val IDLE = QueueState()
        fun fromJson(o: JSONObject): QueueState {
            val c = o.optJSONObject("current")
            return QueueState(
                state = QueueRun.from(o.strOrNull("state")),
                total = o.optInt("total"), done = o.optInt("done"), failed = o.optInt("failed"),
                skipped = o.optInt("skipped"), remaining = o.optInt("remaining"),
                current = c?.let { CurrentItem(it.optLong("id"), it.optString("name"), it.floatOr("pct", 0f)) },
                startedAtMs = o.longOrNull("started_at_ms"), etaMs = o.longOrNull("eta_ms"),
            )
        }
    }
}
