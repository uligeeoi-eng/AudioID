package com.audioid.app.api

import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import org.json.JSONObject

/**
 * UI ↔ shell contract (00 §8.6). Single point of contact between the Compose UI (file 01)
 * and the Android shell (file 03). Owned by 00 — do not change without a CHANGELOG_CONTRACTS entry.
 * No Android dependencies except `org.json`.
 */
interface CoreApi {
    /** Command from 00 §8.3 (not §8.3a). Never throws (except CancellationException): failures are [CoreResult.Err]. */
    suspend fun call(cmd: String, args: JSONObject = JSONObject()): CoreResult

    /** Reliable events (seq>0) and Kotlin-generated events (perm.changed, app.navigate, shell system.warning): ordered, never merged. */
    val events: SharedFlow<CoreEvent>

    /** Latest-wins events: queue.state, queue.progress, listen.state, listen.level, index.progress, import.progress, pack.progress. */
    fun latest(event: String): StateFlow<CoreEvent?>

    /** Core start-up state: Starting | Ready | Failed(code, message). */
    val startup: StateFlow<CoreStartup>
}

sealed interface CoreResult {
    data class Ok(val data: JSONObject) : CoreResult
    data class Err(
        val code: String,
        val retryable: Boolean,
        val details: JSONObject,
        val message: String,
    ) : CoreResult
}

data class CoreEvent(val name: String, val seq: Long, val tsMs: Long, val data: JSONObject)

sealed interface CoreStartup {
    data object Starting : CoreStartup
    data object Ready : CoreStartup
    data class Failed(val code: String, val message: String) : CoreStartup
}
