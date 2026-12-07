package com.audioid.app.ui.model

import org.json.JSONArray
import org.json.JSONObject

/** Tolerant JSON helpers: unknown fields are ignored, absent optional fields are null (01 §2). */
internal fun JSONObject.longOrNull(k: String): Long? = if (has(k) && !isNull(k)) optLong(k) else null
internal fun JSONObject.intOrNull(k: String): Int? = if (has(k) && !isNull(k)) optInt(k) else null
internal fun JSONObject.strOrNull(k: String): String? = if (has(k) && !isNull(k)) optString(k) else null
internal fun JSONObject.boolOr(k: String, d: Boolean): Boolean = if (has(k) && !isNull(k)) optBoolean(k, d) else d
internal fun JSONObject.floatOr(k: String, d: Float): Float = if (has(k) && !isNull(k)) optDouble(k, d.toDouble()).toFloat() else d

internal fun JSONArray?.objects(): List<JSONObject> =
    if (this == null) emptyList() else (0 until length()).mapNotNull { optJSONObject(it) }

internal fun JSONArray?.strings(): List<String> =
    if (this == null) emptyList() else (0 until length()).map { optString(it) }

internal fun JSONArray?.longs(): List<Long> =
    if (this == null) emptyList() else (0 until length()).map { optLong(it) }

fun jsonOf(vararg pairs: Pair<String, Any?>): JSONObject {
    val o = JSONObject()
    for ((k, v) in pairs) if (v != null) o.put(k, v)
    return o
}

fun jsonArrayOf(items: Collection<*>): JSONArray {
    val a = JSONArray()
    items.forEach { a.put(it) }
    return a
}
