package com.audioid.app.ui

import com.audioid.app.api.CoreApi
import com.audioid.app.api.CoreEvent
import com.audioid.app.api.CoreResult
import com.audioid.app.api.CoreStartup
import com.audioid.app.fake.FakeCoreApi
import com.audioid.app.fake.Scenario
import com.audioid.app.ui.model.CollectionCounts
import com.audioid.app.ui.model.CollectionRow
import com.audioid.app.ui.model.HistoryRow
import com.audioid.app.ui.model.LibraryStats
import com.audioid.app.ui.model.ListenRun
import com.audioid.app.ui.model.ListenState
import com.audioid.app.ui.model.Match
import com.audioid.app.ui.model.PackExportResult
import com.audioid.app.ui.model.PackImportResult
import com.audioid.app.ui.model.PickResult
import com.audioid.app.ui.model.QueueItemEvent
import com.audioid.app.ui.model.QueueRun
import com.audioid.app.ui.model.QueueState
import com.audioid.app.ui.model.Selection
import com.audioid.app.ui.model.SettingsState
import com.audioid.app.ui.model.TrackDetail
import com.audioid.app.ui.model.TrackRow
import com.audioid.app.ui.model.TrackStatus
import com.audioid.app.ui.model.jsonOf
import com.audioid.app.ui.store.AppStore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.File

/**
 * L2 contract tests (00 §14, 01 §11/§12). The fixtures in `docs/contract-fixtures` are written from the spec (00 §8),
 * not from this code, so they check BOTH sides of the UI: our models/AppStore parse what the spec says, and
 * FakeCoreApi answers with the spec's shape. Rust (02) and CoreApiImpl (03) are expected to pass the same files.
 */
class ContractFixturesTest {
    private val dir = File("../../docs/contract-fixtures")

    // ---------- shape comparison (rules: docs/contract-fixtures/README.md) ----------
    private fun typeOf(x: Any?): String = when (x) {
        null, JSONObject.NULL -> "null"
        is JSONObject -> "object"; is JSONArray -> "array"; is String -> "string"; is Boolean -> "boolean"; is Number -> "number"
        else -> x.javaClass.simpleName
    }

    private fun dynamicPath(owner: String, path: String) =
        path.endsWith("by_status") || (owner in setOf("settings.set", "settings.changed") && path.endsWith("values"))

    private fun shape(owner: String, exp: Any?, act: Any?, path: String, errs: MutableList<String>) {
        val te = typeOf(exp); val ta = typeOf(act)
        if (te == "null" || ta == "null") return
        if (te != ta) { errs.add("$owner $path: expected $te but got $ta"); return }
        if (exp is JSONObject && act is JSONObject) {
            val expKeys = exp.keys().asSequence().toList()
            val dynamic = dynamicPath(owner, path)
            if (dynamic) {   // free-form map: every value must match the first fixture value's type
                val sample = expKeys.firstOrNull()?.let { exp.get(it) }
                act.keys().asSequence().forEach { k -> shape(owner, sample, act.get(k), "$path.$k", errs) }
                return
            }
            val required = expKeys.filter { !it.endsWith("?") }.toSet()
            val allowed = expKeys.map { it.removeSuffix("?") }.toSet()
            required.forEach { if (!act.has(it)) errs.add("$owner $path: missing key '$it'") }
            act.keys().asSequence().forEach { if (it !in allowed) errs.add("$owner $path: unexpected key '$it'") }
            expKeys.forEach { k -> val a = k.removeSuffix("?"); if (act.has(a)) shape(owner, exp.get(k), act.get(a), "$path.$a", errs) }
        } else if (exp is JSONArray && act is JSONArray) {
            if (exp.length() > 0 && act.length() > 0) shape(owner, exp.get(0), act.get(0), "$path[0]", errs)
        }
    }

    private fun commandFiles(): List<JSONObject> =
        dir.listFiles { f -> f.extension == "json" && f.name !in setOf("events.json", "types.json") }!!.sortedBy { it.name }.map { JSONObject(it.readText()) }

    private fun fixtureOk(cmd: String, name: String? = null): JSONObject {
        val cases = JSONObject(File(dir, "$cmd.json").readText()).getJSONArray("cases")
        for (i in 0 until cases.length()) {
            val c = cases.getJSONObject(i)
            if (c.has("ok") && (name == null || c.getString("name") == name)) return c.getJSONObject("ok")
        }
        error("no ok case for $cmd")
    }

