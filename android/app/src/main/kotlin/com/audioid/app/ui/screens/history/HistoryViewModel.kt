package com.audioid.app.ui.screens.history

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.audioid.app.api.CoreResult
import com.audioid.app.ui.model.HistoryRow
import com.audioid.app.ui.model.jsonArrayOf
import com.audioid.app.ui.model.jsonOf
import com.audioid.app.ui.model.objects
import com.audioid.app.ui.store.AppStore
import com.audioid.app.ui.store.PageCache
import com.audioid.app.ui.store.PageResult
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.drop
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

data class HistoryUiState(val query: String = "", val selection: Set<Long>? = null, val busy: Boolean = false)

class HistoryViewModel(private val store: AppStore) : ViewModel() {
    private val _ui = MutableStateFlow(HistoryUiState())
    val ui: StateFlow<HistoryUiState> = _ui.asStateFlow()

    val cache = PageCache<HistoryRow>(viewModelScope, { it.id }, startActive = false) { offset, limit ->
        val q = _ui.value.query.trim()
        val args = jsonOf("offset" to offset, "limit" to limit)
        if (q.isNotEmpty()) args.put("q", q)
        when (val r = store.call("history.list", args, report = false)) {
            is CoreResult.Ok -> PageResult(r.data.optInt("total"), r.data.optJSONArray("rows").objects().map(HistoryRow::fromJson))
            is CoreResult.Err -> null
        }
    }

    private var queryJob: Job? = null

    init {
        cache.invalidate()
        viewModelScope.launch { store.state.map { it.historyRev }.distinctUntilChanged().drop(1).collect { cache.markStale() } }
    }

    fun setQuery(q: String) {
        _ui.update { it.copy(query = q, selection = null) }
        queryJob?.cancel()
        queryJob = viewModelScope.launch { delay(250); cache.invalidate() }
    }

    fun enterSelection(id: Long) { if (_ui.value.selection == null) _ui.update { it.copy(selection = setOf(id)) } }
    fun toggle(id: Long) = _ui.update { u -> u.copy(selection = u.selection?.let { s -> (if (id in s) s - id else s + id).ifEmpty { null } }) }
    fun clearSelection() = _ui.update { it.copy(selection = null) }
    fun back(): Boolean = if (_ui.value.selection != null) { clearSelection(); true } else false

    fun deleteSelected() {
        val ids = _ui.value.selection ?: return
        viewModelScope.launch {
            _ui.update { it.copy(busy = true) }
            val r = store.call("history.delete", jsonOf("ids" to jsonArrayOf(ids)))
            _ui.update { it.copy(busy = false) }
            if (r is CoreResult.Ok) { clearSelection(); cache.markStale() }
        }
    }

    fun clearAll() {
        viewModelScope.launch {
            _ui.update { it.copy(busy = true) }
            val r = store.call("history.clear")
            _ui.update { it.copy(busy = false) }
            if (r is CoreResult.Ok) { clearSelection(); cache.invalidate() }
        }
    }
}
