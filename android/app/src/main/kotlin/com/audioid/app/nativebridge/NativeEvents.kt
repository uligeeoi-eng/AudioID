package com.audioid.app.nativebridge

import com.audioid.app.api.CoreEvent
import org.json.JSONException
import org.json.JSONObject

/** Parses the event envelope `{"v":1,"event":…,"seq":…,"ts":…,"data":{…}}` (00 §8.1). */
object NativeEvents {
    fun parse(json: String): CoreEvent? = try {
        val o = JSONObject(json)
        val name = o.optString("event", "")
        if (name.isEmpty()) {
            null
        } else {
            CoreEvent(name, o.optLong("seq", 0L), o.optLong("ts", 0L), o.optJSONObject("data") ?: JSONObject())
        }
    } catch (_: JSONException) {
        null
    }
}