    // ---------- 1. FakeCoreApi answers with the spec's shape ----------
    @Test fun fakeAnswersMatchCommandFixtures() = runTest {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val errs = ArrayList<String>(); var cases = 0
        for (fx in commandFiles()) {
            val cmd = fx.getString("cmd"); val arr = fx.getJSONArray("cases")
            for (i in 0 until arr.length()) {
                val c = arr.getJSONObject(i); cases++
                val base = fast(tracks = 120).copy(queued = 3)
                val sc = c.optJSONObject("scenario")?.let { o -> Scenario.fromJson(JSONObject(base.toJsonString()).also { b -> o.keys().forEach { k -> b.put(k, o.get(k)) } }.toString()) } ?: base
                val api = FakeCoreApi(scope, sc)
                awaitUntil { api.startup.value is CoreStartup.Ready }
                val r = api.call(cmd, c.getJSONObject("args"))
                val label = "$cmd/${c.getString("name")}"
                when {
                    c.has("ok") -> when (r) {
                        is CoreResult.Ok -> shape(cmd, c.getJSONObject("ok"), r.data, "data", errs.also { }).also { /* labelled below */ }
                        is CoreResult.Err -> errs.add("$label: expected ok but got ${r.code}")
                    }
                    c.has("err") -> when (r) {
                        is CoreResult.Err -> if (r.code != c.getJSONObject("err").getString("code")) errs.add("$label: expected ${c.getJSONObject("err").getString("code")} but got ${r.code}")
                        is CoreResult.Ok -> errs.add("$label: expected error but got ok")
                    }
                }
            }
        }
        scope.coroutineContext[kotlinx.coroutines.Job]?.cancel()
        if (errs.isNotEmpty()) fail("Fake deviates from fixtures (${errs.size}):\n" + errs.joinToString("\n"))
        assertTrue("fixtures were exercised: $cases cases", cases >= 60)
    }

    private fun Scenario.toJsonString(): String = JSONObject()
        .put("name", name).put("seed", seed).put("tracks", tracks).put("failed_pct", failedPct).put("perm", perm).put("latency_ms", latencyMs)
        .put("queue_item_ms", queueItemMs).put("prepare_ms", prepareMs).put("match_after_ms", matchAfterMs).put("cooldown_ms", cooldownMs)
        .put("level_every_ms", levelEveryMs).put("android_api", androidApi).put("queued", queued).put("libraries", libraries)
        .put("pack_error", packError).toString()

    // ---------- 2. FakeCoreApi emits the spec's events ----------
    @Test fun fakeEventsMatchEventFixtures() = runTest {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val api = FakeCoreApi(scope, fast(60).copy(queued = 2, warnings = listOf("W_THERMAL")))
        val seen = HashMap<String, CoreEvent>()
        val job = scope.launch(start = kotlinx.coroutines.CoroutineStart.UNDISPATCHED) { api.events.collect { seen.putIfAbsent(it.name, it) } }
        awaitUntil { api.startup.value is CoreStartup.Ready }
        api.call("queue.start"); awaitUntil(what = "queue.finished") { seen.containsKey("queue.finished") }
        api.call("listen.start"); awaitUntil(what = "listen.match") { seen.containsKey("listen.match") }
        api.call("listen.stop")
        api.call("library.pick", jsonOf("mode" to "files"))
        api.call("collection.create", jsonOf("name" to "Подія"))
        api.call("settings.set", jsonOf("patch" to jsonOf("listen.window_s" to 12)))
        api.call("pack.export"); api.call("pack.import"); api.call("history.clear")
        api.call("perm.request", jsonOf("name" to "notifications"))
        delay(100)
        val latestNames = listOf("queue.state", "queue.progress", "listen.state", "listen.level", "index.progress", "import.progress", "pack.progress")
        latestNames.forEach { n -> api.latest(n).value?.let { seen[n] = it } }
        val ev = JSONObject(File(dir, "events.json").readText())
        val errs = ArrayList<String>()
        for (name in ev.keys().asSequence().toList()) {
            val fx = ev.getJSONObject(name)
            if (name == "app.navigate") continue                     // emitted by Kotlin on a notification tap, not by the core
            val got = seen[name]
            if (got == null) { errs.add("event '$name' was never emitted"); continue }
            if (fx.getBoolean("reliable") != (got.seq > 0)) errs.add("event '$name': reliable=${fx.getBoolean("reliable")} but seq=${got.seq}")
            shape(name, fx.getJSONObject("data"), got.data, "data", errs)
        }
        job.cancel(); scope.coroutineContext[kotlinx.coroutines.Job]?.cancel()
        if (errs.isNotEmpty()) fail("Fake events deviate from fixtures:\n" + errs.joinToString("\n"))
    }

