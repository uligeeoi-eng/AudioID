package com.audioid.app.ui.screens.library

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.audioid.app.api.CoreResult
import com.audioid.app.ui.model.InfoKind
import com.audioid.app.ui.model.PackExportResult
import com.audioid.app.ui.model.PackImportResult
import com.audioid.app.ui.model.PickResult
import com.audioid.app.ui.model.Progress
import com.audioid.app.ui.model.Selection
import com.audioid.app.ui.model.SelectionState
import com.audioid.app.ui.model.TrackDetail
import com.audioid.app.ui.model.UiError
import com.audioid.app.ui.model.TrackRow
import com.audioid.app.ui.model.TrackStatus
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
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import org.json.JSONObject

/** Filter chips (01 §6.2) mapped to `library.list` arguments. */
enum class LibFilter(val statuses: List<String>?, val dupOnly: Boolean) {
    All(null, false), New(listOf("new"), false), Queued(listOf("queued", "compiling"), false),
    Compiled(listOf("compiled"), false), Failed(listOf("failed"), false), Outdated(listOf("outdated"), false), Dups(null, true),
}

enum class SortKey(val wire: String) {
    Name("name"), Duration("duration"), Size("size"), Status("status"), CompiledAt("compiled_at"), AddedAt("added_at"),
}

data class SortSpec(val key: SortKey = SortKey.Name, val asc: Boolean = true)

/** What the Library area shows: the list of libraries (Root), "Усі пісні" (All) or one library (Named). */
sealed interface LibView {
    data object Root : LibView
    data object All : LibView
    data class Named(val id: Long) : LibView
}

data class LibraryUiState(
    val view: LibView = LibView.Root,
    val query: String = "",
    val filter: LibFilter = LibFilter.All,
    val sort: SortSpec = SortSpec(),
    val selection: SelectionState? = null,
    val collectionSelection: Set<Long>? = null,
    /** "Додати наявні пісні": All view in selection mode with the target library to add to. */
    val addTargetId: Long? = null,
    val busy: Set<String> = emptySet(),
    val importProgress: Progress? = null,
    val packProgress: Progress? = null,
    val pickResult: PickResult? = null,
    val packImport: PackImportResult? = null,
    /** true when the import created a NEW library (no target was given). */
    val packImportCreated: Boolean = false,
    val packExport: PackExportResult? = null,
    val detail: TrackDetail? = null,
) {
    /** List of libraries (no search active). */
    val isRoot: Boolean get() = view == LibView.Root && query.isEmpty()
    val collectionId: Long? get() = (view as? LibView.Named)?.id
    fun isBusy(key: String) = key in busy
}

class LibraryViewModel(private val store: AppStore) : ViewModel() {
    private val _ui = MutableStateFlow(LibraryUiState())
    val ui: StateFlow<LibraryUiState> = _ui.asStateFlow()

    val cache = PageCache<TrackRow>(viewModelScope, { it.id }) { offset, limit -> loadPage(offset, limit) }

    private var queryJob: Job? = null

    init {
        viewModelScope.launch { store.state.map { it.libraryRev }.distinctUntilChanged().drop(1).collect { cache.markStale() } }
        viewModelScope.launch {
            store.queueItems.collect { ev ->
                cache.updateRow(ev.id) { it.copy(status = ev.status, errorCode = ev.errorCode ?: it.errorCode, durationMs = ev.durationMs ?: it.durationMs) }
            }
        }
        viewModelScope.launch { store.latest("import.progress").filterNotNull().collect { e -> _ui.update { it.copy(importProgress = Progress.fromJson(e.data)) } } }
        viewModelScope.launch { store.latest("pack.progress").filterNotNull().collect { e -> _ui.update { it.copy(packProgress = Progress.fromJson(e.data)) } } }
    }

    // ---------------- list loading ----------------
    private suspend fun loadPage(offset: Int, limit: Int): PageResult<TrackRow>? {
        val u = _ui.value
        if (u.isRoot) return PageResult(0, emptyList())
        val args = jsonOf(
            "sort" to jsonOf("key" to u.sort.key.wire, "dir" to if (u.sort.asc) "asc" else "desc"),
            "offset" to offset, "limit" to limit,
        )
        if (u.query.isNotBlank()) args.put("q", u.query.trim())
        u.filter.statuses?.let { args.put("statuses", org.json.JSONArray(it)) }
        if (u.filter.dupOnly) args.put("dup_only", true)
        u.collectionId?.let { args.put("collection_id", it) }
        return when (val r = store.call("library.list", args, report = false)) {
            is CoreResult.Ok -> PageResult(r.data.optInt("total"), r.data.optJSONArray("rows").objects().map(TrackRow::fromJson))
            is CoreResult.Err -> null
        }
    }

