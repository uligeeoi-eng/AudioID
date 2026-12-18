package com.audioid.app.fake

import com.audioid.app.api.CoreApi
import com.audioid.app.api.CoreEvent
import com.audioid.app.api.CoreResult
import com.audioid.app.api.CoreStartup
import com.audioid.app.ui.model.jsonArrayOf
import com.audioid.app.ui.model.jsonOf
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.ConcurrentHashMap
import kotlin.random.Random

/**
 * Debug-only implementation of [CoreApi] with in-memory data (01 §11): all UI commands of 00 §8.3, events with the
 * same names and `seq`, real `library.list` semantics (q, statuses, dup_only, sort, offset/limit). Internal commands
 * (§8.3a) answer `E_UNKNOWN_CMD`, like `CoreApiImpl`. Not packaged into release (lives in `src/debug`).
 */
class FakeCoreApi(
    private val scope: CoroutineScope,
    val scenario: Scenario = Scenario(),
    private val now: () -> Long = System::currentTimeMillis,
) : CoreApi {

    // ---------------- model ----------------
    private class T(
        val id: Long, var name: String, val size: Long, val durationMs: Long, val exact: Boolean, var status: String,
        var outdatedReason: String? = null, var errorCode: String? = null, var compiledAt: Long? = null, val addedAt: Long,
        var sourceOk: Boolean = true, var dupKind: String? = null, var dupOf: Long? = null, var prev: String = "new",
    )
    private class C(val id: Long, var name: String, val members: MutableSet<Long>, val createdAt: Long)
    private class H(val id: Long, val ts: Long, val trackId: Long?, val name: String, val score: Int?, val posMs: Long?)

    private val lock = Any()
    private val rnd = Random(scenario.seed)
    private val tracks = LinkedHashMap<Long, T>()
    private val colls = LinkedHashMap<Long, C>()
    private val history = ArrayList<H>()
    private var nextTrack = 1L
    private var nextColl = 1L
    private var nextHist = 1L
    private var seq = 0L
    private var seqCalls = 0

    private val settingsDefaults = linkedMapOf<String, Any>(
        "listen.window_s" to 10, "listen.pause_s" to 5, "listen.sensitivity" to "balanced", "listen.repeat_guard" to true,
        "listen.repeat_min_gap_s" to 15, "listen.energy_gate" to true, "listen.robust" to false, "listen.mic_voice" to false, "listen.auto_stop_min" to 0,
        "memory.limit_mb" to 0, "listen.index_ram_mb" to 0, "listen.threads" to 1, "listen.custom.eval_ms" to 500,
        "listen.custom.min_votes" to 14, "listen.custom.ratio_x10" to 25, "listen.custom.min_span_ms" to 3000, "listen.custom.min_buckets" to 3,
        "listen.custom.confirmations" to 2, "compile.concurrency" to 1, "compile.only_charging" to false, "compile.auto_dup_scan" to true,
        "notify.on_recognition" to true, "notify.on_compile_done" to false, "history.max_rows" to 5000, "ui.theme" to "system",
    )
    private val settingsRanges = linkedMapOf(
        "listen.window_s" to (8 to 60), "listen.pause_s" to (0 to 600), "listen.repeat_min_gap_s" to (5 to 120),
        "listen.auto_stop_min" to (0 to 1440), "compile.concurrency" to (1 to 4), "memory.limit_mb" to (0 to 1024), "listen.index_ram_mb" to (0 to 1024), "listen.threads" to (1 to 4),
        "listen.custom.eval_ms" to (23 to 2000), "listen.custom.min_votes" to (4 to 80), "listen.custom.ratio_x10" to (10 to 60),
        "listen.custom.min_span_ms" to (500 to 8000), "listen.custom.min_buckets" to (1 to 8), "listen.custom.confirmations" to (1 to 5), "history.max_rows" to (100 to 100000),
    )
    private val settings = LinkedHashMap(settingsDefaults)

    private var recordAudio = scenario.perm == "granted"
    private var notifications = scenario.androidApi < 33
    private var interruptedQueue = scenario.interruptedQueue
    private var interruptedListen = scenario.interruptedListen

    // ---------------- CoreApi plumbing ----------------
    private val _events = MutableSharedFlow<CoreEvent>(extraBufferCapacity = 512)
    override val events: SharedFlow<CoreEvent> = _events.asSharedFlow()
    private val latestFlows = ConcurrentHashMap<String, MutableStateFlow<CoreEvent?>>()
    override fun latest(event: String): StateFlow<CoreEvent?> = latestFlows.getOrPut(event) { MutableStateFlow(null) }.asStateFlow()
    private val _startup = MutableStateFlow<CoreStartup>(CoreStartup.Starting)
    override val startup: StateFlow<CoreStartup> = _startup.asStateFlow()

    init {
        generate()
        scope.launch {
            delay(scenario.latencyMs)
            if (scenario.startupFailed) { _startup.value = CoreStartup.Failed("E_INTERNAL", "fake startup failure"); return@launch }
            _startup.value = CoreStartup.Ready
            if (scenario.warnings.isNotEmpty()) {
                delay(50)
                scenario.warnings.forEach { reliable("system.warning", jsonOf("code" to it, "active" to true)) }
            }
        }
    }

    /** Debug-panel hook (01 §11): emit any event by hand, e.g. `emit("system.warning", …)`. */
    fun emit(name: String, data: JSONObject = JSONObject(), reliable: Boolean = false) {
        if (reliable) reliable(name, data) else if (name in LATEST) latest(name, data) else kotlinEvent(name, data)
    }

    private fun reliable(name: String, data: JSONObject) {
        val s = synchronized(lock) {
            seq++
            seqCalls++
            if (scenario.eventGap && seqCalls == 6) seq++      // one skipped seq -> UI must resync
            seq
        }
        _events.tryEmit(CoreEvent(name, s, now(), data))
    }

    private fun kotlinEvent(name: String, data: JSONObject) { _events.tryEmit(CoreEvent(name, 0, now(), data)) }

    private fun latest(name: String, data: JSONObject) {
        latestFlows.getOrPut(name) { MutableStateFlow(null) }.value = CoreEvent(name, 0, now(), data)
    }

    private fun ok(data: JSONObject = JSONObject()): CoreResult = CoreResult.Ok(data)
    private fun err(code: String, retryable: Boolean = false, details: JSONObject = JSONObject()): CoreResult =
        CoreResult.Err(code, retryable, details, "fake: $code")

    // ---------------- data generation ----------------
    private fun generate() {
        val n = scenario.tracks
        val t0 = now() - 86_400_000L * 30
        for (i in 0 until n) {
            val id = nextTrack++
            val name = when (i % 3) { 0 -> "Track_%04d.mp3".format(i + 1); 1 -> "Пісня_%04d.mp3".format(i + 1); else -> "Live at Café %d.mp3".format(i + 1) }
            val dur = 120_000L + rnd.nextLong(300_000)
            val roll = rnd.nextInt(100)
            val status = when {
                roll < scenario.failedPct -> "failed"
                roll < scenario.failedPct + 2 -> "outdated"
                roll < scenario.failedPct + 14 -> "new"
                else -> "compiled"
            }
            val t = T(id, name, dur * 16, dur, rnd.nextInt(10) != 0, status, addedAt = t0 + i * 1000L)
            if (status == "compiled" || status == "outdated") t.compiledAt = t.addedAt + 60_000
            if (status == "failed") t.errorCode = FAIL_CODES[rnd.nextInt(FAIL_CODES.size)]
            if (status == "outdated") t.outdatedReason = if (rnd.nextBoolean()) "file_changed" else "algo_updated"
            if (rnd.nextInt(100) < 2) t.sourceOk = false
            tracks[id] = t
        }
        // a few duplicates
        val list = tracks.values.toList()
        if (list.size > 10) { list[3].dupKind = "exact"; list[3].dupOf = list[2].id; list[7].dupKind = "acoustic"; list[7].dupOf = list[6].id; list[9].dupKind = "suspect"; list[9].dupOf = list[8].id }
        if (scenario.allErrors) FAIL_CODES.forEach { code ->
            val id = nextTrack++
            tracks[id] = T(id, "err_${code.lowercase()}.mp3", 4_000_000, 250_000, true, "failed", errorCode = code, addedAt = now())
        }
        repeat(scenario.queued) {
            tracks.values.firstOrNull { it.status == "new" }?.let { it.status = "queued"; it.prev = "new" }
        }
        repeat(scenario.outdated) {
            tracks.values.firstOrNull { it.status == "compiled" }?.let { it.status = "outdated"; it.outdatedReason = "file_changed" }
        }
        val compiled = tracks.values.filter { it.status == "compiled" }.map { it.id }
        for (k in 0 until scenario.libraries) {
            val id = nextColl++
            colls[id] = C(id, listOf("Вечірка", "Дорога", "Робота", "Спорт")[k % 4] + if (k >= 4) " ${k / 4 + 1}" else "", compiled.filterIndexed { i, _ -> i % (k + 2) == 0 }.take(60).toMutableSet(), t0)
        }
        history += H(nextHist++, now() - 3_600_000, compiled.firstOrNull(), tracks[compiled.firstOrNull() ?: 0]?.name ?: "—", 92, 31_000)
    }

    // ---------------- JSON builders ----------------
    private fun row(t: T): JSONObject = JSONObject()
        .put("id", t.id).put("name", t.name).put("size", t.size)
        .put("duration_ms", t.durationMs).put("duration_exact", t.exact).put("status", t.status)
        .put("outdated_reason", t.outdatedReason ?: JSONObject.NULL).put("error_code", t.errorCode ?: JSONObject.NULL)
        .put("compiled_at_ms", t.compiledAt ?: JSONObject.NULL).put("added_at_ms", t.addedAt).put("source_ok", t.sourceOk)
        .put("dup", JSONObject().put("kind", t.dupKind ?: JSONObject.NULL).put("of_id", t.dupOf ?: JSONObject.NULL))
        .put("warn_flags", 0)

    private fun collRow(c: C): JSONObject {
        val others = colls.values.filter { it.id != c.id }.flatMap { it.members }.toSet()
        return JSONObject().put("id", c.id).put("name", c.name).put("track_count", c.members.size)
            .put("compiled_count", c.members.count { tracks[it]?.status == "compiled" })
            .put("exclusive_count", c.members.count { it !in others }).put("created_at_ms", c.createdAt)
    }

    private fun statsJson(collectionId: Long? = null): JSONObject {
        val src = collectionId?.let { id -> colls[id]?.members?.mapNotNull { tracks[it] } } ?: tracks.values.toList()
        val by = JSONObject()
        src.groupBy { it.status }.forEach { (k, v) -> by.put(k, v.size) }
        return JSONObject().put("total", src.size).put("by_status", by)
            .put("total_duration_ms", src.sumOf { it.durationMs }).put("total_size_bytes", src.sumOf { it.size })
            .put("outdated_count", src.count { it.status == "outdated" }).put("dup_count", src.count { it.dupKind != null })
            .put("indexable_count", src.count { it.status == "compiled" })
            .put("index", JSONObject().put("state", if (src.any { it.status == "compiled" }) "ready" else "none").put("tracks", src.count { it.status == "compiled" }).put("entries", src.count { it.status == "compiled" } * 8000L).put("bytes", src.count { it.status == "compiled" } * 64_000L).put("built_at_ms", now()))
    }

    private fun settingsJson(): JSONObject {
        val ranges = JSONObject()
        settingsRanges.forEach { (k, r) -> ranges.put(k, JSONObject().put("min", r.first).put("max", r.second)) }
        return JSONObject().put("values", JSONObject(settings as Map<*, *>)).put("defaults", JSONObject(settingsDefaults as Map<*, *>)).put("ranges", ranges)
    }

    // ---------------- queue / listen state ----------------
    private var qState = "idle"
    private var qTotal = 0; private var qDone = 0; private var qFailed = 0; private var qSkipped = 0
    private var qCurrent: Long? = null
    private var qPct = 0f
    private var qStarted: Long? = null
    private var qJob: Job? = null

    private fun queueJson(): JSONObject {
        val remaining = tracks.values.count { it.status == "queued" || it.status == "compiling" }
        val cur = qCurrent?.let { tracks[it] }
        val eta = if (qState == "running" && remaining > 0) remaining * scenario.queueItemMs else null
        return JSONObject().put("state", qState).put("total", qTotal).put("done", qDone).put("failed", qFailed).put("skipped", qSkipped)
            .put("remaining", remaining)
            .put("current", cur?.let { JSONObject().put("id", it.id).put("name", it.name).put("pct", qPct.toDouble()) } ?: JSONObject.NULL)
            .put("started_at_ms", qStarted ?: JSONObject.NULL).put("eta_ms", eta ?: JSONObject.NULL)
    }

    private fun publishQueue() = latest("queue.state", synchronized(lock) { queueJson() })

    private var lState = "idle"
    private var lSince = 0L
    private var lListened = 0L
    private var lConfidence = 0f
    private var lPauseLeft: Long? = null
    private var lNow: JSONObject? = null
    private var lJob: Job? = null

    /** `listen.robust` as it was when the session started, like the core: changing it later waits for the next start. */
    private var lRobust = false

    private fun windowS(): Int {
        val stored = settings["listen.window_s"] as Int
        val robust = if (lState == "idle") settings["listen.robust"] == true else lRobust
        return if (robust) maxOf(stored, 20) else stored
    }

    private fun listenJson(): JSONObject {
        val deg = JSONArray(scenario.warnings.filter { it == "W_MIC_SILENCED" || it == "W_MIC_CLIPPING" || it == "W_THERMAL" })
        return JSONObject().put("state", lState).put("since_ms", lSince)
            .put("window_ms", windowS() * 1000L).put("listened_ms", lListened)
            .put("pause_left_ms", lPauseLeft ?: JSONObject.NULL).put("level_db", JSONObject.NULL).put("confidence", lConfidence.toDouble())
            .put("now_playing", lNow ?: JSONObject.NULL).put("degraded", if (lState == "listening") deg else JSONArray())
            .put("index", JSONObject().put("tracks", tracks.values.count { it.status == "compiled" }).put("entries", 0))
            .put("error", JSONObject.NULL)
    }

    private fun publishListen() = latest("listen.state", synchronized(lock) { listenJson() })

    // ---------------- selection / list helpers ----------------
    private fun matching(q: String?, statuses: List<String>?, dupOnly: Boolean, collectionId: Long?): List<T> {
        val members = collectionId?.let { colls[it]?.members }
        val needle = q?.lowercase()
        return tracks.values.filter { t ->
            (members == null || t.id in members) &&
                (needle.isNullOrEmpty() || t.name.lowercase().contains(needle)) &&
                (statuses.isNullOrEmpty() || t.status in statuses) &&
                (!dupOnly || t.dupKind != null)
        }
    }

    private fun resolve(sel: JSONObject?): List<T>? {
        if (sel == null) return null
        val m = sel.optJSONObject("all_matching")
        if (m != null) {
            val except = sel.optJSONArray("except_ids")?.let { a -> (0 until a.length()).map { a.optLong(it) }.toSet() } ?: emptySet()
            val st = m.optJSONArray("statuses")?.let { a -> (0 until a.length()).map { a.optString(it) } }
            return matching(m.optString("q").ifEmpty { null }, st, m.optBoolean("dup_only"), if (m.has("collection_id")) m.optLong("collection_id") else null)
                .filter { it.id !in except }
        }
        val ids = sel.optJSONArray("ids") ?: return null
        return (0 until ids.length()).mapNotNull { tracks[ids.optLong(it)] }
    }

    private fun sortCmp(key: String, asc: Boolean): Comparator<T> {
        val c: Comparator<T> = when (key) {
            "duration" -> compareBy<T> { it.durationMs }
            "size" -> compareBy<T> { it.size }
            "status" -> compareBy<T> { it.status }
            "compiled_at" -> Comparator { a, b -> compareValues(a.compiledAt ?: Long.MAX_VALUE, b.compiledAt ?: Long.MAX_VALUE) }
            "added_at" -> compareBy<T> { it.addedAt }
            else -> Comparator { a, b -> a.name.compareTo(b.name, ignoreCase = true) }
        }
        return (if (asc) c else c.reversed()).thenBy { it.id }
    }

    private fun libraryChanged(reason: String) = reliable("library.changed", jsonOf("rev" to now(), "reason" to reason))
    private fun collectionChanged() = reliable("collection.changed", JSONObject())

    // ---------------- command dispatcher ----------------
    override suspend fun call(cmd: String, args: JSONObject): CoreResult {
        val lat = scenario.latencyMs + if (scenario.latencyJitterMs > 0) rnd.nextLong(scenario.latencyJitterMs) else 0
        if (lat > 0) delay(lat)
        if (_startup.value is CoreStartup.Failed && cmd !in setOf("app.hello", "app.open_system_settings", "perm.request", "diag.export_logs")) return err("E_INTERNAL")
        return try { dispatch(cmd, args) } catch (e: kotlinx.coroutines.CancellationException) { throw e } catch (e: Exception) { err("E_BAD_REQUEST") }
    }

    private suspend fun dispatch(cmd: String, a: JSONObject): CoreResult = when (cmd) {
        "app.hello" -> ok(jsonOf("protocol" to 1, "app_version" to "0.0.0-fake", "algo_version" to 1, "android_api" to scenario.androidApi))
        "app.snapshot" -> synchronized(lock) {
            ok(JSONObject()
                .put("perms", JSONObject().put("record_audio", recordAudio).put("notifications", notifications).put("battery_unrestricted", false))
                .put("settings", settingsJson()).put("library", JSONObject().put("stats", statsJson()))
                .put("collections", JSONArray(colls.values.map(::collRow))).put("queue", queueJson()).put("listen", listenJson())
                .put("system", JSONObject().put("thermal", if ("W_THERMAL" in scenario.warnings) "severe" else "none").put("storage_free_bytes", 12_400_000_000L))
                .put("flags", JSONObject().put("interrupted_queue", interruptedQueue).put("interrupted_listen", interruptedListen)
                    .put("outdated_count", tracks.values.count { it.status == "outdated" })))
        }
        "app.open_system_settings" -> ok()
        "perm.request" -> permRequest(a.optString("name"))
        "settings.get" -> synchronized(lock) { ok(settingsJson()) }
        "settings.set" -> settingsSet(a.optJSONObject("patch"))
        "library.pick" -> libraryPick(a)
        "library.list" -> libraryList(a)
        "library.get" -> synchronized(lock) {
            val t = tracks[a.optLong("id")] ?: return err("E_NOT_FOUND")
            val det = JSONObject().put("content_hash_hex", "00".repeat(16)).put("fp_count", 1000).put("algo_version", 1)
                .put("error_message", JSONObject.NULL).put("uri_kind", "saf")
                .put("dup_of", t.dupOf?.let { tracks[it] }?.let { JSONObject().put("id", it.id).put("name", it.name) } ?: JSONObject.NULL)
                .put("group_members", JSONArray(tracks.values.filter { it.dupOf == t.id || it.id == t.dupOf }.map { JSONObject().put("id", it.id).put("name", it.name) }))
                .put("collections", JSONArray(colls.values.filter { t.id in it.members }.map { JSONObject().put("id", it.id).put("name", it.name) }))
            ok(JSONObject().put("track", row(t)).put("details", det))
        }
        "library.stats" -> synchronized(lock) { ok(statsJson(if (a.has("collection_id")) a.optLong("collection_id") else null)) }
        "library.remove" -> libraryRemove(a)
        "library.scan_sources" -> synchronized(lock) { ok(jsonOf("checked" to tracks.size, "missing" to tracks.values.count { !it.sourceOk }, "changed" to 0)) }
        "library.scan_duplicates" -> synchronized(lock) { ok(jsonOf("groups" to tracks.values.count { it.dupKind != null }, "members" to tracks.values.count { it.dupKind != null } * 2)) }
        "collection.list" -> synchronized(lock) {
            val all = tracks.values
            ok(JSONObject().put("all", JSONObject().put("track_count", all.size).put("compiled_count", all.count { it.status == "compiled" }))
                .put("collections", JSONArray(colls.values.map(::collRow))))
        }
        "collection.create" -> collectionCreate(a.optString("name"))
        "collection.rename" -> collectionRename(a)
        "collection.delete" -> collectionDelete(a)
        "collection.add_tracks" -> collectionMembers(a, add = true)
        "collection.remove_tracks" -> collectionMembers(a, add = false)
        "queue.add" -> queueAdd(a)
        "queue.start", "queue.resume" -> queueStart(cmd)
        "queue.pause" -> synchronized(lock) { if (qState == "running") qState = "pausing"; ok(queueJson()) }.also { publishQueue() }
        "queue.cancel" -> synchronized(lock) { if (qState == "running" || qState == "paused" || qState == "pausing") qState = "cancelling"; ok(queueJson()) }.also { publishQueue() }
        "queue.remove" -> queueRemove(a)
        "queue.retry_failed" -> synchronized(lock) {
            val f = tracks.values.filter { it.status == "failed" }
            f.forEach { it.status = "queued"; it.prev = "failed"; it.errorCode = null }
            ok(jsonOf("queued" to f.size))
        }.also { libraryChanged("compile"); publishQueue() }
        "queue.state" -> synchronized(lock) { ok(queueJson()) }
        "listen.start" -> listenStart()
        "listen.stop" -> listenStop()
        "listen.state" -> synchronized(lock) { ok(listenJson()) }
        "index.rebuild" -> ok()
        "history.list" -> historyList(a)
        "history.delete" -> synchronized(lock) {
            val ids = a.optJSONArray("ids")?.let { x -> (0 until x.length()).map { x.optLong(it) }.toSet() } ?: return err("E_BAD_REQUEST")
            val before = history.size; history.removeAll { it.id in ids }
            ok(jsonOf("deleted" to before - history.size))
        }.also { reliable("history.changed", JSONObject()) }
        "history.clear" -> synchronized(lock) { val n = history.size; history.clear(); ok(jsonOf("deleted" to n)) }.also { reliable("history.changed", JSONObject()) }
        "backup.export" -> { delay(30); ok(jsonOf("bytes" to 1_200_000L, "tracks" to synchronized(lock) { tracks.size })) }
        "backup.import" -> synchronized(lock) {
            if (qState != "idle" || lState != "idle") err("E_STATE") else ok(jsonOf("tracks" to tracks.size, "sources_missing" to tracks.values.count { !it.sourceOk }))
        }
        "pack.export" -> packExport(a)
        "pack.import" -> packImport(a)
        "diag.info" -> ok(JSONObject().put("versions", JSONObject().put("app", "0.0.0-fake").put("algo", 1)).put("free_storage_bytes", 12_400_000_000L)
            .put("abi", "arm64-v8a").put("thermal", "none").put("battery_optimized", true).put("last_exit_reasons", JSONArray())
            .put("cpu", JSONObject().put("abi", "arm64-v8a").put("features", JSONArray())))
        "diag.export_logs" -> ok(jsonOf("bytes" to 42_000L))
        else -> err("E_UNKNOWN_CMD")        // includes internal commands of 00 §8.3a
    }

    // ---------------- handlers ----------------
    private fun permRequest(name: String): CoreResult = synchronized(lock) {
        when (name) {
            "record_audio" -> when (scenario.perm) {
                "denied" -> ok(jsonOf("granted" to false, "permanently_denied" to false))
                "blocked" -> ok(jsonOf("granted" to false, "permanently_denied" to true))
                else -> { recordAudio = true; kotlinEvent("perm.changed", JSONObject().put("record_audio", true).put("notifications", notifications)); ok(jsonOf("granted" to true, "permanently_denied" to false)) }
            }
            "notifications" -> { notifications = true; kotlinEvent("perm.changed", JSONObject().put("record_audio", recordAudio).put("notifications", true)); ok(jsonOf("granted" to true, "permanently_denied" to false)) }
            else -> err("E_BAD_REQUEST")
        }
    }

    private fun settingsSet(patch: JSONObject?): CoreResult {
        if (patch == null) return err("E_BAD_REQUEST")
        val changed = JSONObject()
        synchronized(lock) {
            for (k in patch.keys().asSequence().toList()) {
                val def = settingsDefaults[k] ?: return err("E_BAD_REQUEST")
                val v = patch.get(k)
                val saved: Any = when (def) {
                    is Int -> { val r = settingsRanges[k]!!; (v as? Number ?: return err("E_BAD_REQUEST")).toInt().coerceIn(r.first, r.second) }
                    is Boolean -> v as? Boolean ?: return err("E_BAD_REQUEST")
                    else -> {
                        val s = v as? String ?: return err("E_BAD_REQUEST")
                        val ok = when (k) { "ui.theme" -> s in listOf("system", "dark", "light"); "listen.sensitivity" -> s in listOf("strict", "balanced", "sensitive", "custom"); else -> true }
                        if (!ok) return err("E_BAD_REQUEST"); s
                    }
                }
                settings[k] = saved; changed.put(k, saved)
            }
        }
        reliable("settings.changed", JSONObject().put("values", changed))
        return ok(JSONObject().put("values", changed))
    }

    private suspend fun libraryPick(a: JSONObject): CoreResult {
        val coll = if (a.has("collection_id")) a.optLong("collection_id") else null
        if (coll != null && synchronized(lock) { colls[coll] } == null) return err("E_NOT_FOUND")
        val phases = listOf("scanning", "staging", "adding", "probing")
        phases.forEachIndexed { i, p -> latest("import.progress", jsonOf("phase" to p, "done" to (i + 1) * 5, "total" to 20)); delay(20) }
        val staged = if (scenario.androidApi < 30 && a.optString("mode") == "files") 2 else 0
        val added = synchronized(lock) {
            (1..19).map {
                val id = nextTrack++
                val dur = 150_000L + rnd.nextLong(200_000)
                tracks[id] = T(id, "Picked_%03d.mp3".format(id), dur * 16, dur, false, "new", addedAt = now())
                if (coll != null) colls[coll]!!.members.add(id)
                id
            }.size
        }
        libraryChanged("import"); collectionChanged()
        return ok(JSONObject().put("picked", 20).put("added", added).put("duplicate_uri", 0).put("suspected_dup", 0)
            .put("rejected", JSONArray().put(JSONObject().put("name", "Notes.txt").put("code", "E_NOT_MP3"))).put("staged", staged).put("linked_existing", 0))
    }

    private fun libraryList(a: JSONObject): CoreResult = synchronized(lock) {
        val limit = a.optInt("limit", 100); val offset = a.optInt("offset", 0)
        if (limit < 1 || limit > 200 || offset < 0) return err("E_BAD_REQUEST")
        val st = a.optJSONArray("statuses")?.let { x -> (0 until x.length()).map { x.optString(it) } }
        val sort = a.optJSONObject("sort")
        val list = matching(a.optString("q").ifEmpty { null }, st, a.optBoolean("dup_only"), if (a.has("collection_id")) a.optLong("collection_id") else null)
            .sortedWith(sortCmp(sort?.optString("key") ?: "name", sort?.optString("dir") != "desc"))
        ok(JSONObject().put("total", list.size).put("rows", JSONArray(list.drop(offset).take(limit).map(::row))))
    }

    private fun libraryRemove(a: JSONObject): CoreResult {
        val n = synchronized(lock) {
            val sel = resolve(a.optJSONObject("selection")) ?: return err("E_BAD_REQUEST")
            sel.forEach { tracks.remove(it.id); colls.values.forEach { c -> c.members.remove(it.id) } }
            sel.size
        }
        libraryChanged("remove"); collectionChanged()
        return ok(jsonOf("removed" to n))
    }

    private fun collectionCreate(raw: String): CoreResult {
        val name = raw.trim()
        val c = synchronized(lock) {
            if (name.isEmpty() || name.length > 60) return err("E_BAD_REQUEST")
            if (colls.values.any { it.name.equals(name, ignoreCase = true) }) return err("E_NAME_EXISTS")
            if (colls.size >= 500) return err("E_STATE", details = jsonOf("reason" to "collection_limit"))
            C(nextColl++, name, mutableSetOf(), now()).also { colls[it.id] = it }
        }
        collectionChanged()
        return ok(JSONObject().put("collection", synchronized(lock) { collRow(c) }))
    }

    private fun collectionRename(a: JSONObject): CoreResult {
        val name = a.optString("name").trim()
        val c = synchronized(lock) {
            val c = colls[a.optLong("id")] ?: return err("E_NOT_FOUND")
            if (name.isEmpty() || name.length > 60) return err("E_BAD_REQUEST")
            if (colls.values.any { it.id != c.id && it.name.equals(name, ignoreCase = true) }) return err("E_NAME_EXISTS")
            c.name = name; c
        }
        collectionChanged()
        return ok(JSONObject().put("collection", synchronized(lock) { collRow(c) }))
    }

    private fun collectionDelete(a: JSONObject): CoreResult {
        val (deleted, kept) = synchronized(lock) {
            val c = colls[a.optLong("id")] ?: return err("E_NOT_FOUND")
            val others = colls.values.filter { it.id != c.id }.flatMap { it.members }.toSet()
            colls.remove(c.id)
            when (a.optString("mode")) {
                "collection_only" -> 0 to c.members.size
                "with_tracks" -> { val ex = c.members.filter { it !in others }; ex.forEach { tracks.remove(it) }; ex.size to (c.members.size - ex.size) }
                else -> return err("E_BAD_REQUEST")
            }
        }
        collectionChanged(); if (deleted > 0) libraryChanged("remove")
        return ok(jsonOf("deleted_tracks" to deleted, "kept_tracks" to kept))
    }

    private fun collectionMembers(a: JSONObject, add: Boolean): CoreResult {
        val res = synchronized(lock) {
            val c = colls[a.optLong("id")] ?: return err("E_NOT_FOUND")
            val sel = resolve(a.optJSONObject("selection")) ?: return err("E_BAD_REQUEST")
            if (add) { val before = c.members.size; sel.forEach { c.members.add(it.id) }; jsonOf("added" to c.members.size - before, "already_members" to sel.size - (c.members.size - before)) }
            else { val before = c.members.size; sel.forEach { c.members.remove(it.id) }; jsonOf("removed" to before - c.members.size) }
        }
        collectionChanged()
        return ok(res)
    }

    private fun queueAdd(a: JSONObject): CoreResult {
        val force = a.optBoolean("force")
        val (queued, skipped) = synchronized(lock) {
            val sel = resolve(a.optJSONObject("selection")) ?: return err("E_BAD_REQUEST")
            var q = 0; var s = 0
            sel.forEach { t ->
                val skip = t.status == "compiling" || t.status == "queued" || t.status == "duplicate" || (t.status == "compiled" && !force)
                if (skip) s++ else { t.prev = t.status; t.status = "queued"; q++ }
            }
            q to s
        }
        libraryChanged("compile"); publishQueue()
        return ok(jsonOf("queued" to queued, "skipped" to skipped))
    }

    private fun queueRemove(a: JSONObject): CoreResult {
        val n = synchronized(lock) {
            val sel = resolve(a.optJSONObject("selection")) ?: return err("E_BAD_REQUEST")
            sel.filter { it.status == "queued" }.onEach { it.status = it.prev.takeIf { p -> p != "queued" } ?: "new" }.size
        }
        libraryChanged("compile"); publishQueue()
        return ok(jsonOf("removed" to n))
    }

    private fun queueStart(cmd: String): CoreResult {
        synchronized(lock) {
            val remaining = tracks.values.count { it.status == "queued" }
            if (qState == "idle" && remaining == 0) return ok(queueJson())
            if (qState == "idle") { qTotal = remaining; qDone = 0; qFailed = 0; qSkipped = 0; qStarted = now() }
            if (qState == "idle" || qState == "paused") qState = "running"
            interruptedQueue = false
        }
        publishQueue()
        if (qJob?.isActive != true) qJob = scope.launch { runQueue() }
        return ok(synchronized(lock) { queueJson() })
    }

    private suspend fun runQueue() {
        while (scope.isActive) {
            val next: T? = synchronized(lock) {
                when (qState) {
                    "running" -> tracks.values.firstOrNull { it.status == "queued" }?.also { qCurrent = it.id; qPct = 0f; it.status = "compiling" }
                    else -> null
                }
            }
            if (next == null) {
                val finish = synchronized(lock) {
                    when (qState) {
                        "running" -> { qState = "idle"; true }
                        "pausing" -> { qState = "paused"; false }
                        "cancelling" -> {
                            tracks.values.filter { it.status == "queued" }.forEach { it.status = it.prev.takeIf { p -> p != "queued" } ?: "new" }
                            qState = "idle"; qCurrent = null; false
                        }
                        else -> false
                    }
                }
                publishQueue()
                if (finish) {
                    val d = synchronized(lock) { JSONObject().put("done", qDone).put("failed", qFailed).put("skipped", qSkipped).put("elapsed_ms", now() - (qStarted ?: now())) }
                    reliable("queue.finished", d); libraryChanged("compile")
                }
                if (synchronized(lock) { qState == "idle" || qState == "paused" }) { if (synchronized(lock) { qState == "idle" }) return else delay(20); continue }
                continue
            }
            publishQueue()
            val steps = 5
            for (i in 1..steps) {
                delay((scenario.queueItemMs / steps).coerceAtLeast(1))
                synchronized(lock) { qPct = i / steps.toFloat() }
                latest("queue.progress", jsonOf("id" to next.id, "pct" to (i / steps.toDouble()), "elapsed_ms" to i * scenario.queueItemMs / steps))
            }
            val fail = next.id % 33L == 0L
            synchronized(lock) {
                if (fail) { next.status = "failed"; next.errorCode = "E_NO_FEATURES"; qFailed++ } else { next.status = "compiled"; next.compiledAt = now(); qDone++ }
                qCurrent = null; qPct = 0f
            }
            reliable("queue.item", JSONObject().put("id", next.id).put("status", next.status).put("error_code", next.errorCode ?: JSONObject.NULL).put("duration_ms", next.durationMs))
            libraryChanged("compile")
            publishQueue()
        }
    }

    private fun listenStart(): CoreResult {
        synchronized(lock) {
            if (!recordAudio) return err("E_PERMISSION")
            if (tracks.values.none { it.status == "compiled" }) return err("E_INDEX_EMPTY")
            if (lState != "idle") return ok(listenJson())
            lRobust = settings["listen.robust"] == true
            lState = "preparing"; lSince = now(); lListened = 0; lConfidence = 0f; lPauseLeft = null; lNow = null; interruptedListen = false
        }
        publishListen()
        lJob?.cancel()
        lJob = scope.launch { runListen() }
        return ok(synchronized(lock) { listenJson() })
    }

    private suspend fun runListen() {
        latest("index.progress", jsonOf("phase" to "building", "pct" to 50)); delay(scenario.prepareMs / 2)
        latest("index.progress", jsonOf("phase" to "building", "pct" to 100)); delay(scenario.prepareMs / 2)
        synchronized(lock) { lState = "listening"; lSince = now() }
        publishListen()
        var sinceMatch = 0L
        val tick = scenario.levelEveryMs.coerceAtLeast(5)
        while (scope.isActive) {
            delay(tick)
            val state = synchronized(lock) { lState }
            if (state == "stopping" || state == "idle") break
            if (state == "cooldown") {
                val left = synchronized(lock) { (lPauseLeft ?: 0) - tick }
                if (left <= 0) { synchronized(lock) { lState = "listening"; lPauseLeft = null; lListened = 0; lConfidence = 0f; sinceMatch = 0 }; publishListen() }
                else { synchronized(lock) { lPauseLeft = left }; publishListen() }
                continue
            }
            sinceMatch += tick
            synchronized(lock) { lListened += tick; lConfidence = (sinceMatch.toFloat() / scenario.matchAfterMs).coerceAtMost(0.99f) }
            latest("listen.level", jsonOf("db" to -60.0 + rnd.nextDouble() * 40))
            publishListen()
            if (sinceMatch >= scenario.matchAfterMs) {
                val m = synchronized(lock) {
                    val pool = tracks.values.filter { it.status == "compiled" }
                    if (pool.isEmpty()) null else {
                        val t = pool[rnd.nextInt(pool.size)]
                        val h = H(nextHist++, now(), t.id, t.name, 80 + rnd.nextInt(19), 20_000L + rnd.nextInt(200_000))
                        history.add(0, h)
                        lNow = JSONObject().put("track_id", t.id).put("name", t.name).put("position_ms", h.posMs)
                        lState = "cooldown"; lPauseLeft = scenario.cooldownMs
                        h
                    }
                }
                if (m != null) {
                    reliable("listen.match", JSONObject().put("history_id", m.id).put("track_id", m.trackId ?: 0).put("name", m.name).put("score", m.score ?: 0)
                        .put("position_ms", m.posMs ?: 0).put("ts_ms", m.ts).put("notify", true))
                    reliable("history.changed", JSONObject())
                    publishListen()
                }
            }
        }
    }

    private suspend fun listenStop(): CoreResult {
        synchronized(lock) { if (lState != "idle") lState = "stopping" }
        publishListen()
        lJob?.cancel()
        delay(10)
        synchronized(lock) { lState = "idle"; lPauseLeft = null; lListened = 0; lConfidence = 0f; lNow = null }
        publishListen()
        return ok(synchronized(lock) { listenJson() })
    }

    private fun historyList(a: JSONObject): CoreResult = synchronized(lock) {
        val limit = a.optInt("limit", 100); val offset = a.optInt("offset", 0)
        if (limit < 1 || limit > 200 || offset < 0) return err("E_BAD_REQUEST")
        val q = a.optString("q").lowercase()
        val list = history.filter { q.isEmpty() || it.name.lowercase().contains(q) }
        ok(JSONObject().put("total", list.size).put("rows", JSONArray(list.drop(offset).take(limit).map {
            JSONObject().put("id", it.id).put("ts_ms", it.ts).put("track_id", it.trackId ?: JSONObject.NULL).put("name", it.name)
                .put("score", it.score ?: JSONObject.NULL).put("position_ms", it.posMs ?: JSONObject.NULL)
        })))
    }

    private suspend fun packExport(a: JSONObject): CoreResult {
        if (a.has("collection_id") && a.has("selection")) return err("E_BAD_REQUEST")
        val (n, skipped) = synchronized(lock) {
            val src = when {
                a.has("collection_id") -> colls[a.optLong("collection_id")]?.members?.mapNotNull { tracks[it] } ?: return err("E_NOT_FOUND")
                a.has("selection") -> resolve(a.optJSONObject("selection")) ?: return err("E_BAD_REQUEST")
                else -> tracks.values.toList()
            }
            src.count { it.status == "compiled" } to src.count { it.status != "compiled" }
        }
        listOf(0, 50, 100).forEach { latest("pack.progress", jsonOf("phase" to "export", "done" to it * n / 100, "total" to n)); delay(15) }
        return ok(jsonOf("bytes" to n * 1_100_000L / 10, "tracks" to n, "skipped_not_compiled" to skipped))
    }

    private suspend fun packImport(a: JSONObject): CoreResult {
        listOf(0, 50, 100).forEach { latest("pack.progress", jsonOf("phase" to "import", "done" to it * 3 / 100, "total" to 3)); delay(15) }
        when (scenario.packError) { "incompatible" -> return err("E_PACK_INCOMPATIBLE"); "corrupt" -> return err("E_PACK_CORRUPT") }
        val target: C
        val added: Int
        synchronized(lock) {
            target = if (a.has("collection_id")) colls[a.optLong("collection_id")] ?: return err("E_NOT_FOUND") else {
                var name = "Імпортована бібліотека"; var i = 2
                while (colls.values.any { it.name.equals(name, true) }) name = "Імпортована бібліотека (${i++})"
                C(nextColl++, name, mutableSetOf(), now()).also { colls[it.id] = it }
            }
            added = 3
            repeat(added) {
                val id = nextTrack++
                tracks[id] = T(id, "Pack_%03d.mp3".format(id), 4_000_000, 250_000, true, "compiled", compiledAt = now(), addedAt = now(), sourceOk = false)
                target.members.add(id)
            }
        }
        libraryChanged("pack"); collectionChanged()
        return ok(JSONObject().put("collection", JSONObject().put("id", target.id).put("name", target.name)).put("added", added).put("already_present", 1)
            .put("rejected", JSONArray().put(JSONObject().put("name", "Old_track.mp3").put("code", "E_CORRUPT"))))
    }

    companion object {
        private val LATEST = setOf("queue.state", "queue.progress", "listen.state", "listen.level", "index.progress", "import.progress", "pack.progress")
        private val FAIL_CODES = listOf("E_SOURCE_MISSING", "E_SOURCE_DENIED", "E_IO", "E_IO_TIMEOUT", "E_NOT_MP3", "E_CORRUPT", "E_TOO_SHORT", "E_TOO_LONG", "E_NO_FEATURES", "E_STORAGE_FULL")
    }
}
