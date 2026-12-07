package com.audioid.app.ui.model

import androidx.compose.runtime.Immutable
import org.json.JSONObject

enum class ListenRun(val wire: String) {
    Idle("idle"), Preparing("preparing"), Listening("listening"), Cooldown("cooldown"), Stopping("stopping"), Error("error");

    companion object {
        fun from(s: String?) = values().firstOrNull { it.wire == s } ?: Idle
    }
}

@Immutable
data class NowPlaying(val trackId: Long, val name: String, val positionMs: Long)

/** 00 §8.2 `ListenState`. */
@Immutable
data class ListenState(
    val state: ListenRun = ListenRun.Idle,
    val sinceMs: Long = 0, val windowMs: Long = 0, val listenedMs: Long = 0,
    val pauseLeftMs: Long? = null, val levelDb: Float? = null,
    val confidence: Float = 0f,
    val nowPlaying: NowPlaying? = null,
    val degraded: List<String> = emptyList(),
    val indexTracks: Int? = null,
    val errorCode: String? = null,
) {
    val windowFraction: Float get() = if (windowMs > 0) (minOf(listenedMs, windowMs).toFloat() / windowMs) else 0f

    companion object {
        val IDLE = ListenState()
        fun fromJson(o: JSONObject): ListenState {
            val np = o.optJSONObject("now_playing")
            return ListenState(
                state = ListenRun.from(o.strOrNull("state")),
                sinceMs = o.optLong("since_ms"), windowMs = o.optLong("window_ms"), listenedMs = o.optLong("listened_ms"),
                pauseLeftMs = o.longOrNull("pause_left_ms"),
                levelDb = if (o.has("level_db") && !o.isNull("level_db")) o.optDouble("level_db").toFloat() else null,
                confidence = o.floatOr("confidence", 0f),
                nowPlaying = np?.let { NowPlaying(it.optLong("track_id"), it.optString("name"), it.optLong("position_ms")) },
                degraded = o.optJSONArray("degraded").strings(),
                indexTracks = o.optJSONObject("index")?.intOrNull("tracks"),
                errorCode = o.optJSONObject("error")?.strOrNull("code"),
            )
        }
    }
}

/** `listen.match` event payload. */
@Immutable
data class Match(
    val historyId: Long, val trackId: Long, val name: String, val score: Int,
    val positionMs: Long, val tsMs: Long, val notify: Boolean,
) {
    companion object {
        fun fromJson(o: JSONObject) = Match(
            historyId = o.optLong("history_id"), trackId = o.optLong("track_id"), name = o.optString("name"),
            score = o.optInt("score"), positionMs = o.optLong("position_ms"), tsMs = o.optLong("ts_ms"),
            notify = o.boolOr("notify", true),
        )
    }
}
