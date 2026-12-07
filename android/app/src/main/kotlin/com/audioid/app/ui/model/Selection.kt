package com.audioid.app.ui.model

import org.json.JSONObject

/** Wire selection (00 §8.2). */
sealed interface Selection {
    fun toJson(): JSONObject

    data class Ids(val ids: Collection<Long>) : Selection {
        override fun toJson() = jsonOf("ids" to jsonArrayOf(ids))
    }

    data class AllMatching(
        val q: String? = null,
        val statuses: List<String>? = null,
        val dupOnly: Boolean = false,
        val collectionId: Long? = null,
        val exceptIds: Collection<Long> = emptySet(),
    ) : Selection {
        override fun toJson(): JSONObject {
            val m = JSONObject()
            if (!q.isNullOrEmpty()) m.put("q", q)
            if (statuses != null) m.put("statuses", jsonArrayOf(statuses))
            if (dupOnly) m.put("dup_only", true)
            if (collectionId != null) m.put("collection_id", collectionId)
            val o = JSONObject().put("all_matching", m)
            if (exceptIds.isNotEmpty()) o.put("except_ids", jsonArrayOf(exceptIds))
            return o
        }
    }
}

/**
 * UI selection (01 §4): explicit ids OR "all matching the current filter except …".
 * Survives scrolling and page loading; reset when query/filter/collection change.
 */
sealed interface SelectionState {
    data class Ids(val ids: Set<Long>) : SelectionState
    data class AllMatching(val except: Set<Long>) : SelectionState

    fun contains(id: Long): Boolean = when (this) {
        is Ids -> id in ids
        is AllMatching -> id !in except
    }

    fun count(total: Int): Int = when (this) {
        is Ids -> ids.size
        is AllMatching -> (total - except.size).coerceAtLeast(0)
    }

    /** Tap on a row in selection mode; returns null when nothing remains selected. */
    fun toggle(id: Long): SelectionState? = when (this) {
        is Ids -> (if (id in ids) ids - id else ids + id).let { if (it.isEmpty()) null else Ids(it) }
        is AllMatching -> AllMatching(if (id in except) except - id else except + id)
    }

    /** "Вибрати всі (N)" toggles between all matching and nothing. */
    fun toggleAll(total: Int): SelectionState? =
        if (total > 0 && count(total) >= total) null else AllMatching(emptySet())

    /** Maps to the wire `Selection` for the view described by the arguments. */
    fun toWire(q: String?, statuses: List<String>?, dupOnly: Boolean, collectionId: Long?): Selection = when (this) {
        is Ids -> Selection.Ids(ids)
        is AllMatching -> Selection.AllMatching(q, statuses, dupOnly, collectionId, except)
    }
}