    private fun reload() { cache.invalidate() }

    private fun changeView(f: (LibraryUiState) -> LibraryUiState) {
        _ui.update { f(it).copy(selection = null) }
        reload()
    }

    // ---------------- navigation inside Library ----------------
    fun openAll() = changeView { it.copy(view = LibView.All, query = "", filter = LibFilter.All, addTargetId = null) }
    fun openCollection(id: Long) = changeView { it.copy(view = LibView.Named(id), query = "", filter = LibFilter.All, addTargetId = null) }

    /** History -> Library: "Усі пісні" with `q` = song name. */
    fun showAllWithQuery(q: String) = changeView { it.copy(view = LibView.All, query = q, filter = LibFilter.All, addTargetId = null, collectionSelection = null) }

    /** Returns true when the press was consumed (selection cleared or list closed). */
    fun back(): Boolean {
        val u = _ui.value
        return when {
            u.selection != null -> { _ui.update { it.copy(selection = null) }; true }
            u.collectionSelection != null -> { _ui.update { it.copy(collectionSelection = null) }; true }
            !u.isRoot -> { _ui.update { it.copy(view = LibView.Root, query = "", filter = LibFilter.All, addTargetId = null, selection = null) }; reload(); true }
            else -> false
        }
    }

    /** Tab re-selected while already in Library: back to the list of libraries. */
    fun toRoot() { if (!_ui.value.isRoot || _ui.value.collectionSelection != null) { _ui.update { it.copy(view = LibView.Root, query = "", filter = LibFilter.All, addTargetId = null, selection = null, collectionSelection = null) }; reload() } }

    fun setQuery(q: String) {
        val wasRoot = _ui.value.isRoot
        _ui.update { it.copy(query = q, selection = null) }
        queryJob?.cancel()
        queryJob = viewModelScope.launch { if (!wasRoot || q.isNotEmpty()) delay(250); reload() }
    }

    fun setFilter(f: LibFilter) = changeView { it.copy(filter = f) }

    /** Same key toggles direction. */
    fun setSort(key: SortKey) = changeView { it.copy(sort = if (it.sort.key == key) it.sort.copy(asc = !it.sort.asc) else SortSpec(key, true)) }

    // ---------------- selection ----------------
    fun enterSelection(id: Long) { if (_ui.value.selection == null) _ui.update { it.copy(selection = SelectionState.Ids(setOf(id))) } }
    fun toggle(id: Long) = _ui.update { u -> u.copy(selection = u.selection?.toggle(id) ?: if (u.addTargetId != null) SelectionState.Ids(setOf(id)) else null) }
    fun toggleAll() = _ui.update { it.copy(selection = it.selection?.toggleAll(cache.total.value) ?: SelectionState.AllMatching(emptySet())) }
    fun clearSelection() = _ui.update { it.copy(selection = null) }
    fun selectedCount(): Int = _ui.value.selection?.count(cache.total.value) ?: 0

    fun enterCollectionSelection(id: Long) { if (_ui.value.collectionSelection == null) _ui.update { it.copy(collectionSelection = setOf(id)) } }
    fun toggleCollection(id: Long) = _ui.update { u -> u.copy(collectionSelection = u.collectionSelection?.let { s -> (if (id in s) s - id else s + id).ifEmpty { null } }) }
    fun selectAllCollections() = _ui.update { u ->
        val all = store.state.value.collections.map { it.id }.toSet()
        u.copy(collectionSelection = if (u.collectionSelection == all) null else all)
    }
    fun clearCollectionSelection() = _ui.update { it.copy(collectionSelection = null) }

    private fun wire(sel: SelectionState): Selection {
        val u = _ui.value
        return sel.toWire(u.query.trim().ifEmpty { null }, u.filter.statuses, u.filter.dupOnly, u.collectionId)
    }

    // ---------------- busy helper ----------------
    private fun launchBusy(key: String, block: suspend () -> Unit) {
        if (key in _ui.value.busy) return
        _ui.update { it.copy(busy = it.busy + key) }
        viewModelScope.launch {
            try { block() } finally { _ui.update { it.copy(busy = it.busy - key) } }
        }
    }

