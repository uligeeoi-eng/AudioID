package com.audioid.app.ui.store

import com.audioid.app.api.CoreApi
import com.audioid.app.api.CoreEvent
import com.audioid.app.api.CoreResult
import com.audioid.app.api.CoreStartup
import com.audioid.app.ui.model.CollectionCounts
import com.audioid.app.ui.model.CollectionRow
import com.audioid.app.ui.model.Flags
import com.audioid.app.ui.model.InfoKind
import com.audioid.app.ui.model.LibraryStats
import com.audioid.app.ui.model.ListenState
import com.audioid.app.ui.model.Match
import com.audioid.app.ui.model.Perms
import com.audioid.app.ui.model.QueueItemEvent
import com.audioid.app.ui.model.QueueState
import com.audioid.app.ui.model.SettingsState
import com.audioid.app.ui.model.SystemInfo
import com.audioid.app.ui.model.UiMsg
import com.audioid.app.ui.model.jsonOf
import com.audioid.app.ui.model.objects
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import org.json.JSONObject

/**
 * App-scope store (01 §2, §4). Subscribed to `api.events` / `api.latest(...)` for the whole process life, so reliable
 * events are not lost while the Activity is stopped. Pure Kotlin + coroutines: unit-tested on the JVM against `FakeCoreApi`.
 */
