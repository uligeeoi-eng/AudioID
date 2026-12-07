package com.audioid.app.ui.i18n

/**
 * Every code of 00 §8.5 plus the local `E_TIMEOUT_UI` (00 §8.6). The user-facing texts are in strings.xml under
 * `err_<code lowercase>` / `warn_<code lowercase>`; `ErrorTexts.kt` maps codes to them.
 */
object ErrorCodes {
    const val TIMEOUT_UI = "E_TIMEOUT_UI"
    const val FALLBACK_KEY = "err_internal"

    val ERRORS: List<String> = listOf(
        "E_BAD_REQUEST", "E_UNKNOWN_CMD", "E_NOT_FOUND", "E_NAME_EXISTS", "E_BUSY", "E_STATE", "E_PERMISSION",
        "E_SOURCE_MISSING", "E_SOURCE_DENIED", "E_IO", "E_IO_TIMEOUT", "E_NOT_MP3", "E_CORRUPT", "E_TOO_SHORT",
        "E_TOO_LONG", "E_NO_FEATURES", "E_STORAGE_FULL", "E_DB", "E_INDEX_CORRUPT", "E_INDEX_EMPTY",
        "E_PACK_INCOMPATIBLE", "E_PACK_CORRUPT", "E_MIC_UNAVAILABLE", "E_NATIVE_PANIC", "E_INTERNAL", TIMEOUT_UI,
    )

    val WARNINGS: List<String> = listOf(
        "W_MIC_SILENCED", "W_MIC_CLIPPING", "W_THERMAL", "W_STORAGE_LOW", "W_NOTIF_DENIED", "W_INDEX_STALE", "W_BATTERY_OPT",
    )

    val STATE_REASONS: List<String> = listOf("not_charging", "not_visible", "fgs_not_allowed", "collection_limit", "slot_limit")

    /**
     * Resource key for a code (01 §8.2). `E_BAD_REQUEST`, `E_UNKNOWN_CMD`, `E_NATIVE_PANIC`, `E_INTERNAL` and unknown codes share
     * "Внутрішня помилка…"; `E_STATE` has a text per `details.reason`.
     */
    fun key(code: String, reason: String? = null): String = when {
        code == "E_STATE" -> if (reason in STATE_REASONS) "err_state_$reason" else "err_state"
        code == "E_BAD_REQUEST" || code == "E_UNKNOWN_CMD" || code == "E_NATIVE_PANIC" || code == "E_INTERNAL" -> FALLBACK_KEY
        code in ERRORS -> "err_" + code.removePrefix("E_").lowercase()
        code in WARNINGS -> "warn_" + code.removePrefix("W_").lowercase()
        else -> FALLBACK_KEY
    }
}
