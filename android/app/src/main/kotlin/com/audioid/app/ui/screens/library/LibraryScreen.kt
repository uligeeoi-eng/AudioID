package com.audioid.app.ui.screens.library

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Icon
import androidx.compose.material3.RadioButton
import androidx.compose.material3.RadioButtonDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.audioid.app.R
import com.audioid.app.ui.components.AudioButton
import com.audioid.app.ui.components.AudioField
import com.audioid.app.ui.components.Banner
import com.audioid.app.ui.components.Bar
import com.audioid.app.ui.components.BtnKind
import com.audioid.app.ui.components.CheckCircle
import com.audioid.app.ui.components.Chip
import com.audioid.app.ui.components.ConfirmDialog
import com.audioid.app.ui.components.FilterChip
import com.audioid.app.ui.components.Header
import com.audioid.app.ui.components.HeaderTitle
import com.audioid.app.ui.components.Ic
import com.audioid.app.ui.components.IconBtn
import com.audioid.app.ui.components.InfoSheet
import com.audioid.app.ui.components.ListRow
import com.audioid.app.ui.components.MenuAction
import com.audioid.app.ui.components.MenuSheet
import com.audioid.app.ui.components.Mut
import com.audioid.app.ui.components.NameDialog
import com.audioid.app.ui.components.PagedLazyList
import com.audioid.app.ui.components.SelectionHeader
import com.audioid.app.ui.components.StatusChip
import com.audioid.app.ui.components.TextBtn
import com.audioid.app.ui.components.Tile
import com.audioid.app.ui.components.Tone
import com.audioid.app.ui.components.Txt
import com.audioid.app.ui.components.groupShape
import com.audioid.app.ui.components.rememberTexts
import com.audioid.app.ui.format.Formatters
import com.audioid.app.ui.i18n.Texts
import com.audioid.app.ui.model.CollectionRow
import com.audioid.app.ui.model.TrackDetail
import com.audioid.app.ui.model.TrackRow
import com.audioid.app.ui.model.TrackStatus
import com.audioid.app.ui.model.UiError
import com.audioid.app.ui.nav.Route
import com.audioid.app.ui.screens.AppBanners
import com.audioid.app.ui.screens.BannerActions
import com.audioid.app.ui.screens.PackExportSheet
import com.audioid.app.ui.screens.PackImportSheet
import com.audioid.app.ui.screens.PickResultSheet
import com.audioid.app.ui.store.AppStore
import com.audioid.app.ui.theme.Ui

/** The open sheet / dialog of the Library area; encoded to a string so it survives rotation (`rememberSaveable`). */
internal sealed class LibUi {
    data class AddMenu(val root: Boolean) : LibUi()
    data object SortMenu : LibUi()
    data object AddToLibrary : LibUi()
    data class SongActions(val id: Long, val name: String, val status: String) : LibUi()
    data object SelectionMenu : LibUi()
    data object CollectionMenu : LibUi()
    /** purpose: create | addSel */
    data class NewLibrary(val purpose: String) : LibUi()
    data class RenameLibrary(val id: Long, val name: String) : LibUi()
    data class DeleteLibrary(val id: Long) : LibUi()
    data object ConfirmDeleteSelectedLibraries : LibUi()
    data object ConfirmDeleteDevice : LibUi()
    data object ConfirmRemoveFromLibrary : LibUi()

    fun enc(): String {
        fun e(s: String) = s.replace("%", "%25").replace("|", "%7C")
        return when (this) {
            is AddMenu -> "add|$root"; SortMenu -> "sort"; AddToLibrary -> "addlib"
            is SongActions -> "song|$id|${e(name)}|$status"; SelectionMenu -> "selmenu"; CollectionMenu -> "collmenu"
            is NewLibrary -> "new|${e(purpose)}"; is RenameLibrary -> "rename|$id|${e(name)}"; is DeleteLibrary -> "dellib|$id"
            ConfirmDeleteSelectedLibraries -> "cdelsel"; ConfirmDeleteDevice -> "cdeldev"; ConfirmRemoveFromLibrary -> "crem"
        }
    }

