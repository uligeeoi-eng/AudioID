package com.audioid.app.ui.model

import androidx.compose.runtime.Immutable
import org.json.JSONObject

/** `history.list` row (00 §8.3). `score` is the match confidence in percent. */
@Immutable
data class HistoryRow(
    val id: Long, val tsMs: Long, val trackId: Long?, val name: String, val score: Int?, val positionMs: Long?,
) {
    companion object {
        fun fromJson(o: JSONObject) = HistoryRow(
            id = o.optLong("id"), tsMs = o.optLong("ts_ms"), trackId = o.longOrNull("track_id"),
            name = o.optString("name"), score = o.intOrNull("score"), positionMs = o.longOrNull("position_ms"),
        )
    }
}
