package com.audioid.app.ui.model

import androidx.compose.runtime.Immutable
import org.json.JSONObject

/** 00 §7.3. */
enum class TrackStatus(val wire: String) {
    New("new"), Queued("queued"), Compiling("compiling"), Compiled("compiled"),
    Failed("failed"), Outdated("outdated"), Duplicate("duplicate");

    /** A plain "Compile" makes sense (never compiled, failed, or built by an older algorithm). */
    val canCompile: Boolean get() = this == New || this == Failed || this == Outdated

    companion object {
        fun from(s: String?): TrackStatus = values().firstOrNull { it.wire == s } ?: New
    }
}

@Immutable
data class DupInfo(val kind: String?, val ofId: Long?)

/** 00 §8.2 `TrackRow`. */
@Immutable
data class TrackRow(
    val id: Long,
    val name: String,
    val size: Long,
    val durationMs: Long?,
    val durationExact: Boolean,
    val status: TrackStatus,
    val outdatedReason: String?,
    val errorCode: String?,
    val compiledAtMs: Long?,
    val addedAtMs: Long,
    val sourceOk: Boolean,
    val dup: DupInfo,
    val warnFlags: Int,
) {
    companion object {
        fun fromJson(o: JSONObject): TrackRow {
            val d = o.optJSONObject("dup")
            return TrackRow(
                id = o.optLong("id"),
                name = o.optString("name"),
                size = o.optLong("size"),
                durationMs = o.longOrNull("duration_ms"),
                durationExact = o.boolOr("duration_exact", true),
                status = TrackStatus.from(o.strOrNull("status")),
                outdatedReason = o.strOrNull("outdated_reason"),
                errorCode = o.strOrNull("error_code"),
                compiledAtMs = o.longOrNull("compiled_at_ms"),
                addedAtMs = o.optLong("added_at_ms"),
                sourceOk = o.boolOr("source_ok", true),
                dup = DupInfo(d?.strOrNull("kind"), d?.longOrNull("of_id")),
                warnFlags = o.optInt("warn_flags"),
            )
        }
    }
}

@Immutable
data class NameRef(val id: Long, val name: String)

/** `library.get` (00 §8.3). */
@Immutable
data class TrackDetail(
    val track: TrackRow,
    val dupOf: NameRef?,
    val groupMembers: List<NameRef>,
    val collections: List<NameRef>,
) {
    companion object {
        private fun ref(o: JSONObject) = NameRef(o.optLong("id"), o.optString("name"))
        fun fromJson(o: JSONObject): TrackDetail {
            val det = o.optJSONObject("details") ?: JSONObject()
            return TrackDetail(
                track = TrackRow.fromJson(o.optJSONObject("track") ?: JSONObject()),
                dupOf = det.optJSONObject("dup_of")?.let(::ref),
                groupMembers = det.optJSONArray("group_members").objects().map(::ref),
                collections = det.optJSONArray("collections").objects().map(::ref),
            )
        }
    }
}
