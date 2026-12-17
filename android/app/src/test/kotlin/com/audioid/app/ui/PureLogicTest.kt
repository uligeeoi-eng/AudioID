package com.audioid.app.ui

import com.audioid.app.ui.format.Formatters
import com.audioid.app.ui.i18n.ErrorCodes
import com.audioid.app.ui.i18n.Form
import com.audioid.app.ui.i18n.plural
import com.audioid.app.ui.i18n.pluralForm
import com.audioid.app.ui.model.ListenRun
import com.audioid.app.ui.model.ListenState
import com.audioid.app.ui.model.QueueRun
import com.audioid.app.ui.model.QueueState
import com.audioid.app.ui.model.Selection
import com.audioid.app.ui.model.SelectionState
import com.audioid.app.ui.model.SettingsState
import com.audioid.app.ui.model.TrackRow
import com.audioid.app.ui.model.TrackStatus
import com.audioid.app.ui.nav.NavState
import com.audioid.app.ui.nav.Route
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.ZoneId

class PureLogicTest {
    private val utc = ZoneId.of("UTC")

    // ---- listen.robust (00 §7.4) ----
    @Test fun robustRaisesTheShownWindowTo20Seconds() {
        fun s(window: Int, robust: Boolean) = SettingsState(values = mapOf("listen.window_s" to window, "listen.robust" to robust))
        assertEquals(10, s(10, false).windowS()); assertEquals(8, s(10, false).windowMinS())
        assertEquals(20, s(10, true).windowS()); assertEquals(20, s(10, true).windowMinS())
        assertEquals(35, s(35, true).windowS())
    }

    @Test fun robustSliderFloorKeepsTheShorterNormalWindow() {
        fun s(robust: Boolean) = SettingsState(values = mapOf("listen.window_s" to 30, "listen.robust" to robust))
        assertEquals(10, s(true).windowToStore(picked = 20, original = 10))   // back to the floor: the stored 10 stays
        assertEquals(10, s(true).windowToStore(picked = 8, original = 10))
        assertEquals(25, s(true).windowToStore(picked = 25, original = 10))   // above the floor the pick is stored
        assertEquals(20, s(true).windowToStore(picked = 20, original = 30))   // the stored window was already 20 or more
        assertEquals(8, s(false).windowToStore(picked = 8, original = 30))    // normal listening stores what is picked
    }

    // ---- plural (01 §8) ----
    @Test fun pluralRules() {
        val f = { n: Int -> plural(n, "one", "few", "many") }
        assertEquals("one", f(1)); assertEquals("one", f(21)); assertEquals("one", f(101))
        assertEquals("few", f(2)); assertEquals("few", f(4)); assertEquals("few", f(22))
        assertEquals("many", f(0)); assertEquals("many", f(5)); assertEquals("many", f(11)); assertEquals("many", f(12))
        assertEquals("many", f(14)); assertEquals("many", f(111)); assertEquals("many", f(25))
        assertEquals(Form.FEW, pluralForm(3))
    }

    // ---- formatters (01 §9) ----
    @Test fun durationSizeEta() {
        assertEquals("0:05", Formatters.duration(5_000))
        assertEquals("3:07", Formatters.duration(187_400))
        assertEquals("1:02:03", Formatters.duration(3_723_000))
        assertEquals("~3:07", Formatters.duration(187_400, exact = false))
        assertEquals("—", Formatters.duration(null))
        assertEquals("512 Б", Formatters.size(512))
        assertEquals("4,8 МБ", Formatters.size(4_800_000))
        assertEquals("1,2 ГБ", Formatters.size(1_200_000_000))
        assertEquals("—", Formatters.eta(null))
        assertEquals("< 1 хв", Formatters.eta(30_000))
        assertEquals("≈ 3 хв", Formatters.eta(150_000))
        assertEquals("≈ 1 год 5 хв", Formatters.eta(3_900_000))
        assertEquals("01:05", Formatters.position(65_000))
    }

    @Test fun dayGroups() {
        val now = 1_764_582_000_000L   // fixed instant
        val day = 86_400_000L
        assertEquals(Formatters.DayKind.TODAY, Formatters.dayGroup(now - 1000, now, utc).kind)
        assertEquals(Formatters.DayKind.YESTERDAY, Formatters.dayGroup(now - day, now, utc).kind)
        val older = Formatters.dayGroup(now - 5 * day, now, utc)
        assertEquals(Formatters.DayKind.DATE, older.kind)
        assertTrue(older.label.matches(Regex("\\d{2}\\.\\d{2}\\.\\d{4}")))
        // device locale must not change output
        val old = java.util.Locale.getDefault()
        try { java.util.Locale.setDefault(java.util.Locale.US); assertEquals("4,8 МБ", Formatters.size(4_800_000)) } finally { java.util.Locale.setDefault(old) }
    }

