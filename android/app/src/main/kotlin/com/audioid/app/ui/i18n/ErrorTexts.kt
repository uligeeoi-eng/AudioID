package com.audioid.app.ui.i18n

import android.content.Context
import androidx.annotation.StringRes
import com.audioid.app.R
import com.audioid.app.ui.model.InfoKind
import com.audioid.app.ui.model.TrackStatus
import com.audioid.app.ui.model.UiMsg

/** Resource of the user-facing text for a code (+ `details.reason` for E_STATE), 01 §8.2. The core's `message` is never shown. */
@StringRes
fun errorRes(code: String, reason: String? = null): Int = when (ErrorCodes.key(code, reason)) {
    "err_state" -> R.string.err_state
    "err_state_not_charging" -> R.string.err_state_not_charging
    "err_state_not_visible" -> R.string.err_state_not_visible
    "err_state_fgs_not_allowed" -> R.string.err_state_fgs_not_allowed
    "err_state_collection_limit" -> R.string.err_state_collection_limit
    "err_state_slot_limit" -> R.string.err_state_slot_limit
    "err_not_found" -> R.string.err_not_found
    "err_name_exists" -> R.string.err_name_exists
    "err_busy" -> R.string.err_busy
    "err_permission" -> R.string.err_permission
    "err_source_missing" -> R.string.err_source_missing
    "err_source_denied" -> R.string.err_source_denied
    "err_io" -> R.string.err_io
    "err_io_timeout" -> R.string.err_io_timeout
    "err_not_mp3" -> R.string.err_not_mp3
    "err_corrupt" -> R.string.err_corrupt
    "err_too_short" -> R.string.err_too_short
    "err_too_long" -> R.string.err_too_long
    "err_no_features" -> R.string.err_no_features
    "err_storage_full" -> R.string.err_storage_full
    "err_db" -> R.string.err_db
    "err_index_corrupt" -> R.string.err_index_corrupt
    "err_index_empty" -> R.string.err_index_empty
    "err_pack_incompatible" -> R.string.err_pack_incompatible
    "err_pack_corrupt" -> R.string.err_pack_corrupt
    "err_mic_unavailable" -> R.string.err_mic_unavailable
    "err_timeout_ui" -> R.string.err_timeout_ui
    "warn_mic_silenced" -> R.string.warn_mic_silenced
    "warn_mic_clipping" -> R.string.warn_mic_clipping
    "warn_thermal" -> R.string.warn_thermal
    "warn_storage_low" -> R.string.warn_storage_low
    "warn_notif_denied" -> R.string.warn_notif_denied
    "warn_index_stale" -> R.string.warn_index_stale
    "warn_battery_opt" -> R.string.warn_battery_opt
    else -> R.string.err_internal
}

/** All user-visible dictionaries and plural forms in one place (01 §8); never uses the device locale for plurals. */
class Texts(private val c: Context) {
    fun str(@StringRes id: Int, vararg a: Any): String = c.getString(id, *a)
    fun error(code: String, reason: String? = null): String = c.getString(errorRes(code, reason))
    fun error(e: com.audioid.app.ui.model.UiError): String = error(e.code, e.reason)
    fun warning(code: String): String = c.getString(errorRes(code))

    private fun pick(n: Int, @StringRes one: Int, @StringRes few: Int, @StringRes many: Int): String =
        c.getString(when (pluralForm(n)) { Form.ONE -> one; Form.FEW -> few; Form.MANY -> many }, n)

    fun songs(n: Int) = pick(n, R.string.songs_one, R.string.songs_few, R.string.songs_many)
    fun songsAcc(n: Int) = pick(n, R.string.songs_acc_one, R.string.songs_acc_few, R.string.songs_acc_many)
    fun libraries(n: Int) = pick(n, R.string.libraries_one, R.string.libraries_few, R.string.libraries_many)
    fun librariesAcc(n: Int) = pick(n, R.string.libraries_acc_one, R.string.libraries_acc_few, R.string.libraries_acc_many)
    fun recordsAcc(n: Int) = pick(n, R.string.records_acc_one, R.string.records_acc_few, R.string.records_acc_many)
    fun files(n: Int) = pick(n, R.string.files_one, R.string.files_few, R.string.files_many)

    fun status(s: TrackStatus): String = c.getString(when (s) {
        TrackStatus.New -> R.string.status_new
        TrackStatus.Queued -> R.string.status_queued
        TrackStatus.Compiling -> R.string.status_compiling
        TrackStatus.Compiled -> R.string.status_compiled
        TrackStatus.Failed -> R.string.status_failed
        TrackStatus.Outdated -> R.string.status_outdated
        TrackStatus.Duplicate -> R.string.status_duplicate
    })

    fun outdatedReason(r: String?): String = when (r) {
        "file_changed" -> c.getString(R.string.outdated_file_changed)
        "algo_updated" -> c.getString(R.string.outdated_algo_updated)
        else -> c.getString(R.string.status_outdated)
    }

    fun dupKind(kind: String?): String? = when (kind) {
        "exact" -> c.getString(R.string.dup_exact)
        "acoustic" -> c.getString(R.string.dup_acoustic)
        "suspect" -> c.getString(R.string.dup_suspect)
        else -> null
    }

    /** Snackbar text for a result message. */
    fun info(m: UiMsg.Info): String = when (m.kind) {
        InfoKind.ADDED_TO_LIBRARY -> c.getString(R.string.info_added_to_library, m.a, m.b)
        InfoKind.REMOVED_FROM_LIBRARY -> c.getString(R.string.info_removed_from_library, m.a)
        InfoKind.SOURCES_SCANNED -> c.getString(R.string.info_sources_scanned, m.a, m.b, m.c)
        InfoKind.DUPLICATES_FOUND -> c.getString(R.string.info_duplicates_found, m.a)
        InfoKind.LIBRARY_DELETED -> c.getString(R.string.info_library_deleted, m.a)
        InfoKind.REMOVED_FROM_QUEUE -> c.getString(R.string.info_removed_from_queue, m.a)
        InfoKind.BACKUP_DONE -> c.getString(R.string.info_backup_done, m.a)
        InfoKind.BACKUP_RESTORED -> c.getString(R.string.info_backup_restored, m.a, m.b)
        InfoKind.LOGS_EXPORTED -> c.getString(R.string.info_logs_exported)
        InfoKind.INDEX_REBUILT -> c.getString(R.string.info_index_rebuilt)
        InfoKind.DEVICE_REMOVED -> c.getString(R.string.info_device_removed, m.a)
        InfoKind.QUEUED -> c.getString(R.string.info_queued, m.a, m.b)
    }

    fun finished(done: Int, failed: Int): String = c.getString(R.string.info_compile_finished, done, failed)
}
