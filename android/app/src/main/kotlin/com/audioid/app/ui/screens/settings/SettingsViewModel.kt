package com.audioid.app.ui.screens.settings

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.audioid.app.api.CoreResult
import com.audioid.app.ui.model.InfoKind
import com.audioid.app.ui.model.PackExportResult
import com.audioid.app.ui.model.PackImportResult
import com.audioid.app.ui.model.Progress
import com.audioid.app.ui.model.SettingsState
import com.audioid.app.ui.model.jsonOf
import com.audioid.app.ui.store.AppStore
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import org.json.JSONObject

data class DiagInfo(val abi: String, val freeStorageBytes: Long, val batteryOptimized: Boolean)

data class SettingsUiState(
    val busy: Set<String> = emptySet(),
    val packProgress: Progress? = null,
    val packImport: PackImportResult? = null,
    val packExport: PackExportResult? = null,
    val diag: DiagInfo? = null,
) {
    fun isBusy(key: String) = key in busy
}

class SettingsViewModel(private val store: AppStore, private val debounceMs: Long = 300) : ViewModel() {
    private val _ui = MutableStateFlow(SettingsUiState())
    val ui: StateFlow<SettingsUiState> = _ui.asStateFlow()

    /** Values sent but not yet confirmed: shown immediately (slider drag), replaced by the core's clamped answer. */
    private val pending = MutableStateFlow<Map<String, Any?>>(emptyMap())
    private var patch = LinkedHashMap<String, Any?>()
    private var sendJob: Job? = null

    // Only the settings part of the app state matters here; other changes (library revision, queue) must not rebuild it.
    val settings: StateFlow<SettingsState> = combine(store.state.map { it.settings }.distinctUntilChanged(), pending) { s, p -> s.withValues(p) }
        .stateIn(viewModelScope, SharingStarted.Eagerly, SettingsState.EMPTY)

    init {
        viewModelScope.launch { store.latest("pack.progress").filterNotNull().collect { e -> _ui.update { it.copy(packProgress = Progress.fromJson(e.data)) } } }
        viewModelScope.launch { loadDiag() }
    }

    /** `settings.set{patch}` with a 300 ms debounce; the response replaces what is shown (01 §6.6). */
    fun set(key: String, value: Any) {
        pending.update { it + (key to value) }
        synchronized(patch) { patch[key] = value }
        sendJob?.cancel()
        sendJob = viewModelScope.launch {
            delay(debounceMs)
            val body = synchronized(patch) { LinkedHashMap(patch).also { patch.clear() } }
            val args = JSONObject().put("patch", JSONObject(body))
            when (val r = store.call("settings.set", args)) {
                is CoreResult.Ok -> store.applySettingsValues(SettingsState.valuesFromJson(r.data.optJSONObject("values")))
                is CoreResult.Err -> Unit
            }
            pending.update { it - body.keys }
        }
    }

    private fun run(key: String, block: suspend () -> Unit) {
        if (key in _ui.value.busy) return
        _ui.update { it.copy(busy = it.busy + key) }
        viewModelScope.launch { try { block() } finally { _ui.update { it.copy(busy = it.busy - key) } } }
    }

    private suspend fun loadDiag() {
        val r = store.call("diag.info", report = false)
        if (r is CoreResult.Ok) _ui.update {
            it.copy(diag = DiagInfo(r.data.optString("abi"), r.data.optLong("free_storage_bytes"), r.data.optBoolean("battery_optimized")))
        }
    }

    // ---- backup ----
    fun createBackup() = run("backup_export") {
        val r = store.call("backup.export")
        if (r is CoreResult.Ok) store.info(InfoKind.BACKUP_DONE, r.data.optInt("tracks"))
    }

    /** `backup.import` replaces all data; allowed only in idle (the UI warns first). */
    fun restoreBackup() = run("backup_import") {
        val r = store.call("backup.import")
        if (r is CoreResult.Ok) store.info(InfoKind.BACKUP_RESTORED, r.data.optInt("tracks"), r.data.optInt("sources_missing"))
    }

    // ---- packs ----
    fun importPack() = run("pack_import") {
        val r = store.call("pack.import")
        if (r is CoreResult.Ok) _ui.update { it.copy(packImport = PackImportResult.fromJson(r.data)) }
    }

    fun exportAllCompiled() = run("pack_export") {
        val r = store.call("pack.export", jsonOf("suggested_name" to "audioid-library"))
        if (r is CoreResult.Ok) _ui.update { it.copy(packExport = PackExportResult.fromJson(r.data)) }
    }

    fun dismissPackImport() = _ui.update { it.copy(packImport = null) }
    fun dismissPackExport() = _ui.update { it.copy(packExport = null) }

    // ---- diagnostics ----
    fun exportLogs() = run("logs") { if (store.call("diag.export_logs") is CoreResult.Ok) store.info(InfoKind.LOGS_EXPORTED) }
    fun rebuildIndex() = run("rebuild") { if (store.call("index.rebuild") is CoreResult.Ok) store.info(InfoKind.INDEX_REBUILT) }
    fun scanDuplicates() = run("dups") {
        val r = store.call("library.scan_duplicates")
        if (r is CoreResult.Ok) store.info(InfoKind.DUPLICATES_FOUND, r.data.optInt("groups"))
    }

    fun openSystemSettings(target: String) { viewModelScope.launch { store.openSystemSettings(target) } }
}