class AppStore(
    private val api: CoreApi,
    private val scope: CoroutineScope,
    private val resyncDebounceMs: Long = 300,
    private val refreshDebounceMs: Long = 250,
) {
    private val _state = MutableStateFlow(AppState())
    val state: StateFlow<AppState> = _state.asStateFlow()

    val startup: StateFlow<CoreStartup> get() = api.startup

    private val _navigate = MutableSharedFlow<String>(extraBufferCapacity = 8)
    /** `app.navigate{screen}` from Kotlin (notification tap etc.). */
    val navigate: SharedFlow<String> = _navigate.asSharedFlow()

    private val _messages = MutableSharedFlow<UiMsg>(extraBufferCapacity = 32)
    /** One-shot snackbar messages (errors, results). */
    val messages: SharedFlow<UiMsg> = _messages.asSharedFlow()

    private val _queueItems = MutableSharedFlow<QueueItemEvent>(extraBufferCapacity = 128)
    /** `queue.item`: lets open `PageCache`s update one row by id without a request. */
    val queueItems: SharedFlow<QueueItemEvent> = _queueItems.asSharedFlow()

    private var lastSeq: Long? = null
    private var started = false
    private var resyncJob: Job? = null
    private var statsJob: Job? = null
    private var collectionsJob: Job? = null

    /** Fast streams for leaf composables. */
    fun latest(event: String) = api.latest(event)

    fun start() {
        if (started) return
        started = true
        scope.launch(start = CoroutineStart.UNDISPATCHED) { api.events.collect { onEvent(it) } }
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            api.latest("queue.state").filterNotNull().collect { e -> _state.update { it.copy(queue = QueueState.fromJson(e.data)) } }
        }
        scope.launch(start = CoroutineStart.UNDISPATCHED) {
            api.latest("listen.state").filterNotNull().collect { e -> _state.update { it.copy(listen = ListenState.fromJson(e.data)) } }
        }
        scope.launch {
            val s = api.startup.first { it !is CoreStartup.Starting }
            if (s is CoreStartup.Ready) boot()
        }
    }

    /** Call on every `ON_START` of the Activity (00 §8.1). */
    fun onActivityStart() = resync()

    /** Debounced `app.snapshot` + state replace (also on a `seq` gap). */
    fun resync() {
        resyncJob?.cancel()
        resyncJob = scope.launch {
            delay(resyncDebounceMs)
            if (_state.value.ready) loadSnapshot() else if (api.startup.value is CoreStartup.Ready) boot()
        }
    }

    // ---- command helpers ----
    /** Calls a command; on `Err` posts a snackbar message (unless [report] is false). */
    suspend fun call(cmd: String, args: JSONObject = JSONObject(), report: Boolean = true, retry: (() -> Unit)? = null): CoreResult {
        val r = api.call(cmd, args)
        if (r is CoreResult.Err && report) report(r, retry)
        return r
    }

    fun report(e: CoreResult.Err, retry: (() -> Unit)? = null) {
        // The user closed the system dialog themselves (D-S07, Q2): their own choice, not a failure to show.
        if (e.code == "E_STATE" && e.details.optString("reason") == "cancelled") return
        _messages.tryEmit(UiMsg.Error(e.code, e.retryable, if (e.retryable) retry else null, e.details.optString("reason").ifEmpty { null }))
    }

    /** `settings.set` response: the core's clamped values are authoritative. */
    fun applySettingsValues(values: Map<String, Any?>) {
        _state.update { it.copy(settings = it.settings.withValues(values)) }
    }

    fun info(kind: InfoKind, a: Int = 0, b: Int = 0, c: Int = 0) {
        _messages.tryEmit(UiMsg.Info(kind, a, b, c))
    }

    /** Banner "Продовжити" after an interrupted queue (the core keeps the remaining rows). */
    fun startQueue() { scope.launch { call("queue.start") } }

    /** Banner "Перекомпілювати": queue every outdated song and start. */
    fun recompileOutdated() {
        scope.launch {
            val sel = com.audioid.app.ui.model.Selection.AllMatching(statuses = listOf("outdated")).toJson()
            val r = call("queue.add", jsonOf("selection" to sel, "force" to true))
            if (r is CoreResult.Ok) call("queue.start")
        }
    }

    suspend fun requestPermission(name: String): CoreResult = api.call("perm.request", jsonOf("name" to name))

    suspend fun openSystemSettings(target: String) { api.call("app.open_system_settings", jsonOf("target" to target)) }

    // ---- boot / snapshot ----
    private suspend fun boot() {
        when (val h = api.call("app.hello")) {
            is CoreResult.Ok -> _state.update {
                it.copy(
                    protocol = h.data.optInt("protocol"), appVersion = h.data.optString("app_version"),
                    algoVersion = h.data.optInt("algo_version"), androidApi = h.data.optInt("android_api"),
                )
            }
            is CoreResult.Err -> { report(h) ; return }
        }
        loadSnapshot()
    }

    private suspend fun loadSnapshot() {
        when (val r = api.call("app.snapshot")) {
            is CoreResult.Ok -> { applySnapshot(r.data); lastSeq = null }
            is CoreResult.Err -> report(r) { resync() }
        }
    }

    private fun applySnapshot(d: JSONObject) {
        _state.update { s ->
            val parsedSettings = SettingsState.fromJson(d.optJSONObject("settings"))
            val settings = if (parsedSettings.defaults.isEmpty()) parsedSettings.copy(defaults = s.settings.defaults, ranges = s.settings.ranges) else parsedSettings
            val stats = LibraryStats.fromJson(d.optJSONObject("library")?.optJSONObject("stats"))
            s.copy(
                ready = true,
                perms = Perms.fromJson(d.optJSONObject("perms")),
                settings = settings,
                collections = d.optJSONArray("collections").objects().map(CollectionRow::fromJson),
                stats = stats,
                allTracks = CollectionCounts(stats.total, stats.compiled),
                queue = d.optJSONObject("queue")?.let(QueueState::fromJson) ?: s.queue,
                listen = d.optJSONObject("listen")?.let(ListenState::fromJson) ?: s.listen,
                system = SystemInfo.fromJson(d.optJSONObject("system")),
                flags = Flags.fromJson(d.optJSONObject("flags")),
            )
        }
    }

    // ---- events (01 §2 "Події → стан") ----
    private fun onEvent(ev: CoreEvent) {
        if (ev.seq > 0) {
            val last = lastSeq
            if (last != null && ev.seq != last + 1) resync()
            lastSeq = ev.seq
        }
        val d = ev.data
        when (ev.name) {
            "library.changed" -> { _state.update { it.copy(libraryRev = it.libraryRev + 1) }; refreshStats() }
            "collection.changed" -> refreshCollections()
            "history.changed" -> _state.update { it.copy(historyRev = it.historyRev + 1) }
            "settings.changed" -> _state.update { s -> s.copy(settings = s.settings.withValues(SettingsState.valuesFromJson(d.optJSONObject("values")))) }
            "system.warning" -> {
                val code = d.optString("code")
                val active = d.optBoolean("active", true)
                _state.update { it.copy(warnings = if (active) it.warnings + code else it.warnings - code) }
            }
            "perm.changed" -> _state.update { s ->
                s.copy(perms = s.perms.copy(
                    recordAudio = d.optBoolean("record_audio", s.perms.recordAudio),
                    notifications = d.optBoolean("notifications", s.perms.notifications),
                ))
            }
            "listen.match" -> _state.update { it.copy(lastMatch = Match.fromJson(d)) }
            "queue.item" -> _queueItems.tryEmit(QueueItemEvent.fromJson(d))
            "queue.finished" -> _messages.tryEmit(UiMsg.CompileFinished(d.optInt("done"), d.optInt("failed")))
            "app.navigate" -> _navigate.tryEmit(d.optString("screen"))
        }
    }

    private fun refreshStats() {
        statsJob?.cancel()
        statsJob = scope.launch {
            delay(refreshDebounceMs)
            val r = api.call("library.stats")
            if (r is CoreResult.Ok) _state.update {
                val st = LibraryStats.fromJson(r.data)
                it.copy(stats = st, allTracks = CollectionCounts(st.total, st.compiled))
            }
        }
    }

    private fun refreshCollections() {
        collectionsJob?.cancel()
        collectionsJob = scope.launch {
            delay(refreshDebounceMs)
            val r = api.call("collection.list")
            if (r is CoreResult.Ok) _state.update {
                it.copy(
                    collections = r.data.optJSONArray("collections").objects().map(CollectionRow::fromJson),
                    allTracks = if (r.data.has("all")) CollectionCounts.fromJson(r.data.optJSONObject("all")) else it.allTracks,
                )
            }
        }
    }
}
