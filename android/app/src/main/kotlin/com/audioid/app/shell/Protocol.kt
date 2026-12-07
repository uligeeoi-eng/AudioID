package com.audioid.app.shell

import com.audioid.app.api.CoreResult
import org.json.JSONException
import org.json.JSONObject

/** Constants and (de)serialisation of the Kotlin↔Rust envelope (00 §8.1, §8.3, §8.3a, §8.5). */
object Protocol {
    const val VERSION = 1
    const val FAST_TIMEOUT_MS = 15_000L

    // error codes (00 §8.5) used by the shell
    const val E_BAD_REQUEST = "E_BAD_REQUEST"
    const val E_UNKNOWN_CMD = "E_UNKNOWN_CMD"
    const val E_BUSY = "E_BUSY"
    const val E_STATE = "E_STATE"
    const val E_PERMISSION = "E_PERMISSION"
    const val E_SOURCE_DENIED = "E_SOURCE_DENIED"
    const val E_NOT_MP3 = "E_NOT_MP3"
    const val E_STORAGE_FULL = "E_STORAGE_FULL"
    const val E_INDEX_EMPTY = "E_INDEX_EMPTY"
    const val E_MIC_UNAVAILABLE = "E_MIC_UNAVAILABLE"
    const val E_INTERNAL = "E_INTERNAL"

    /** Local, UI-layer-only code (not part of §8.5): the core may still be executing the command. */
    const val E_TIMEOUT_UI = "E_TIMEOUT_UI"

    /** Screens accepted by `app.navigate` (00 §8.4). */
    val SCREENS = listOf("home", "library", "compile", "listen", "history", "settings")

    // warning codes
    const val W_MIC_SILENCED = "W_MIC_SILENCED"
    const val W_THERMAL = "W_THERMAL"
    const val W_STORAGE_LOW = "W_STORAGE_LOW"
    const val W_NOTIF_DENIED = "W_NOTIF_DENIED"
    const val W_BATTERY_OPT = "W_BATTERY_OPT"

    // ── command tables (00 §8.3) ────────────────────────────────────────────────────────────
    /** K-only commands. */
    val LOCAL = setOf("app.hello", "app.open_system_settings", "perm.request")

    /** Forwarded to Rust unchanged. `queue.pause`/`queue.cancel` additionally update shell flags after success. */
    val PASSTHROUGH = setOf(
        "settings.get", "settings.set",
        "library.list", "library.get", "library.stats", "library.scan_duplicates",
        "collection.list", "collection.create", "collection.rename", "collection.add_tracks", "collection.remove_tracks",
        "queue.add", "queue.pause", "queue.cancel", "queue.remove", "queue.retry_failed", "queue.state",
        "listen.state", "index.rebuild",
        "history.list", "history.delete", "history.clear",
    )

    /** K+R: Rust answers, Kotlin adds fields. */
    val AUGMENTED = setOf("app.snapshot", "diag.info")

    /** K→R / R→K: Kotlin does an Android-side step (service start, SAF, fd, grants). */
    val ANDROID_STEP = setOf(
        "queue.start", "queue.resume", "listen.start", "listen.stop",
        "library.pick", "library.remove", "library.scan_sources", "collection.delete",
        "backup.export", "backup.import", "pack.export", "pack.import", "diag.export_logs",
    )

    /** Everything the UI may call (00 §8.3). */
    val UI_COMMANDS: Set<String> = LOCAL + PASSTHROUGH + AUGMENTED + ANDROID_STEP

    /** Shell → Rust only (00 §8.3a). The UI is refused with E_UNKNOWN_CMD. */
    val INTERNAL = setOf(
        "library.import", "library.list_sources", "library.apply_source_scan",
        "backup.export_to_fd", "backup.import_from_fd", "pack.export_to_fd", "pack.import_from_fd",
        "logs.export_to_fd", "listen.host_warning",
    )

    /** `native-long` dispatcher (03 §4). */
    private val LONG = setOf(
        "listen.start", "library.pick", "library.scan_sources", "library.scan_duplicates", "library.remove",
        "collection.delete", "index.rebuild", "backup.export", "backup.import", "pack.export", "pack.import",
        "diag.export_logs",
        // internal, potentially slow
        "library.import", "backup.export_to_fd", "backup.import_from_fd", "pack.export_to_fd", "pack.import_from_fd",
        "logs.export_to_fd",
    )

    /** UI-side timeout is NOT applied (00 §8.6). `perm.request` waits for the user, so it is added here. */
    private val NO_TIMEOUT = LONG + "perm.request"

    /** While the core failed to start, only these work (00 §8.6). */
    val ALLOWED_WHEN_FAILED = setOf("app.hello", "app.open_system_settings", "perm.request", "diag.export_logs")

    fun isUiCommand(cmd: String) = cmd in UI_COMMANDS
    fun isInternal(cmd: String) = cmd in INTERNAL
    fun isLong(cmd: String) = cmd in LONG
    fun hasNoTimeout(cmd: String) = cmd in NO_TIMEOUT

    // ── envelope ────────────────────────────────────────────────────────────────────────────
    fun buildRequest(id: Long, cmd: String, args: JSONObject): String =
        JSONObject().put("v", VERSION).put("id", id).put("cmd", cmd).put("args", args).toString()

    /** Invalid or mismatching responses become E_INTERNAL (03 §14). */
    fun parseResponse(raw: String, expectedId: Long): CoreResult {
        val o = try {
            JSONObject(raw)
        } catch (_: JSONException) {
            return internalError("core returned invalid JSON")
        }
        if (o.has("id") && o.optLong("id", -1L) != expectedId) return internalError("response id mismatch")
        if (o.optBoolean("ok", false)) return CoreResult.Ok(o.optJSONObject("data") ?: JSONObject())
        val e = o.optJSONObject("error") ?: return internalError("response has neither ok nor error")
        val code = e.optString("code", "")
        if (code.isEmpty()) return internalError("error without code")
        return CoreResult.Err(code, e.optBoolean("retryable", false), e.optJSONObject("details") ?: JSONObject(), e.optString("message", ""))
    }

    fun internalError(message: String): CoreResult.Err = CoreResult.Err(E_INTERNAL, true, JSONObject(), message)
}
