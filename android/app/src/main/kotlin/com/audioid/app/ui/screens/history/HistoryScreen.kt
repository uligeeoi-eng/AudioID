package com.audioid.app.ui.screens.history

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.audioid.app.R
import com.audioid.app.ui.components.AudioField
import com.audioid.app.ui.components.CheckCircle
import com.audioid.app.ui.components.ConfirmDialog
import com.audioid.app.ui.components.Header
import com.audioid.app.ui.components.HeaderTitle
import com.audioid.app.ui.components.Ic
import com.audioid.app.ui.components.IconBtn
import com.audioid.app.ui.components.ListRow
import com.audioid.app.ui.components.Mut
import com.audioid.app.ui.components.PagedLazyList
import com.audioid.app.ui.components.SelectionHeader
import com.audioid.app.ui.components.SubTitle
import com.audioid.app.ui.components.TextBtn
import com.audioid.app.ui.components.Txt
import com.audioid.app.ui.components.rememberTexts
import com.audioid.app.ui.format.Formatters
import com.audioid.app.ui.model.HistoryRow
import com.audioid.app.ui.theme.AudioShapes
import com.audioid.app.ui.theme.Ui

/** History (reached from Listen). Tap a row -> [onOpenSong] (Library, "Усі пісні", filtered by that name). */
@Composable
fun HistoryScreen(vm: HistoryViewModel, onBack: () -> Unit, onOpenSong: (HistoryRow) -> Unit) {
    val ui by vm.ui.collectAsStateWithLifecycle()
    val total by vm.cache.total.collectAsStateWithLifecycle()
    val c = Ui.c
    val t = rememberTexts()
    val sel = ui.selection
    var confirmClear by rememberSaveable { mutableStateOf(false) }
    var confirmDelete by rememberSaveable { mutableStateOf(false) }

    Column(Modifier.fillMaxSize()) {
        if (sel != null) {
            SelectionHeader(
                count = sel.size, allOn = sel.size >= total && total > 0,
                onClose = vm::clearSelection, onAll = null,
            ) { IconBtn(Ic.Trash, stringResource(R.string.action_delete), tint = c.er) { confirmDelete = true } }
        } else {
            Header {
                IconBtn(Ic.Back, stringResource(R.string.cd_back), onClick = onBack)
                HeaderTitle(stringResource(R.string.history_title), Modifier.weight(1f))
                if (total > 0 || ui.query.isNotEmpty()) TextBtn(stringResource(R.string.action_clear), color = c.t2) { confirmClear = true }
            }
        }
        AudioField(ui.query, vm::setQuery, stringResource(R.string.search_hint), Modifier.padding(horizontal = 20.dp).padding(bottom = 8.dp))

        PagedLazyList(
            cache = vm.cache, keyOf = { it.id }, modifier = Modifier.weight(1f), rowHeight = 72.dp,
            empty = { Mut(stringResource(R.string.history_empty), Modifier.fillMaxWidth().padding(vertical = 40.dp), align = TextAlign.Center) },
        ) { index, x ->
            val prev = if (index > 0) vm.cache.get(index - 1) else null
            val group = Formatters.dayGroup(x.tsMs)
            if (index == 0 || (prev != null && Formatters.dayGroup(prev.tsMs) != group)) {
                SubTitle(when (group.kind) {
                    Formatters.DayKind.TODAY -> stringResource(R.string.day_today)
                    Formatters.DayKind.YESTERDAY -> stringResource(R.string.day_yesterday)
                    Formatters.DayKind.DATE -> group.label
                })
            }
            val on = sel?.contains(x.id) == true
            ListRow(
                selected = on, shape = AudioShapes.row, bordered = true, minHeight = 60.dp, rowIndex = index,
                modifier = Modifier.padding(bottom = 8.dp),
                onClick = { if (sel != null) vm.toggle(x.id) else if (x.trackId != null) onOpenSong(x) },
                onLongClick = { vm.enterSelection(x.id) },
            ) {
                if (sel != null) CheckCircle(on)
                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Txt(x.name, size = 16.sp, weight = FontWeight.Medium, maxLines = 1)
                    Mut(Formatters.time(x.tsMs))
                }
            }
        }
    }

    if (confirmClear) ConfirmDialog(
        stringResource(R.string.history_clear_title), stringResource(R.string.confirm_sure), stringResource(R.string.action_clear),
        onConfirm = vm::clearAll, onDismiss = { confirmClear = false },
    )
    if (confirmDelete && sel != null) ConfirmDialog(
        stringResource(R.string.history_delete_title, t.recordsAcc(sel.size)), stringResource(R.string.confirm_sure), stringResource(R.string.action_delete),
        onConfirm = vm::deleteSelected, onDismiss = { confirmDelete = false },
    )
}