    companion object {
        fun dec(s: String): LibUi? {
            val p = s.split('|')
            fun d(x: String) = x.replace("%7C", "|").replace("%25", "%")
            return when (p[0]) {
                "add" -> AddMenu(p[1].toBoolean()); "sort" -> SortMenu; "addlib" -> AddToLibrary
                "song" -> SongActions(p[1].toLong(), d(p[2]), p[3]); "selmenu" -> SelectionMenu; "collmenu" -> CollectionMenu
                "new" -> NewLibrary(d(p[1])); "rename" -> RenameLibrary(p[1].toLong(), d(p[2])); "dellib" -> DeleteLibrary(p[1].toLong())
                "cdelsel" -> ConfirmDeleteSelectedLibraries; "cdeldev" -> ConfirmDeleteDevice; "crem" -> ConfirmRemoveFromLibrary
                else -> null
            }
        }
    }
}

private val LibUiSaver = Saver<LibUi?, String>(save = { it?.enc() ?: "" }, restore = { if (it.isEmpty()) null else LibUi.dec(it) })

/**
 * First bottom-bar slot (01 §6.2). Root = list of libraries ("Усі пісні" first; plays the role of the spec's library switcher);
 * inside = songs of a library / all / search. The search field keeps its position in the tree in both modes, so typing never
 * loses focus on a mode flip.
 */
