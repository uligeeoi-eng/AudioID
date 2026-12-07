package com.audioid.app.ui.screens.compile

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.audioid.app.R
import com.audioid.app.ui.components.AudioButton
import com.audioid.app.ui.components.AudioCard
import com.audioid.app.ui.components.Bar
import com.audioid.app.ui.components.BtnKind
import com.audioid.app.ui.components.CheckCircle
import com.audioid.app.ui.components.Chip
import com.audioid.app.ui.components.ChipButton
import com.audioid.app.ui.components.ConfirmDialog
import com.audioid.app.ui.components.FilterChip
import com.audioid.app.ui.components.Header
import com.audioid.app.ui.components.HeaderTitle
import com.audioid.app.ui.components.Ic
import com.audioid.app.ui.components.IconBtn
import com.audioid.app.ui.components.ListRow
import com.audioid.app.ui.components.Mut
import com.audioid.app.ui.components.PagedLazyList
import com.audioid.app.ui.components.SelectionHeader
import com.audioid.app.ui.components.StatusChip
import com.audioid.app.ui.components.Tone
import com.audioid.app.ui.components.Txt
import com.audioid.app.ui.components.rememberTexts
import com.audioid.app.ui.format.Formatters
import com.audioid.app.ui.model.QueueRun
import com.audioid.app.ui.model.TrackStatus
import com.audioid.app.ui.nav.Route
import com.audioid.app.ui.screens.AppBanners
import com.audioid.app.ui.screens.BannerActions
import com.audioid.app.ui.store.AppStore
import com.audioid.app.ui.theme.AudioShapes
import com.audioid.app.ui.theme.Ui