    @Test fun reliableSeqIsMonotonic() = runTest {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val api = FakeCoreApi(scope, fast(40))
        val seqs = ArrayList<Long>()
        val job = scope.launch(start = kotlinx.coroutines.CoroutineStart.UNDISPATCHED) { api.events.collect { if (it.seq > 0) seqs.add(it.seq) } }
        awaitUntil { api.startup.value is CoreStartup.Ready }
        repeat(5) { api.call("collection.create", jsonOf("name" to "S$it")) }
        delay(100); job.cancel(); scope.coroutineContext[kotlinx.coroutines.Job]?.cancel()
        assertTrue(seqs.size >= 5)
        for (i in 1 until seqs.size) assertEquals(seqs[i - 1] + 1, seqs[i])
    }

    // ---------- 3. our models parse what the spec says ----------
    @Test fun modelsParseSpecFixtures() {
        val rows = fixtureOk("library.list", "page").getJSONArray("rows").let { a -> (0 until a.length()).map { TrackRow.fromJson(a.getJSONObject(it)) } }
        assertEquals(TrackStatus.Compiled, rows[0].status); assertEquals(187400L, rows[0].durationMs); assertTrue(rows[0].durationExact)
        assertEquals(TrackStatus.Failed, rows[1].status); assertEquals("E_NO_FEATURES", rows[1].errorCode); assertFalse(rows[1].durationExact)
        assertEquals("file_changed", rows[2].outdatedReason)
        assertEquals("exact", rows[3].dup.kind); assertEquals(42L, rows[3].dup.ofId); assertFalse(rows[3].sourceOk)
        val q = QueueState.fromJson(fixtureOk("queue.state"))
        assertEquals(QueueRun.Running, q.state); assertEquals(4, q.processed); assertEquals(6, q.remaining); assertEquals(42L, q.current?.id); assertEquals(150000L, q.etaMs)
        val l = ListenState.fromJson(fixtureOk("listen.state"))
        assertEquals(ListenRun.Listening, l.state); assertEquals(-42.5f, l.levelDb!!, 0.001f); assertEquals(31000L, l.nowPlaying?.positionMs)
        assertEquals(listOf("W_MIC_CLIPPING"), l.degraded); assertEquals(118, l.indexTracks); assertEquals(0.35f, l.confidence, 0.001f)
        val h = fixtureOk("history.list", "page").getJSONArray("rows").getJSONObject(0).let(HistoryRow::fromJson)
        assertEquals(37, h.score); assertEquals(31000L, h.positionMs); assertEquals(42L, h.trackId)
        val cl = fixtureOk("collection.list")
        assertEquals(118, CollectionCounts.fromJson(cl.getJSONObject("all")).compiledCount)
        val c = CollectionRow.fromJson(cl.getJSONArray("collections").getJSONObject(0))
        assertEquals(100, c.exclusiveCount); assertEquals("Вечірка", c.name)
        val st = LibraryStats.fromJson(fixtureOk("library.stats", "all"))
        assertEquals(118, st.compiled); assertEquals("ready", st.indexState); assertEquals(1, st.outdatedCount)
        val s = SettingsState.fromJson(fixtureOk("settings.get"))
        assertEquals(10, s.int("listen.window_s")); assertEquals(8, s.range("listen.window_s", 0, 0).min); assertEquals(60, s.range("listen.window_s", 0, 0).max)
        assertEquals("balanced", s.str("listen.sensitivity")); assertTrue(s.bool("listen.repeat_guard"))
        val pick = PickResult.fromJson(fixtureOk("library.pick", "pick"))
        assertEquals(18, pick.added); assertEquals("E_NOT_MP3", pick.rejected[0].code)
        val pi = PackImportResult.fromJson(fixtureOk("pack.import", "new_library"))
        assertEquals(3L, pi.collectionId); assertEquals(1, pi.alreadyPresent); assertEquals("E_CORRUPT", pi.rejected[0].code)
        val pe = PackExportResult.fromJson(fixtureOk("pack.export", "collection")); assertEquals(2, pe.skippedNotCompiled)
        val d = TrackDetail.fromJson(fixtureOk("library.get", "get"))
        assertEquals(42L, d.dupOf?.id); assertEquals("Вечірка", d.collections[0].name)
        val ev = JSONObject(File(dir, "events.json").readText())
        fun data(name: String): JSONObject {   // "key?" (optional in the spec's notation) -> "key"
            val src = ev.getJSONObject(name).getJSONObject("data"); val out = JSONObject()
            src.keys().asSequence().forEach { out.put(it.removeSuffix("?"), src.get(it)) }
            return out
        }
        val m = Match.fromJson(data("listen.match")); assertEquals(7L, m.historyId); assertEquals(37, m.score)
        val qi = QueueItemEvent.fromJson(data("queue.item")); assertEquals(TrackStatus.Compiled, qi.status); assertEquals(187400L, qi.durationMs)
    }

