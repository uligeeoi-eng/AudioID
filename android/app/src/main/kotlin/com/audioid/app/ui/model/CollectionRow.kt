package com.audioid.app.ui.model

import androidx.compose.runtime.Immutable
import org.json.JSONObject

/** 00 §8.2 `CollectionRow`. `exclusiveCount` = songs that exist only in this library. */
@Immutable
data class CollectionRow(
    val id: Long,
    val name: String,
    val trackCount: Int,
    val compiledCount: Int,
    val exclusiveCount: Int,
    val createdAtMs: Long,
) {
    companion object {
        fun fromJson(o: JSONObject) = CollectionRow(
            id = o.optLong("id"), name = o.optString("name"),
            trackCount = o.optInt("track_count"), compiledCount = o.optInt("compiled_count"),
            exclusiveCount = o.optInt("exclusive_count"), createdAtMs = o.optLong("created_at_ms"),
        )
    }
}

/** "Усі пісні" counters (`collection.list.all`). */
@Immutable
data class CollectionCounts(val trackCount: Int = 0, val compiledCount: Int = 0) {
    companion object {
        fun fromJson(o: JSONObject?) = CollectionCounts(o?.optInt("track_count") ?: 0, o?.optInt("compiled_count") ?: 0)
    }
}