@Composable
fun CompileScreen(store: AppStore, vm: CompileViewModel, onBack: () -> Unit) {
    val c = Ui.c
    val t = rememberTexts()
    val state by store.state.collectAsStateWithLifecycle()
    val ui by vm.ui.collectAsStateWithLifecycle()
    val q = state.queue
    val sel = ui.selection
    val total by vm.cache.total.collectAsStateWithLifecycle()
    var confirmCancel by rememberSaveable { mutableStateOf(false) }
    val waiting = q.state == QueueRun.Pausing || q.state == QueueRun.Cancelling
    val failedCount = state.stats.byStatus["failed"] ?: 0

    Column(Modifier.fillMaxSize()) {
        if (sel != null) {
            SelectionHeader(
                count = sel.size, allOn = sel.size >= total && total > 0,
                onClose = vm::clearSelection,
                onAll = null,
            ) { IconBtn(Ic.Trash, stringResource(R.string.compile_remove_from_queue), tint = c.er, onClick = vm::removeFromQueue) }
        } else {
            Header {
                IconBtn(Ic.Back, stringResource(R.string.cd_back), onClick = onBack)
                HeaderTitle(stringResource(R.string.compile_title), Modifier.weight(1f))
            }
        }

        Column(Modifier.padding(horizontal = 20.dp)) {
            AppBanners(state, Route.Compile, BannerActions(resumeQueue = store::startQueue, recompile = store::recompileOutdated))

            AudioCard(Modifier.padding(bottom = 12.dp)) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Mut(stringResource(R.string.compile_overall))
                    Chip(queueLabel(q.state), if (q.state == QueueRun.Running) Tone.Accent else Tone.Neutral)
                }
                Txt(stringResource(R.string.compile_of, q.processed, q.total), Modifier.padding(top = 4.dp, bottom = 10.dp), 17.sp)
                Bar({ q.progress }, color = c.ok)
                Mut(stringResource(R.string.compile_counts, q.done, q.remaining, q.failed), Modifier.padding(top = 8.dp))
            }
            AudioCard(Modifier.padding(bottom = 12.dp)) {
                Mut(stringResource(R.string.compile_current))
                Txt(q.current?.name ?: "—", Modifier.padding(top = 4.dp, bottom = 10.dp), 16.sp, FontWeight.Medium, maxLines = 1)
                CurrentBar(store)
                Mut(Formatters.eta(q.etaMs), Modifier.padding(top = 8.dp))
            }
            Row(Modifier.padding(bottom = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                when {
                    waiting -> Mut(queueLabel(q.state))
                    q.state == QueueRun.Running -> {
                        AudioButton(stringResource(R.string.compile_pause)) { vm.pause() }
                        AudioButton(stringResource(R.string.action_cancel), kind = BtnKind.Ghost) { confirmCancel = true }
                    }
                    q.state == QueueRun.Paused -> {
                        AudioButton(stringResource(R.string.compile_resume)) { vm.resume() }
                        AudioButton(stringResource(R.string.action_cancel), kind = BtnKind.Ghost) { confirmCancel = true }
                    }
                    else -> AudioButton(stringResource(R.string.compile_start), enabled = q.remaining > 0) { vm.start() }
                }
                if (failedCount > 0 && !waiting) AudioButton(stringResource(R.string.compile_retry_failed), kind = BtnKind.Ghost) { vm.retryFailed() }
            }
            if (q.remaining == 0 && q.state == QueueRun.Idle) Mut(stringResource(R.string.compile_add_hint))

            Row(Modifier.horizontalScroll(rememberScrollState()).padding(vertical = 14.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                CompileTab.values().forEach { tab ->
                    FilterChip(stringResource(when (tab) { CompileTab.Queued -> R.string.tab_queued; CompileTab.Failed -> R.string.tab_failed; CompileTab.Compiled -> R.string.tab_ready }), ui.tab == tab) { vm.selectTab(tab) }
                }
            }
        }

        PagedLazyList(
            cache = vm.cache, keyOf = { it.id }, modifier = Modifier.weight(1f), rowHeight = 64.dp,
            empty = { Mut(stringResource(R.string.compile_empty), Modifier.fillMaxWidth().padding(vertical = 28.dp), align = TextAlign.Center) },
        ) { _, row ->
            val on = sel?.contains(row.id) == true
            val isCurrent = row.id == q.current?.id
            val sub = when (row.status) {
                TrackStatus.Failed -> t.error(row.errorCode ?: "E_IO")
                TrackStatus.Queued, TrackStatus.Compiling -> stringResource(if (isCurrent || row.status == TrackStatus.Compiling) R.string.compile_running else R.string.compile_waiting)
                else -> stringResource(R.string.compile_done_sub, Formatters.duration(row.durationMs, row.durationExact))
            }
            ListRow(
                selected = on, shape = AudioShapes.row, bordered = true, minHeight = 60.dp, modifier = Modifier.padding(bottom = 8.dp),
                onClick = { if (sel != null) vm.toggle(row.id) }, onLongClick = { vm.enterSelection(row.id) },
            ) {
                if (sel != null) CheckCircle(on)
                Column(Modifier.weight(1f)) {
                    Txt(row.name, size = 16.sp, weight = FontWeight.Medium, maxLines = 1)
                    Mut(sub, Modifier.padding(top = 2.dp))
                }
                if (row.status == TrackStatus.Failed) ChipButton(stringResource(R.string.action_retry_short), Tone.Err) { vm.retry(row.id) } else StatusChip(row.status)
            }
        }
    }

    if (confirmCancel) ConfirmDialog(
        stringResource(R.string.compile_cancel_title), stringResource(R.string.compile_cancel_text), stringResource(R.string.compile_cancel_confirm),
        onConfirm = vm::cancel, onDismiss = { confirmCancel = false },
    )
}

/** Progress of the current file: reads the latest-wins stream, so only this bar redraws. */
@Composable
private fun CurrentBar(store: AppStore) {
    val ev by store.latest("queue.progress").collectAsStateWithLifecycle()
    val pct = ev?.data?.optDouble("pct", 0.0)?.toFloat() ?: 0f
    Bar({ pct })
}

@Composable
private fun queueLabel(s: QueueRun): String = stringResource(
    when (s) {
        QueueRun.Idle -> R.string.queue_idle
        QueueRun.Running -> R.string.queue_running
        QueueRun.Pausing -> R.string.queue_pausing
        QueueRun.Paused -> R.string.queue_paused
        QueueRun.Cancelling -> R.string.queue_cancelling
    },
)
