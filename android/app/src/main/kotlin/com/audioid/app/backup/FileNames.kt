package com.audioid.app.backup

import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/** Pure file-name helpers for SAF `CREATE_DOCUMENT` (03 §6.5). */
object FileNames {
    private const val FORBIDDEN = "/\\:*?\"<>|"
    const val MAX_LEN = 60
    const val DEFAULT_PACK_NAME = "audioid-library"

    /** Removes `/ \ : * ? " < > |` and control characters, trims, caps at [MAX_LEN]; empty → `audioid-library`. */
    fun sanitize(name: String?): String {
        val cleaned = buildString {
            for (ch in name.orEmpty()) {
                if (FORBIDDEN.indexOf(ch) >= 0 || ch.isISOControl()) continue
                append(ch)
            }
        }.trim()
        var end = minOf(cleaned.length, MAX_LEN)
        if (end < cleaned.length && end > 0 && Character.isHighSurrogate(cleaned[end - 1])) end--   // never split a surrogate pair
        val capped = cleaned.substring(0, end).trim()
        return capped.ifEmpty { DEFAULT_PACK_NAME }
    }

    fun dated(base: String, extension: String, nowMs: Long): String =
        "$base-${SimpleDateFormat("yyyyMMdd", Locale.US).format(Date(nowMs))}.$extension"

    fun backupName(nowMs: Long): String = dated("audioid", "aidb", nowMs)
    fun packName(suggested: String?, nowMs: Long): String = dated(sanitize(suggested), "aipack", nowMs)
    fun logsName(nowMs: Long): String = dated("audioid-logs", "zip", nowMs)

    /** `OpenableColumns.DISPLAY_NAME` without its last extension (fallback library name for `pack.import`). */
    fun stripExtension(displayName: String?): String? {
        if (displayName.isNullOrBlank()) return null
        val dot = displayName.lastIndexOf('.')
        return (if (dot > 0) displayName.substring(0, dot) else displayName).trim().ifEmpty { null }
    }
}
