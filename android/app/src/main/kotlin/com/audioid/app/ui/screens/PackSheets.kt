package com.audioid.app.ui.screens

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import com.audioid.app.R
import com.audioid.app.ui.components.InfoSheet
import com.audioid.app.ui.components.rememberTexts
import com.audioid.app.ui.format.Formatters
import com.audioid.app.ui.model.PackExportResult
import com.audioid.app.ui.model.PackImportResult
import com.audioid.app.ui.model.PickResult

/** Result of `pack.import` (01 §6.6): new library or the chosen one, counts, rejected files in an expandable block. */
@Composable
fun PackImportSheet(r: PackImportResult, created: Boolean, onDismiss: () -> Unit) {
    val t = rememberTexts()
    InfoSheet(
        title = stringResource(R.string.pack_imported_title),
        onDismiss = onDismiss,
        lines = listOf(
            stringResource(if (created) R.string.pack_imported_summary_new else R.string.pack_imported_summary_into, r.collectionName, r.added, r.alreadyPresent, r.rejected.size),
            stringResource(R.string.pack_source_hint),
        ),
        notice = stringResource(R.string.pack_ready_notice), noticeOk = true,
        details = if (r.rejected.isEmpty()) null else stringResource(R.string.rejected_count, r.rejected.size) to
            r.rejected.joinToString("\n") { "${it.name} — ${t.error(it.code)}" },
    )
}

/** Result of `pack.export`: size, count; `skipped_not_compiled > 0` -> the spec's notice. */
@Composable
fun PackExportSheet(r: PackExportResult, onDismiss: () -> Unit) {
    val t = rememberTexts()
    InfoSheet(
        title = stringResource(R.string.pack_exported_title),
        onDismiss = onDismiss,
        lines = listOf(stringResource(R.string.pack_exported_summary, t.songs(r.tracks), Formatters.size(r.bytes)), stringResource(R.string.pack_exported_hint)),
        notice = if (r.skippedNotCompiled > 0) stringResource(R.string.pack_skipped_notice, r.skippedNotCompiled) else null,
    )
}

/** Result of `library.pick` (01 §6.2 "Імпорт"). [onCompileNew] is offered when something was added. */
@Composable
fun PickResultSheet(r: PickResult, onDismiss: () -> Unit, onCompileNew: () -> Unit) {
    val t = rememberTexts()
    val linked = if (r.linkedExisting > 0) stringResource(R.string.pick_result_linked, r.linkedExisting) else ""
    val notices = buildList {
        if (r.staged > 0) add(stringResource(R.string.pick_staged_notice, r.staged))
        if (r.rejected.any { it.code == "E_STORAGE_FULL" }) add(stringResource(R.string.pick_storage_full))
    }
    InfoSheet(
        title = stringResource(R.string.pick_result_title),
        onDismiss = onDismiss,
        lines = listOf(stringResource(R.string.pick_result_summary, r.added, r.duplicateUri, linked, r.suspectedDup, r.rejected.size)),
        notice = notices.joinToString("\n").ifEmpty { null },
        details = if (r.rejected.isEmpty()) null else stringResource(R.string.rejected_count, r.rejected.size) to
            r.rejected.joinToString("\n") { "${it.name} — ${t.error(it.code)}" },
        primary = if (r.added > 0) stringResource(R.string.action_compile_added) else stringResource(R.string.action_done),
        onPrimary = if (r.added > 0) onCompileNew else onDismiss,
        secondary = if (r.added > 0) stringResource(R.string.action_later) else null,
    )
}
