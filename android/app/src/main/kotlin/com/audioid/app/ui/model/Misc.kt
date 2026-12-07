package com.audioid.app.ui.model

import androidx.compose.runtime.Immutable
import org.json.JSONObject

@Immutable data class Perms(val recordAudio: Boolean = false, val notifications: Boolean = false, val batteryUnrestricted: Boolean = false) {
    companion object {
        fun fromJson(o: JSONObject?) = Perms(
            o?.boolOr("record_audio", false) ?: false, o?.boolOr("notifications", false) ?: false,
            o?.boolOr("battery_unrestricted", false) ?: false,
        )
    }
}

@Immutable data class SystemInfo(val thermal: String = "none", val storageFreeBytes: Long = 0) {
    companion object {
        fun fromJson(o: JSONObject?) = SystemInfo(o?.strOrNull("thermal") ?: "none", o?.optLong("storage_free_bytes") ?: 0)
    }
}

@Immutable data class Flags(val interruptedQueue: Boolean = false, val interruptedListen: Boolean = false, val outdatedCount: Int = 0) {
    companion object {
        fun fromJson(o: JSONObject?) = Flags(
            o?.boolOr("interrupted_queue", false) ?: false, o?.boolOr("interrupted_listen", false) ?: false,
            o?.optInt("outdated_count") ?: 0,
        )
    }
}

/** `library.stats`. */
@Immutable data class LibraryStats(
    val total: Int = 0, val byStatus: Map<String, Int> = emptyMap(),
    val totalDurationMs: Long = 0, val totalSizeBytes: Long = 0,
    val outdatedCount: Int = 0, val dupCount: Int = 0, val indexableCount: Int = 0,
    val indexState: String = "none",
) {
    val compiled: Int get() = byStatus["compiled"] ?: 0

    companion object {
        val EMPTY = LibraryStats()
        fun fromJson(o: JSONObject?): LibraryStats {
            if (o == null) return EMPTY
            val m = LinkedHashMap<String, Int>()
            o.optJSONObject("by_status")?.let { b -> val it = b.keys(); while (it.hasNext()) { val k = it.next(); m[k] = b.optInt(k) } }
            return LibraryStats(
                total = o.optInt("total"), byStatus = m, totalDurationMs = o.optLong("total_duration_ms"),
                totalSizeBytes = o.optLong("total_size_bytes"), outdatedCount = o.optInt("outdated_count"),
                dupCount = o.optInt("dup_count"), indexableCount = o.optInt("indexable_count"),
                indexState = o.optJSONObject("index")?.strOrNull("state") ?: "none",
            )
        }
    }
}

/** An error for inline display (dialogs): code + optional `details.reason`. */
@Immutable data class UiError(val code: String, val reason: String? = null)

@Immutable data class Rejected(val name: String, val code: String)

/** `library.pick` result (00 §8.3). */
@Immutable data class PickResult(
    val picked: Int, val added: Int, val duplicateUri: Int, val suspectedDup: Int,
    val rejected: List<Rejected>, val staged: Int, val linkedExisting: Int,
) {
    companion object {
        fun fromJson(o: JSONObject) = PickResult(
            o.optInt("picked"), o.optInt("added"), o.optInt("duplicate_uri"), o.optInt("suspected_dup"),
            o.optJSONArray("rejected").objects().map { Rejected(it.optString("name"), it.optString("code")) },
            o.optInt("staged"), o.optInt("linked_existing"),
        )
    }
}

/** `pack.import` result. */
@Immutable data class PackImportResult(
    val collectionId: Long, val collectionName: String, val added: Int, val alreadyPresent: Int, val rejected: List<Rejected>,
) {
    companion object {
        fun fromJson(o: JSONObject): PackImportResult {
            val c = o.optJSONObject("collection")
            return PackImportResult(
                c?.optLong("id") ?: 0, c?.optString("name") ?: "", o.optInt("added"), o.optInt("already_present"),
                o.optJSONArray("rejected").objects().map { Rejected(it.optString("name"), it.optString("code")) },
            )
        }
    }
}

@Immutable data class PackExportResult(val bytes: Long, val tracks: Int, val skippedNotCompiled: Int) {
    companion object {
        fun fromJson(o: JSONObject) = PackExportResult(o.optLong("bytes"), o.optInt("tracks"), o.optInt("skipped_not_compiled"))
    }
}

/** Progress of `import.progress` / `pack.progress` (latest-wins). */
@Immutable data class Progress(val phase: String, val done: Int, val total: Int) {
    companion object {
        fun fromJson(o: JSONObject) = Progress(o.optString("phase"), o.optInt("done"), o.optInt("total"))
    }
}

@Immutable data class QueueItemEvent(val id: Long, val status: TrackStatus, val errorCode: String?, val durationMs: Long?) {
    companion object {
        fun fromJson(o: JSONObject) = QueueItemEvent(
            o.optLong("id"), TrackStatus.from(o.strOrNull("status")), o.strOrNull("error_code"), o.longOrNull("duration_ms"),
        )
    }
}

/** One-shot messages for the snackbar host (texts live in strings.xml). */
sealed interface UiMsg {
    /** [reason] = `details.reason` of E_STATE (not_charging, not_visible, fgs_not_allowed, collection_limit, slot_limit). */
    data class Error(val code: String, val retryable: Boolean, val retry: (() -> Unit)? = null, val reason: String? = null) : UiMsg
    data class CompileFinished(val done: Int, val failed: Int) : UiMsg
    data class Info(val kind: InfoKind, val a: Int = 0, val b: Int = 0, val c: Int = 0) : UiMsg
}

enum class InfoKind {
    ADDED_TO_LIBRARY, REMOVED_FROM_LIBRARY, SOURCES_SCANNED, DUPLICATES_FOUND, LIBRARY_DELETED, REMOVED_FROM_QUEUE,
    BACKUP_DONE, BACKUP_RESTORED, LOGS_EXPORTED, INDEX_REBUILT, DEVICE_REMOVED, QUEUED,
}
