package com.audioid.app.ui.screens.compile

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.audioid.app.api.CoreResult
import com.audioid.app.ui.model.InfoKind
import com.audioid.app.ui.model.Selection
import com.audioid.app.ui.model.TrackRow
import com.audioid.app.ui.model.jsonOf
import com.audioid.app.ui.model.objects
import com.audioid.app.ui.store.AppStore
import com.audioid.app.ui.store.PageCache
import com.audioid.app.ui.store.PageResult
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import org.json.JSONArray

/** Tabs (01 §6.3) and the `library.list` filter / sort each one uses. */
enum class CompileTab(val statuses: List<String>, val sortKey: String, val asc: Boolean) {
    Queued(listOf("queued", "compiling"), "added_at", true),
    Failed(listOf("failed"), "name", true),
    Compiled(listOf("compiled"), "compiled_at", false),
}

data class CompileUiState(
    val tab: CompileTab = CompileTab.Queued,
    /** Selection (only on the Queued tab). */
    val selection: Set<Long>? = null,
    val busy: Set<String> = emptySet(),
)

class CompileViewModel(private val store: AppStore) : ViewModel() {
    private val _ui = MutableStateFlow(CompileUiState())
    val ui: StateFlow<CompileUiState> = _ui.asStateFlow()

    val cache = PageCache<TrackRow>(viewModelScope, { it.id }, startActive = false) { offset, limit ->
        val t = _ui.value.tab
        val args = jsonOf(
            "statuses" to JSONArray(t.statuses),
            "sort" to jsonOf("key" to t.sortKey, "dir" to if (t.asc) "asc" else "desc"),
            "offset" to offset, "limit" to limit,
        )
        when (val r = store.call("library.list", args, report = false)) {
            is CoreResult.Ok -> PageResult(r.data.optInt("total"), r.data.optJSONArray("rows").objects().map(TrackRow::fromJson))
            is CoreResult.Err -> null
        }
    }

    init {
        cache.invalidate()
        viewModelScope.launch { store.state.map { it.libraryRev }.distinctUntilChanged().drop(1).collect { cache.markStale() } }
        viewModelScope.launch {
            store.queueItems.collect { ev ->
                cache.updateRow(ev.id) { it.copy(status = ev.status, errorCode = ev.errorCode ?: it.errorCode) }
                cache.markStale()
            }
        }
    }

    fun selectTab(t: CompileTab) {
        if (t == _ui.value.tab) return
        _ui.update { it.copy(tab = t, selection = null) }
        cache.invalidate()
    }

    // ---- selection ----
    fun enterSelection(id: Long) { if (_ui.value.tab == CompileTab.Queued && _ui.value.selection == null) _ui.update { it.copy(selection = setOf(id)) } }
    fun toggle(id: Long) = _ui.update { u -> u.copy(selection = u.selection?.let { s -> (if (id in s) s - id else s + id).ifEmpty { null } }) }
    fun clearSelection() = _ui.update { it.copy(selection = null) }
    /** Back press: leaves selection mode. */
    fun back(): Boolean = if (_ui.value.selection != null) { clearSelection(); true } else false

    // ---- queue commands ----
    private fun run(key: String, block: suspend () -> Unit) {
        if (key in _ui.value.busy) return
        _ui.update { it.copy(busy = it.busy + key) }
        viewModelScope.launch { try { block() } finally { _ui.update { it.copy(busy = it.busy - key) } } }
    }

    fun start() = run("start") { store.call("queue.start") }
    fun pause() = run("pause") { store.call("queue.pause") }
    fun resume() = run("resume") { store.call("queue.resume") }
    fun cancel() = run("cancel") { store.call("queue.cancel") }
    fun retryFailed() = run("retry_failed") {
        val r = store.call("queue.retry_failed")
        if (r is CoreResult.Ok) { store.call("queue.start"); cache.markStale() }
    }

    /** "Повторити" on a failed row = `queue.add{ids:[id], force:true}` (+ start). */
    fun retry(id: Long) = run("retry_$id") {
        val r = store.call("queue.add", jsonOf("selection" to Selection.Ids(listOf(id)).toJson(), "force" to true))
        if (r is CoreResult.Ok) { store.call("queue.start"); cache.markStale() }
    }

    fun removeFromQueue() {
        val ids = _ui.value.selection ?: return
        run("remove") {
            val r = store.call("queue.remove", jsonOf("selection" to Selection.Ids(ids).toJson()))
            if (r is CoreResult.Ok) { store.info(InfoKind.REMOVED_FROM_QUEUE, r.data.optInt("removed")); clearSelection(); cache.markStale() }
        }
    }
}
