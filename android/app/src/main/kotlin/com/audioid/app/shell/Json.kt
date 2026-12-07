package com.audioid.app.shell

import com.audioid.app.api.CoreResult
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

fun jsonOf(vararg pairs: Pair<String, Any?>): JSONObject {
    val o = JSONObject()
    for ((k, v) in pairs) o.put(k, v ?: JSONObject.NULL)
    return o
}

fun JSONArray?.toStringList(): List<String> {
    if (this == null) return emptyList()
    val out = ArrayList<String>(length())
    for (i in 0 until length()) {
        val s = optString(i, "")
        if (s.isNotEmpty()) out += s
    }
    return out
}

/** Counts a field that Rust may report either as a number or as an array of ids/items. */
fun countOf(v: Any?): Int = when (v) {
    is Number -> v.toInt()
    is JSONArray -> v.length()
    else -> 0
}

/** Thrown by argument validation inside the shell; mapped to E_BAD_REQUEST by the router. */
class BadArgsException(message: String) : Exception(message)

/** Optional integer id argument; absent/null → null; present but not a number → [BadArgsException]. */
fun JSONObject.optIdOrNull(key: String): Long? {
    if (!has(key) || isNull(key)) return null
    return try {
        getLong(key)
    } catch (_: JSONException) {
        throw BadArgsException("'$key' must be an integer")
    }
}

fun err(
    code: String,
    retryable: Boolean = false,
    details: JSONObject = JSONObject(),
    message: String = code,
): CoreResult.Err = CoreResult.Err(code, retryable, details, message)

/** E_STATE with `details.reason` (e.g. `not_visible`, `not_charging`, `fgs_not_allowed`, `cancelled`). */
fun errState(reason: String): CoreResult.Err =
    err(Protocol.E_STATE, false, jsonOf("reason" to reason), "state: $reason")

fun ok(data: JSONObject = JSONObject()): CoreResult.Ok = CoreResult.Ok(data)