    private fun after() { _ui.update { it.copy(selection = null) }; cache.markStale() }

    // ---------------- batch actions (selection mode) ----------------
    fun compile(force: Boolean = false) {
        val sel = _ui.value.selection ?: return
        launchBusy(if (force) "recompile" else "compile") {
            val args = jsonOf("selection" to wire(sel).toJson())
            if (force) args.put("force", true)
            val r = store.call("queue.add", args)
            if (r is CoreResult.Ok) {
                store.info(InfoKind.QUEUED, r.data.optInt("queued"), r.data.optInt("skipped"))
                store.call("queue.start")
                after()
            }
        }
    }

    fun addToCollection(targetId: Long) {
        val sel = _ui.value.selection ?: return
        launchBusy("add_to_collection") {
            val r = store.call("collection.add_tracks", jsonOf("id" to targetId, "selection" to wire(sel).toJson()))
            if (r is CoreResult.Ok) { store.info(InfoKind.ADDED_TO_LIBRARY, r.data.optInt("added"), r.data.optInt("already_members")); after(); _ui.update { it.copy(addTargetId = null) } }
        }
    }

    /** "Додати до бібліотеки… → ＋ Нова бібліотека…". Returns an error code for inline display, or null on success. */
    suspend fun addToNewCollection(name: String): UiError? {
        val sel = _ui.value.selection ?: return null
        val c = store.call("collection.create", jsonOf("name" to name), report = false)
        if (c is CoreResult.Err) return UiError(c.code, c.details.optString("reason").ifEmpty { null })
        val id = (c as CoreResult.Ok).data.optJSONObject("collection")?.optLong("id") ?: return null
        val r = store.call("collection.add_tracks", jsonOf("id" to id, "selection" to wire(sel).toJson()))
        if (r is CoreResult.Ok) { store.info(InfoKind.ADDED_TO_LIBRARY, r.data.optInt("added"), r.data.optInt("already_members")); after() }
        return null
    }

    /** Only inside a named library: songs stay on the device. */
    fun removeFromCollection() {
        val sel = _ui.value.selection ?: return
        val id = _ui.value.collectionId ?: return
        launchBusy("remove_from_collection") {
            val r = store.call("collection.remove_tracks", jsonOf("id" to id, "selection" to wire(sel).toJson()))
            if (r is CoreResult.Ok) { store.info(InfoKind.REMOVED_FROM_LIBRARY, r.data.optInt("removed")); after() }
        }
    }

    fun removeFromDevice() {
        val sel = _ui.value.selection ?: return
        launchBusy("remove_from_device") {
            val r = store.call("library.remove", jsonOf("selection" to wire(sel).toJson()))
            if (r is CoreResult.Ok) { store.info(InfoKind.DEVICE_REMOVED, r.data.optInt("removed")); after() }
        }
    }

    fun exportSelection() {
        val sel = _ui.value.selection ?: return
        launchBusy("pack_export") {
            val r = store.call("pack.export", jsonOf("selection" to wire(sel).toJson()))
            if (r is CoreResult.Ok) { _ui.update { it.copy(packExport = PackExportResult.fromJson(r.data), selection = null) } }
        }
    }

    // ---------------- libraries (collections) ----------------
    /** Result of `collection.create`: the new id, or an error code for inline display (`E_NAME_EXISTS`, `E_STATE`). */
    data class CreateResult(val id: Long?, val error: UiError?)

    suspend fun createCollection(name: String): CreateResult =
        when (val r = store.call("collection.create", jsonOf("name" to name), report = false)) {
            is CoreResult.Err -> CreateResult(null, UiError(r.code, r.details.optString("reason").ifEmpty { null }))
            is CoreResult.Ok -> CreateResult(r.data.optJSONObject("collection")?.optLong("id"), null)
        }

    suspend fun renameCollection(id: Long, name: String): UiError? =
        (store.call("collection.rename", jsonOf("id" to id, "name" to name), report = false) as? CoreResult.Err)?.let { UiError(it.code, it.details.optString("reason").ifEmpty { null }) }

    fun deleteCollection(id: Long, withTracks: Boolean) {
        launchBusy("delete_collection") {
            val r = store.call("collection.delete", jsonOf("id" to id, "mode" to if (withTracks) "with_tracks" else "collection_only"))
            if (r is CoreResult.Ok) {
                store.info(InfoKind.LIBRARY_DELETED, r.data.optInt("deleted_tracks"))
                if (_ui.value.collectionId == id) toRoot()
                _ui.update { it.copy(collectionSelection = null) }
            }
        }
    }

