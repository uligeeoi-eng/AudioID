package com.audioid.app.fake

import org.json.JSONObject

/** Parameters of `FakeCoreApi` (01 §11). Loaded from `assets/scenarios/<name>.json` or built in tests. */
data class Scenario(
    val name: String = "default",
    val seed: Long = 1,
    val tracks: Int = 1000,
    val failedPct: Int = 3,
    /** granted | denied | blocked  (denied/blocked: RECORD_AUDIO is off and `perm.request` refuses; blocked = permanently). */
    val perm: String = "granted",
    val latencyMs: Long = 0,
    val latencyJitterMs: Long = 0,
    val queueItemMs: Long = 1000,
    val prepareMs: Long = 1500,
    val matchAfterMs: Long = 8000,
    val cooldownMs: Long = 5000,
    val levelEveryMs: Long = 200,
    val androidApi: Int = 33,
    val interruptedQueue: Boolean = false,
    val interruptedListen: Boolean = false,
    val outdated: Int = 0,
    val queued: Int = 0,
    val warnings: List<String> = emptyList(),
    val startupFailed: Boolean = false,
    val eventGap: Boolean = false,
    val allErrors: Boolean = false,
    /** "" | incompatible | corrupt  — outcome of `pack.import`. */
    val packError: String = "",
    val libraries: Int = 2,
) {
    companion object {
        fun fromJson(text: String): Scenario {
            val o = JSONObject(text)
            val d = Scenario()
            val w = o.optJSONArray("warnings")
            return Scenario(
                name = o.optString("name", d.name), seed = o.optLong("seed", d.seed), tracks = o.optInt("tracks", d.tracks),
                failedPct = o.optInt("failed_pct", d.failedPct), perm = o.optString("perm", d.perm),
                latencyMs = o.optLong("latency_ms", d.latencyMs), latencyJitterMs = o.optLong("latency_jitter_ms", d.latencyJitterMs),
                queueItemMs = o.optLong("queue_item_ms", d.queueItemMs), prepareMs = o.optLong("prepare_ms", d.prepareMs),
                matchAfterMs = o.optLong("match_after_ms", d.matchAfterMs), cooldownMs = o.optLong("cooldown_ms", d.cooldownMs),
                levelEveryMs = o.optLong("level_every_ms", d.levelEveryMs), androidApi = o.optInt("android_api", d.androidApi),
                interruptedQueue = o.optBoolean("interrupted_queue", false), interruptedListen = o.optBoolean("interrupted_listen", false),
                outdated = o.optInt("outdated", 0), queued = o.optInt("queued", 0),
                warnings = if (w == null) emptyList() else (0 until w.length()).map { w.optString(it) },
                startupFailed = o.optBoolean("startup_failed", false), eventGap = o.optBoolean("event_gap", false),
                allErrors = o.optBoolean("all_errors", false), packError = o.optString("pack_error", ""),
                libraries = o.optInt("libraries", d.libraries),
            )
        }
    }
}