@Composable
fun LibraryScreen(store: AppStore, vm: LibraryViewModel, onOpenCompile: () -> Unit) {
    val state by store.state.collectAsStateWithLifecycle()
    val ui by vm.ui.collectAsStateWithLifecycle()
    val total by vm.cache.total.collectAsStateWithLifecycle()
    val t = rememberTexts()
    var sheet by rememberSaveable(stateSaver = LibUiSaver) { mutableStateOf<LibUi?>(null) }
    val root = ui.isRoot
    val sel = ui.selection
    val collSel = ui.collectionSelection
    val named = ui.collectionId?.let { id -> state.collections.firstOrNull { it.id == id } }
    val selCount = sel?.count(total) ?: 0
    val addTarget = ui.addTargetId?.let { id -> state.collections.firstOrNull { it.id == id } }

    Column(Modifier.fillMaxSize()) {
        // ---------- header ----------
        when {
            sel != null -> SelectionHeader(selCount, selCount >= total && total > 0, vm::clearSelection, vm::toggleAll, total) {
                IconBtn(Ic.Dots, stringResource(R.string.cd_actions)) { sheet = LibUi.SelectionMenu }
            }
            collSel != null -> SelectionHeader(collSel.size, collSel.size == state.collections.size, vm::clearCollectionSelection, vm::selectAllCollections) {
                IconBtn(Ic.Dots, stringResource(R.string.cd_actions)) { sheet = LibUi.CollectionMenu }
            }
            else -> Header {
                if (!root) IconBtn(Ic.Back, stringResource(R.string.cd_back)) { vm.back() }
                HeaderTitle(
                    when {
                        root -> stringResource(R.string.library_title)
                        ui.view == LibView.Root -> stringResource(R.string.library_search_title)
                        ui.view == LibView.All -> stringResource(R.string.library_all_songs)
                        else -> named?.name.orEmpty()
                    },
                    Modifier.weight(1f),
                )
                IconBtn(Ic.Download, stringResource(R.string.cd_compile), badge = state.queue.remaining, onClick = onOpenCompile)
                IconBtn(Ic.Plus, stringResource(R.string.cd_add)) { sheet = LibUi.AddMenu(root) }
            }
        }
        if (sel == null && collSel == null) {
            // "128 пісень · 120 готово" (01 §6.2)
            val line = when {
                root || ui.view == LibView.All && ui.query.isEmpty() && ui.filter == LibFilter.All ->
                    stringResource(R.string.library_counts, t.songs(state.allTracks.trackCount), state.allTracks.compiledCount)
                named != null && ui.query.isEmpty() && ui.filter == LibFilter.All ->
                    stringResource(R.string.library_counts, t.songs(named.trackCount), named.compiledCount)
                else -> t.songs(total)
            }
            Mut(line, Modifier.padding(start = 22.dp, bottom = 12.dp))
        }

        Column(Modifier.padding(horizontal = 20.dp)) {
            if (root && sel == null && collSel == null) {
                AppBanners(state, Route.Library, BannerActions(resumeQueue = store::startQueue, recompile = store::recompileOutdated, openBattery = { vm.openBattery() }, openNotifications = { vm.openNotifications() }))
            }
            if (addTarget != null) {
                Banner(stringResource(R.string.add_existing_banner, addTarget.name), if (sel != null) stringResource(R.string.add_to_named, addTarget.name) else null) { vm.addToCollection(addTarget.id) }
                Box(Modifier.padding(bottom = 12.dp))
            }
            if (ui.isBusy("pick")) {
                val p = ui.importProgress
                ProgressLine(
                    stringResource(when (p?.phase) {
                        "staging" -> R.string.phase_staging; "adding" -> R.string.phase_adding; "probing" -> R.string.phase_probing
                        else -> R.string.phase_scanning
                    }),
                    p?.let { it.done.toFloat() / it.total.coerceAtLeast(1) } ?: 0f, p?.let { stringResource(R.string.progress_of, it.done, it.total) },
                )
            }
            if (ui.isBusy("pack_export") || ui.isBusy("pack_import")) {
                val p = ui.packProgress
                ProgressLine(
                    stringResource(if (p?.phase == "import") R.string.pack_phase_import else R.string.pack_phase_export),
                    p?.let { it.done.toFloat() / it.total.coerceAtLeast(1) } ?: 0f, p?.let { stringResource(R.string.progress_of, it.done, it.total) },
                )
            }

            Row(Modifier.padding(bottom = 10.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                AudioField(ui.query, vm::setQuery, stringResource(if (root) R.string.library_search_songs else R.string.library_search_by_name), Modifier.weight(1f))
                if (!root) IconBtn(Ic.Sort, stringResource(R.string.cd_sort)) { sheet = LibUi.SortMenu }
            }
            if (!root) {
                Row(Modifier.horizontalScroll(rememberScrollState()).padding(bottom = 10.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    LibFilter.values().forEach { f -> FilterChip(stringResource(filterLabel(f)), ui.filter == f) { vm.setFilter(f) } }
                }
            }
        }

        // ---------- content ----------
        if (root) {
            RootList(state.collections, state.allTracks.trackCount, state.allTracks.compiledCount, collSel, Modifier.weight(1f),
                onOpenAll = vm::openAll, onOpen = vm::openCollection, onToggle = vm::toggleCollection, onLong = vm::enterCollectionSelection, t = t)
        } else {
            PagedLazyList(
                cache = vm.cache, keyOf = { it.id }, modifier = Modifier.weight(1f), rowHeight = 64.dp,
                empty = {
                    EmptyState(
                        ui, named,
                        onFiles = { vm.pick("files") }, onFolder = { vm.pick("folder") },
                        onExisting = { named?.let { vm.startAddExisting(it.id) } }, onImport = { vm.importPack(named?.id) },
                    )
                },
            ) { index, row ->
                val on = sel?.contains(row.id) == true
                ListRow(
                    selected = on, shape = groupShape(index, total), divider = index < total - 1, rowIndex = index, stateText = t.status(row.status),
                    onClick = {
                        if (sel != null || ui.addTargetId != null) vm.toggle(row.id)
                        else sheet = LibUi.SongActions(row.id, row.name, row.status.wire)
                    },
                    onLongClick = { vm.enterSelection(row.id) },
                ) {
                    if (sel != null || ui.addTargetId != null) CheckCircle(on)
                    Tile(Ic.Note)
                    Column(Modifier.weight(1f)) {
                        Txt(row.name, size = 16.sp, weight = FontWeight.Medium, maxLines = 1)
                        Row(Modifier.padding(top = 2.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                            Mut(Formatters.duration(row.durationMs, row.durationExact) + " · " + Formatters.size(row.size))
                            StatusChip(row.status)
                            t.dupKind(row.dup.kind)?.let { kind -> Chip(kind, Tone.Warn, Modifier.clickable(role = Role.Button) { vm.showDetail(row.id) }) }
                        }
                    }
                    // right: a warning for a duplicate; a neutral mark when the source file is not on this device
                    // (normal for tracks imported from a pack: recognition still works); otherwise the compile date
                    when {
                        row.dup.kind != null -> Icon(Ic.Warn, stringResource(R.string.cd_duplicate), tint = Ui.c.wn, modifier = Modifier.size(22.dp))
                        !row.sourceOk -> Icon(Ic.FileOff, stringResource(R.string.cd_source_missing), tint = Ui.c.t2, modifier = Modifier.size(22.dp))
                        else -> row.compiledAtMs?.let { Mut(Formatters.date(it)) }
                    }
                }
            }
        }
    }

    // ---------- sheets and dialogs ----------
    val close = { sheet = null }
    when (val s = sheet) {
        null -> Unit
        is LibUi.AddMenu -> MenuSheet(
            if (named != null) stringResource(R.string.add_to_named_title, named.name) else "",
            buildList {
                add(MenuAction(stringResource(R.string.source_files), if (state.androidApi in 1..29) stringResource(R.string.source_files_old_android) else "") { vm.pick("files") })
                add(MenuAction(stringResource(R.string.source_folder), stringResource(if (state.androidApi >= 30) R.string.source_folder_new_android else R.string.source_folder_best)) { vm.pick("folder") })
                if (named != null) add(MenuAction(stringResource(R.string.action_add_existing)) { vm.startAddExisting(named.id) })
                add(MenuAction(stringResource(if (s.root) R.string.action_import_pack else R.string.action_import_pack_here), stringResource(if (s.root) R.string.import_pack_sub_new else R.string.import_pack_sub_here)) { vm.importPack(named?.id) })
                if (named != null) add(MenuAction(stringResource(R.string.action_export_library)) { vm.exportCollection(named.id, named.name) })
                if (s.root) add(MenuAction(stringResource(R.string.action_new_library), tone = Tone.Accent) { sheet = LibUi.NewLibrary("create") })
                add(MenuAction(stringResource(R.string.action_scan_sources)) { vm.scanSources() })
                add(MenuAction(stringResource(R.string.action_find_dups)) { vm.scanDuplicates() })
            }, close,
        )
        LibUi.SortMenu -> MenuSheet(
            stringResource(R.string.sort_title), SortKey.values().map { k ->
                MenuAction(stringResource(sortLabel(k)) + if (ui.sort.key == k) (if (ui.sort.asc) " ↑" else " ↓") else "") { vm.setSort(k) }
            }, close,
        )
        LibUi.AddToLibrary -> MenuSheet(
            stringResource(R.string.add_to_library_title, selCount), buildList {
                state.collections.filter { it.id != ui.collectionId }.forEach { c -> add(MenuAction(c.name, stringResource(R.string.library_counts, t.songs(c.trackCount), c.compiledCount)) { vm.addToCollection(c.id) }) }
                add(MenuAction(stringResource(R.string.action_new_library_dots), tone = Tone.Accent) { sheet = LibUi.NewLibrary("addSel") })
            }, close,
        )
        is LibUi.SongActions -> {
            val status = TrackStatus.from(s.status)
            MenuSheet(s.name, buildList {
                add(MenuAction(stringResource(R.string.action_details)) { vm.showDetail(s.id) })
                if (status == TrackStatus.New || status == TrackStatus.Failed || status == TrackStatus.Outdated) add(MenuAction(stringResource(R.string.action_compile)) { vm.enterSelection(s.id); vm.compile() })
                if (status == TrackStatus.Compiled) add(MenuAction(stringResource(R.string.action_recompile_one)) { vm.enterSelection(s.id); vm.compile(force = true) })
                add(MenuAction(stringResource(R.string.action_add_to_library)) { vm.enterSelection(s.id); sheet = LibUi.AddToLibrary })
                if (named != null) add(MenuAction(stringResource(R.string.action_remove_from_library)) { vm.enterSelection(s.id); sheet = LibUi.ConfirmRemoveFromLibrary })
                if (status == TrackStatus.Compiled) add(MenuAction(stringResource(R.string.action_export_pack), stringResource(R.string.action_export_pack_sub)) { vm.enterSelection(s.id); vm.exportSelection() })
                add(MenuAction(stringResource(R.string.action_delete_from_device), tone = Tone.Err) { vm.enterSelection(s.id); sheet = LibUi.ConfirmDeleteDevice })
            }, close)
        }
        LibUi.SelectionMenu -> MenuSheet(
            stringResource(R.string.selected_count, selCount), buildList {
                add(MenuAction(stringResource(R.string.action_compile)) { vm.compile() })
                add(MenuAction(stringResource(R.string.action_recompile_one)) { vm.compile(force = true) })
                add(MenuAction(stringResource(R.string.action_add_to_library)) { sheet = LibUi.AddToLibrary })
                if (named != null) add(MenuAction(stringResource(R.string.action_remove_from_library)) { sheet = LibUi.ConfirmRemoveFromLibrary })
                add(MenuAction(stringResource(R.string.action_export_pack), stringResource(R.string.action_export_pack_sub)) { vm.exportSelection() })
                add(MenuAction(stringResource(R.string.action_delete_from_device), tone = Tone.Err) { sheet = LibUi.ConfirmDeleteDevice })
            }, close,
        )
        LibUi.CollectionMenu -> {
            val ids = collSel?.toList().orEmpty()
            val one = if (ids.size == 1) state.collections.firstOrNull { it.id == ids[0] } else null
            MenuSheet(one?.name ?: stringResource(R.string.selected_count, ids.size), buildList {
                if (one != null) {
                    add(MenuAction(stringResource(R.string.action_rename)) { sheet = LibUi.RenameLibrary(one.id, one.name) })
                    add(MenuAction(stringResource(R.string.action_export_library), stringResource(R.string.action_export_library_sub)) { vm.exportCollection(one.id, one.name) })
                    add(MenuAction(stringResource(R.string.action_import_pack_into)) { vm.importPack(one.id) })
                    add(MenuAction(stringResource(R.string.action_delete_dots), tone = Tone.Err) { sheet = LibUi.DeleteLibrary(one.id) })
                } else add(MenuAction(stringResource(R.string.action_delete_dots), tone = Tone.Err) { sheet = LibUi.ConfirmDeleteSelectedLibraries })
            }, close)
        }
        is LibUi.NewLibrary -> NameDialog(stringResource(R.string.action_new_library), "", stringResource(R.string.action_create), close) { name ->
            val err: UiError? = if (s.purpose == "addSel") vm.addToNewCollection(name) else vm.createCollection(name).error
            err?.let { t.error(it) }
        }
        is LibUi.RenameLibrary -> NameDialog(stringResource(R.string.action_rename), s.name, stringResource(R.string.action_save), close) { name ->
            vm.renameCollection(s.id, name)?.let { t.error(it) }.also { if (it == null) vm.clearCollectionSelection() }
        }
        is LibUi.DeleteLibrary -> {
            val c = state.collections.firstOrNull { it.id == s.id }
            if (c == null) close() else DeleteLibraryDialog(c, t, onConfirm = { withTracks -> vm.deleteCollection(c.id, withTracks) }, onDismiss = close)
        }
        LibUi.ConfirmDeleteSelectedLibraries -> ConfirmDialog(
            stringResource(R.string.delete_libraries_title, t.librariesAcc(collSel?.size ?: 0)),
            stringResource(R.string.delete_libraries_text), stringResource(R.string.action_delete),
            { collSel?.toList()?.forEach { vm.deleteCollection(it, false) } }, close,
        )
        LibUi.ConfirmDeleteDevice -> ConfirmDialog(
            stringResource(R.string.delete_songs_title, t.songsAcc(selCount)), stringResource(R.string.delete_songs_text),
            stringResource(R.string.action_delete), vm::removeFromDevice, close,
        )
        LibUi.ConfirmRemoveFromLibrary -> ConfirmDialog(
            stringResource(R.string.remove_from_library_title, t.songsAcc(selCount)), stringResource(R.string.remove_from_library_text),
            stringResource(R.string.action_remove), vm::removeFromCollection, close,
        )
    }

    ui.pickResult?.let { PickResultSheet(it, vm::dismissPickResult, vm::compileNew) }
    ui.packImport?.let { PackImportSheet(it, ui.packImportCreated, vm::dismissPackImport) }
    ui.packExport?.let { PackExportSheet(it, vm::dismissPackExport) }
    ui.detail?.let { TrackDetailSheet(it, vm::dismissDetail) }
}

/** `collection.delete` dialog (01 §6.2): two radio options with the real counts and a destructive "Видалити". */
@Composable
private fun DeleteLibraryDialog(c: CollectionRow, t: Texts, onConfirm: (withTracks: Boolean) -> Unit, onDismiss: () -> Unit) {
    val ui = Ui.c
    var choice by rememberSaveable { mutableStateOf(0) }
    val kept = c.trackCount - c.exclusiveCount
    AlertDialog(
        onDismissRequest = onDismiss, containerColor = ui.sf,
        title = { Txt(stringResource(R.string.delete_library_title, c.name), size = 18.sp, weight = FontWeight.SemiBold) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                RadioOption(choice == 0, stringResource(R.string.delete_library_opt_only), null) { choice = 0 }
                RadioOption(
                    choice == 1, stringResource(R.string.delete_library_opt_with, t.songsAcc(c.exclusiveCount)),
                    if (kept != 0) stringResource(R.string.delete_library_kept, kept) else null,
                ) { choice = 1 }
            }
        },
        confirmButton = { TextBtn(stringResource(R.string.action_delete), color = ui.er) { onDismiss(); onConfirm(choice == 1) } },
        dismissButton = { TextBtn(stringResource(R.string.action_cancel), color = ui.t2, onClick = onDismiss) },
    )
}

@Composable
private fun RadioOption(selected: Boolean, text: String, sub: String?, onSelect: () -> Unit) {
    val c = Ui.c
    Row(Modifier.fillMaxWidth().selectable(selected = selected, role = Role.RadioButton, onClick = onSelect), verticalAlignment = Alignment.Top) {
        RadioButton(selected, onClick = null, colors = RadioButtonDefaults.colors(selectedColor = c.ac, unselectedColor = c.t2))
        Column(Modifier.padding(start = 8.dp, top = 12.dp)) {
            Txt(text, size = 15.sp)
            if (sub != null) Mut(sub, Modifier.padding(top = 2.dp))
        }
    }
}

@Composable
private fun ProgressLine(label: String, fraction: Float, counter: String?) {
    Column(Modifier.padding(bottom = 12.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
            Mut(label)
            if (counter != null) Mut(counter)
        }
        Box(Modifier.padding(top = 6.dp)) { Bar({ fraction }) }
    }
}

private data class FolderRow(val id: Long, val name: String, val sub: String, val all: Boolean)

@Composable
private fun RootList(
    collections: List<CollectionRow>,
    allCount: Int,
    allReady: Int,
    selection: Set<Long>?,
    modifier: Modifier,
    onOpenAll: () -> Unit,
    onOpen: (Long) -> Unit,
    onToggle: (Long) -> Unit,
    onLong: (Long) -> Unit,
    t: Texts,
) {
    val rows = buildList {
        if (selection == null) add(FolderRow(0L, stringResource(R.string.library_all_songs), stringResource(R.string.library_counts, t.songs(allCount), allReady), true))
        collections.forEach { add(FolderRow(it.id, it.name, stringResource(R.string.library_counts, t.songs(it.trackCount), it.compiledCount), false)) }
    }
    LazyColumn(modifier, contentPadding = PaddingValues(start = 20.dp, end = 20.dp, bottom = 20.dp)) {
        itemsIndexed(rows, key = { _, r -> r.id }) { i, r ->
            val on = selection?.contains(r.id) == true
            ListRow(
                selected = on, shape = groupShape(i, rows.size), divider = i < rows.size - 1, rowIndex = i,
                onClick = { if (selection != null) onToggle(r.id) else if (r.all) onOpenAll() else onOpen(r.id) },
                onLongClick = { if (!r.all && selection == null) onLong(r.id) },
            ) {
                if (selection != null) CheckCircle(on)
                Tile(if (r.all) Ic.Note else Ic.Folder, accent = r.all)
                Column(Modifier.weight(1f)) {
                    Txt(r.name, size = 16.sp, weight = FontWeight.Medium, maxLines = 1)
                    Mut(r.sub, Modifier.padding(top = 2.dp))
                }
                if (selection == null) Icon(Ic.ChevR, null, tint = Ui.c.t2, modifier = Modifier.size(24.dp))
            }
        }
        item(key = Long.MIN_VALUE) { Mut(stringResource(R.string.library_footer), Modifier.padding(start = 4.dp, end = 4.dp, top = 14.dp)) }
    }
}

/** Empty states per 01 §6.2: filtered / "Усі пісні" / named library, with the spec's buttons. */
@Composable
private fun EmptyState(ui: LibraryUiState, named: CollectionRow?, onFiles: () -> Unit, onFolder: () -> Unit, onExisting: () -> Unit, onImport: () -> Unit) {
    val filtered = ui.query.isNotBlank() || ui.filter != LibFilter.All
    Column(
        Modifier.fillMaxWidth().padding(horizontal = 36.dp, vertical = 36.dp),
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Mut(
            stringResource(when {
                filtered -> R.string.library_nothing_found
                named != null -> R.string.library_collection_empty
                else -> R.string.library_empty
            }),
            align = TextAlign.Center,
        )
        if (!filtered) {
            AudioButton(stringResource(R.string.source_files), onClick = onFiles)
            AudioButton(stringResource(R.string.source_folder), kind = BtnKind.Ghost, onClick = onFolder)
            if (named != null) {
                AudioButton(stringResource(R.string.action_add_existing), kind = BtnKind.Ghost, onClick = onExisting)
                AudioButton(stringResource(R.string.action_import_pack), kind = BtnKind.Ghost, onClick = onImport)
            }
        }
    }
}

@Composable
private fun TrackDetailSheet(d: TrackDetail, onDismiss: () -> Unit) {
    val t = rememberTexts()
    val r = d.track
    InfoSheet(
        title = r.name, onDismiss = onDismiss,
        lines = buildList {
            add(stringResource(R.string.detail_status, t.status(r.status)))
            add(stringResource(R.string.detail_size, Formatters.duration(r.durationMs, r.durationExact), Formatters.size(r.size)))
            r.compiledAtMs?.let { add(stringResource(R.string.detail_compiled_at, Formatters.dateTime(it))) }
            add(stringResource(R.string.detail_added_at, Formatters.dateTime(r.addedAtMs)))
            if (r.status == TrackStatus.Failed) add(t.error(r.errorCode ?: "E_IO"))
            if (r.status == TrackStatus.Outdated) add(t.outdatedReason(r.outdatedReason))
            t.dupKind(r.dup.kind)?.let { add(it + (d.dupOf?.let { o -> " · " + stringResource(R.string.detail_dup_of, o.name) } ?: "")) }
            if (d.groupMembers.isNotEmpty()) add(stringResource(R.string.detail_group, d.groupMembers.joinToString(", ") { it.name }))
            if (d.collections.isNotEmpty()) add(stringResource(R.string.detail_libraries, d.collections.joinToString(", ") { it.name }))
            if (!r.sourceOk) add(stringResource(R.string.detail_no_source))
        },
    )
}

private fun filterLabel(f: LibFilter): Int = when (f) {
    LibFilter.All -> R.string.filter_all; LibFilter.New -> R.string.filter_new; LibFilter.Queued -> R.string.filter_queued
    LibFilter.Compiled -> R.string.filter_compiled; LibFilter.Failed -> R.string.filter_failed
    LibFilter.Outdated -> R.string.filter_outdated; LibFilter.Dups -> R.string.filter_dups
}

private fun sortLabel(k: SortKey): Int = when (k) {
    SortKey.Name -> R.string.sort_name; SortKey.Duration -> R.string.sort_duration; SortKey.Size -> R.string.sort_size
    SortKey.Status -> R.string.sort_status; SortKey.CompiledAt -> R.string.sort_compiled_at; SortKey.AddedAt -> R.string.sort_added_at
}