    fun exportCollection(id: Long, name: String) {
        launchBusy("pack_export") {
            val r = store.call("pack.export", jsonOf("collection_id" to id, "suggested_name" to name))
            if (r is CoreResult.Ok) _ui.update { it.copy(packExport = PackExportResult.fromJson(r.data), collectionSelection = null) }
        }
    }

    fun exportAllCompiled() {
        launchBusy("pack_export") {
            val r = store.call("pack.export", jsonOf("suggested_name" to "audioid-library"))
            if (r is CoreResult.Ok) _ui.update { it.copy(packExport = PackExportResult.fromJson(r.data)) }
        }
    }

    /** Without [collectionId] a NEW library is created (00 §7.5). */
    fun importPack(collectionId: Long? = null) {
        launchBusy("pack_import") {
            val r = store.call("pack.import", jsonOf("collection_id" to collectionId))
            if (r is CoreResult.Ok) _ui.update { it.copy(packImport = PackImportResult.fromJson(r.data), packImportCreated = collectionId == null, collectionSelection = null) }
        }
    }

    // ---------------- adding songs ----------------
    /**
     * [mode] = "files" | "folder" (00 §8.3 `library.pick`). Inside a named library [collectionId] defaults to it; in "Усі пісні" none is passed.
     * New songs get status `new`; compilation is started by the user ("Компілювати" in selection mode, or [compileNew]).
     */
    fun pick(mode: String, collectionId: Long? = _ui.value.collectionId) {
        launchBusy("pick") {
            _ui.update { it.copy(importProgress = null) }
            val r = store.call("library.pick", jsonOf("mode" to mode, "collection_id" to collectionId))
            if (r is CoreResult.Ok) { _ui.update { it.copy(pickResult = PickResult.fromJson(r.data)) }; cache.markStale() }
        }
    }

    /** Result sheet action "Скомпілювати додані": `queue.add{all_matching{statuses:["new"]}}` + `queue.start`. */
    fun compileNew() {
        launchBusy("compile_new") {
            val q = store.call("queue.add", jsonOf("selection" to Selection.AllMatching(statuses = listOf("new")).toJson()))
            if (q is CoreResult.Ok) {
                store.info(InfoKind.QUEUED, q.data.optInt("queued"), q.data.optInt("skipped"))
                if (q.data.optInt("queued") > 0) store.call("queue.start")
            }
        }
    }

    // ---------------- diagnostics inside Library menu ----------------
    fun scanSources() = launchBusy("scan_sources") {
        val r = store.call("library.scan_sources")
        if (r is CoreResult.Ok) store.info(InfoKind.SOURCES_SCANNED, r.data.optInt("checked"), r.data.optInt("missing"), r.data.optInt("changed"))
    }

    fun scanDuplicates() = launchBusy("scan_duplicates") {
        val r = store.call("library.scan_duplicates")
        if (r is CoreResult.Ok) store.info(InfoKind.DUPLICATES_FOUND, r.data.optInt("groups"))
    }

    fun showDetail(id: Long) = launchBusy("detail") {
        val r = store.call("library.get", jsonOf("id" to id))
        if (r is CoreResult.Ok) _ui.update { it.copy(detail = TrackDetail.fromJson(r.data)) }
    }

    fun openBattery() { viewModelScope.launch { store.openSystemSettings("battery") } }
    fun openNotifications() { viewModelScope.launch { store.openSystemSettings("notifications") } }

    // ---------------- dismissals ----------------
    fun dismissPickResult() = _ui.update { it.copy(pickResult = null) }
    fun dismissPackImport() = _ui.update { it.copy(packImport = null) }
    fun dismissPackExport() = _ui.update { it.copy(packExport = null) }
    fun dismissDetail() = _ui.update { it.copy(detail = null) }

    /** "Додати наявні пісні" in an empty named library. */
    fun startAddExisting(collectionId: Long) = changeView { it.copy(view = LibView.All, query = "", filter = LibFilter.All, addTargetId = collectionId) }

    fun canCompile(row: TrackRow) = row.status == TrackStatus.New || row.status == TrackStatus.Failed || row.status == TrackStatus.Outdated
}