    // ---- error dictionary keys (00 §8.5) ----
    @Test fun everyCodeHasAKey() {
        (ErrorCodes.ERRORS + ErrorCodes.WARNINGS).forEach { assertTrue(it, ErrorCodes.key(it).isNotEmpty()) }
        assertEquals("err_not_found", ErrorCodes.key("E_NOT_FOUND"))
        assertEquals("warn_mic_silenced", ErrorCodes.key("W_MIC_SILENCED"))
        assertEquals("err_internal", ErrorCodes.key("E_SOMETHING_NEW"))
        // 01 §8.2: these four share one text; E_STATE depends on details.reason; E_TIMEOUT_UI is local
        listOf("E_BAD_REQUEST", "E_UNKNOWN_CMD", "E_NATIVE_PANIC", "E_INTERNAL").forEach { assertEquals("err_internal", ErrorCodes.key(it)) }
        assertEquals("err_state", ErrorCodes.key("E_STATE")); assertEquals("err_state", ErrorCodes.key("E_STATE", "something-new"))
        ErrorCodes.STATE_REASONS.forEach { assertEquals("err_state_$it", ErrorCodes.key("E_STATE", it)) }
        assertEquals("err_timeout_ui", ErrorCodes.key("E_TIMEOUT_UI"))
    }

    // ---- models ----
    @Test fun trackRowParsesNullsAndUnknownFields() {
        val o = JSONObject("""{"id":7,"name":"a.mp3","size":10,"duration_ms":null,"duration_exact":false,"status":"outdated",
            "outdated_reason":"file_changed","error_code":null,"compiled_at_ms":5,"added_at_ms":1,"source_ok":false,
            "dup":{"kind":"exact","of_id":3},"warn_flags":2,"future_field":123}""")
        val r = TrackRow.fromJson(o)
        assertNull(r.durationMs); assertFalse(r.durationExact); assertEquals(TrackStatus.Outdated, r.status)
        assertEquals("file_changed", r.outdatedReason); assertNull(r.errorCode); assertFalse(r.sourceOk)
        assertEquals("exact", r.dup.kind); assertEquals(3L, r.dup.ofId)
        assertEquals(TrackStatus.New, TrackStatus.from("something-new"))
    }

    @Test fun queueAndListenStateParse() {
        val q = QueueState.fromJson(JSONObject("""{"state":"paused","total":10,"done":3,"failed":1,"skipped":0,"remaining":6,
            "current":{"id":4,"name":"x","pct":0.5},"started_at_ms":1,"eta_ms":null}"""))
        assertEquals(QueueRun.Paused, q.state); assertEquals(4, q.processed); assertEquals(0.4f, q.progress, 0.001f)
        assertEquals(4L, q.current?.id); assertNull(q.etaMs)
        val l = ListenState.fromJson(JSONObject("""{"state":"cooldown","window_ms":10000,"listened_ms":2500,"pause_left_ms":3000,
            "confidence":0.7,"now_playing":{"track_id":1,"name":"n","position_ms":9},"degraded":["W_THERMAL"],"index":{"tracks":5,"entries":9}}"""))
        assertEquals(ListenRun.Cooldown, l.state); assertEquals(0.25f, l.windowFraction, 0.001f)
        assertEquals(listOf("W_THERMAL"), l.degraded); assertEquals(5, l.indexTracks)
        assertEquals(ListenRun.Idle, ListenState.fromJson(JSONObject("{}")).state)
    }

    // ---- selection (00 §8.2) ----
    @Test fun wireSelectionJson() {
        assertEquals("""{"ids":[1,2]}""", Selection.Ids(listOf(1L, 2L)).toJson().toString())
        val j = Selection.AllMatching("ab", listOf("failed"), true, 5L, setOf(9L)).toJson()
        val m = j.getJSONObject("all_matching")
        assertEquals("ab", m.getString("q")); assertEquals("failed", m.getJSONArray("statuses").getString(0))
        assertTrue(m.getBoolean("dup_only")); assertEquals(5L, m.getLong("collection_id"))
        assertEquals(9L, j.getJSONArray("except_ids").getLong(0))
        assertFalse(Selection.AllMatching().toJson().getJSONObject("all_matching").has("q"))
    }

    @Test fun selectionStateSemantics() {
        var s: SelectionState? = SelectionState.Ids(setOf(1L))
        s = s!!.toggle(2L); assertEquals(2, s!!.count(100))
        s = s.toggle(1L)!!.toggle(2L); assertNull(s)
        val all = SelectionState.AllMatching(emptySet())
        assertEquals(100, all.count(100)); assertTrue(all.contains(5L))
        val ex = all.toggle(5L)!!; assertFalse(ex.contains(5L)); assertEquals(99, ex.count(100))
        assertNull(all.toggleAll(100))                       // all selected -> clear
        assertTrue(ex.toggleAll(100) is SelectionState.AllMatching)   // partially -> select all
        val w = ex.toWire("q", null, false, 3L) as Selection.AllMatching
        assertEquals(setOf(5L), w.exceptIds.toSet()); assertEquals(3L, w.collectionId)
    }

    // ---- navigation ----
    @Test fun navigation() {
        var n = NavState()
        n = n.go(Route.Library); n = n.go(Route.Compile)
        assertEquals(Route.Library, n.back()!!.route)
        n = NavState().go(Route.Library).go(Route.Settings)
        assertEquals(Route.Library, n.back()!!.route)
        assertEquals(Route.Listen, NavState().go(Route.History).back()!!.route)
        assertNull(NavState().back()); assertNull(NavState().go(Route.Library).back())
        assertEquals(n, NavState.decode(n.encode()))
        assertEquals(Route.Listen, Route.fromWire("home"))
    }
}
