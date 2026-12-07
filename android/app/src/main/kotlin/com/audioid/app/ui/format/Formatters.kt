package com.audioid.app.ui.format

import java.text.NumberFormat
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/** 01 §9: pure formatters, always `Locale("uk","UA")`, never the device locale. */
object Formatters {
    val UK: Locale = Locale("uk", "UA")

    /** `m:ss` (< 1 h) or `h:mm:ss`; estimate gets a "~" prefix; null -> "—". */
    fun duration(ms: Long?, exact: Boolean = true): String {
        if (ms == null || ms < 0) return "—"
        val s = ms / 1000
        val h = s / 3600
        val m = (s % 3600) / 60
        val sec = s % 60
        val body = if (h > 0) String.format(Locale.US, "%d:%02d:%02d", h, m, sec) else String.format(Locale.US, "%d:%02d", m, sec)
        return if (exact) body else "~$body"
    }

    /** Playback position "mm:ss". */
    fun position(ms: Long): String {
        val s = (ms / 1000).coerceAtLeast(0)
        return String.format(Locale.US, "%02d:%02d", s / 60, s % 60)
    }

    /** Decimal size: "512 Б", "4,8 кБ", "4,8 МБ", "1,2 ГБ". */
    fun size(bytes: Long): String {
        val b = bytes.coerceAtLeast(0).toDouble()
        return when {
            b < 1_000 -> "${bytes.coerceAtLeast(0)} Б"
            b < 1_000_000 -> String.format(UK, "%.1f кБ", b / 1_000)
            b < 1_000_000_000 -> String.format(UK, "%.1f МБ", b / 1_000_000)
            else -> String.format(UK, "%.1f ГБ", b / 1_000_000_000)
        }
    }

    private val DATE_TIME = DateTimeFormatter.ofPattern("dd.MM.yyyy HH:mm", UK)
    private val DATE = DateTimeFormatter.ofPattern("dd.MM.yyyy", UK)
    private val TIME = DateTimeFormatter.ofPattern("HH:mm:ss", UK)

    fun dateTime(ms: Long, zone: ZoneId = ZoneId.systemDefault()): String = DATE_TIME.format(Instant.ofEpochMilli(ms).atZone(zone))
    fun date(ms: Long, zone: ZoneId = ZoneId.systemDefault()): String = DATE.format(Instant.ofEpochMilli(ms).atZone(zone))
    fun time(ms: Long, zone: ZoneId = ZoneId.systemDefault()): String = TIME.format(Instant.ofEpochMilli(ms).atZone(zone))

    enum class DayKind { TODAY, YESTERDAY, DATE }
    data class DayGroup(val kind: DayKind, val label: String)

    /** History groups: "Сьогодні"/"Вчора" by the device's local date, otherwise "дд.ММ.рррр". */
    fun dayGroup(ms: Long, nowMs: Long = System.currentTimeMillis(), zone: ZoneId = ZoneId.systemDefault()): DayGroup {
        val d: LocalDate = Instant.ofEpochMilli(ms).atZone(zone).toLocalDate()
        val today: LocalDate = Instant.ofEpochMilli(nowMs).atZone(zone).toLocalDate()
        return when (d) {
            today -> DayGroup(DayKind.TODAY, "")
            today.minusDays(1) -> DayGroup(DayKind.YESTERDAY, "")
            else -> DayGroup(DayKind.DATE, DATE.format(d))
        }
    }

    /** "—", "< 1 хв", "≈ N хв", "≈ Г год Н хв". */
    fun eta(ms: Long?): String {
        if (ms == null || ms < 0) return "—"
        if (ms < 60_000) return "< 1 хв"
        val minutes = (ms + 59_999) / 60_000
        if (minutes < 60) return "≈ $minutes хв"
        return "≈ ${minutes / 60} год ${minutes % 60} хв"
    }

    /** Numbers with the uk grouping (non-breaking space). */
    fun number(n: Long): String = NumberFormat.getInstance(UK).format(n)
    fun number(n: Int): String = number(n.toLong())

    /** Unit label of a percentage "96%". */
    fun percent(p: Int): String = "$p%"
}