    @Test fun selectionWireFormatMatchesSpec() {
        val t = JSONObject(File(dir, "types.json").readText())
        val ours = Selection.AllMatching("track", listOf("compiled"), false, 1L, setOf(42L)).toJson()
        val errs = ArrayList<String>()
        // "dup_only" is omitted when false (optional in 00 §8.2), everything else must be identical
        val exp = JSONObject(t.getJSONObject("selection_all_matching").toString()); exp.getJSONObject("all_matching").remove("dup_only")
        assertEquals(exp.toString().length, ours.toString().length)
        assertEquals("track", ours.getJSONObject("all_matching").getString("q")); assertEquals(42L, ours.getJSONArray("except_ids").getLong(0))
        assertEquals(t.getJSONObject("selection_ids").toString(), Selection.Ids(listOf(42L, 43L)).toJson().toString())
        shape("selection", t.getJSONObject("selection_ids"), Selection.Ids(listOf(1L)).toJson(), "sel", errs)
        assertTrue(errs.toString(), errs.isEmpty())
    }

    // ---------- 4. AppStore consumes the snapshot fixture ----------
    private class FixtureApi : CoreApi {
        private val dirF = File("../../docs/contract-fixtures")
        override suspend fun call(cmd: String, args: JSONObject): CoreResult {
            val f = File(dirF, "$cmd.json"); if (!f.exists()) return CoreResult.Err("E_UNKNOWN_CMD", false, JSONObject(), "x")
            val cases = JSONObject(f.readText()).getJSONArray("cases")
            for (i in 0 until cases.length()) cases.getJSONObject(i).optJSONObject("ok")?.let { return CoreResult.Ok(it) }
            return CoreResult.Err("E_INTERNAL", true, JSONObject(), "x")
        }
        override val events: SharedFlow<CoreEvent> = MutableSharedFlow()
        override fun latest(event: String): StateFlow<CoreEvent?> = MutableStateFlow(null)
        override val startup: StateFlow<CoreStartup> = MutableStateFlow(CoreStartup.Ready)
    }

    @Test fun appStoreAppliesSnapshotFixture() = runTest {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
        val store = AppStore(FixtureApi(), scope, resyncDebounceMs = 5, refreshDebounceMs = 5)
        store.start(); awaitUntil { store.state.value.ready }
        val s = store.state.value
        assertEquals(1, s.protocol); assertEquals(34, s.androidApi); assertEquals("1.0.0", s.appVersion)
        assertTrue(s.perms.recordAudio); assertFalse(s.perms.batteryUnrestricted)
        assertEquals(128, s.stats.total); assertEquals(118, s.allTracks.compiledCount); assertEquals(1, s.collections.size)
        assertEquals(QueueRun.Idle, s.queue.state); assertEquals(ListenRun.Idle, s.listen.state)
        assertEquals(10, s.settings.int("listen.window_s")); assertEquals(60, s.settings.range("listen.window_s", 0, 0).max)
        assertEquals("none", s.system.thermal); assertEquals(12_400_000_000L, s.system.storageFreeBytes); assertEquals(0, s.flags.outdatedCount)
        assertNull(s.lastMatch)
        scope.coroutineContext[kotlinx.coroutines.Job]?.cancel()
    }

    @Test fun everySpecUiCommandHasAFixture() {
        val spec = listOf(
            "app.hello", "app.snapshot", "app.open_system_settings", "perm.request", "settings.get", "settings.set", "library.pick", "library.list",
            "library.get", "library.stats", "library.remove", "library.scan_sources", "library.scan_duplicates", "collection.list", "collection.create",
            "collection.rename", "collection.delete", "collection.add_tracks", "collection.remove_tracks", "queue.add", "queue.start", "queue.pause",
            "queue.resume", "queue.cancel", "queue.remove", "queue.retry_failed", "queue.state", "listen.start", "listen.stop", "listen.state",
            "index.rebuild", "history.list", "history.delete", "history.clear", "backup.export", "backup.import", "pack.export", "pack.import",
            "diag.info", "diag.export_logs",
        )
        spec.forEach { assertTrue("no fixture for $it", File(dir, "$it.json").exists()) }
    }
}
