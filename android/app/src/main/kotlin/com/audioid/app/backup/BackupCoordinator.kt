package com.audioid.app.backup

import android.content.Context
import android.net.Uri
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import com.audioid.app.api.CoreResult
import com.audioid.app.api.CoreStartup
import com.audioid.app.diag.AppLog
import com.audioid.app.diag.LogFile
import com.audioid.app.saf.PickOutcome
import com.audioid.app.saf.SystemPickers
import com.audioid.app.shell.BackupPort
import com.audioid.app.shell.CoreInvoker
import com.audioid.app.shell.ImportPort
import com.audioid.app.shell.Protocol
import com.audioid.app.shell.err
import com.audioid.app.shell.errState
import com.audioid.app.shell.jsonOf
import com.audioid.app.shell.ok
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import org.json.JSONObject

/**
 * `backup.*`, `pack.*`, `diag.export_logs` (03 §6.5): SAF dialog → fd (`detachFd`) → `*_to_fd` / `*_from_fd`.
 * Kotlin never reads or writes the archive contents (except the log zip when the core is down).
 * Fd ownership (Rust R-09, docs/DECISIONS_LOG.md I-02): Rust **duplicates** the fd it receives in these commands and
 * never closes the original, so Kotlin closes its descriptor itself after the call — on every path, including errors.
 * (`HostCallbacks.openFd` is the opposite case: that fd is handed over to Rust, see `HostImpl`.)
 */
class BackupCoordinator(
    private val ctx: Context,
    private val pickers: SystemPickers,
    private val invoker: CoreInvoker,
    private val imports: ImportPort,
    private val logFile: LogFile,
    private val startup: () -> CoreStartup,
    private val now: () -> Long,
    private val log: AppLog,
) : BackupPort {

    override suspend fun backupExport(): CoreResult =
        exportViaFd("application/zip", FileNames.backupName(now()), "backup.export_to_fd", JSONObject())

    override suspend fun backupImport(): CoreResult {
        val picked = pickers.openDocument(arrayOf("*/*"))
        val uri = (picked as? PickOutcome.Selected)?.value ?: return failureOf(picked)
        return importViaFd(uri, "backup.import_from_fd", JSONObject()) { data ->
            // `sources_missing` for the UI = `missing` from a fresh source scan (03 §6.5)
            val scan = imports.scanSources()
            val missing = (scan as? CoreResult.Ok)?.data?.optInt("missing", 0) ?: 0
            if (scan !is CoreResult.Ok) log.w(TAG, "source scan after restore failed")
            jsonOf("tracks" to data.optInt("tracks", 0), "sources_missing" to missing)
        }
    }

    override suspend fun packExport(args: JSONObject): CoreResult {
        // `collection_id` and `selection` are passed through untouched; `suggested_name` is only for the file name
        val rustArgs = JSONObject()
        for (key in PASS_THROUGH_PACK_KEYS) if (args.has(key) && !args.isNull(key)) rustArgs.put(key, args.get(key))
        val name = FileNames.packName(args.optString("suggested_name", ""), now())
        return exportViaFd("application/octet-stream", name, "pack.export_to_fd", rustArgs)
    }

    override suspend fun packImport(args: JSONObject): CoreResult {
        val picked = pickers.openDocument(arrayOf("*/*"))
        val uri = (picked as? PickOutcome.Selected)?.value ?: return failureOf(picked)
        val rustArgs = JSONObject()
        if (args.has("collection_id") && !args.isNull("collection_id")) rustArgs.put("collection_id", args.get("collection_id"))
        FileNames.stripExtension(displayName(uri))?.let { rustArgs.put("fallback_name", it) }
        return importViaFd(uri, "pack.import_from_fd", rustArgs) { it }   // reply goes back to the UI unchanged
    }

    override suspend fun exportLogs(): CoreResult {
        val name = FileNames.logsName(now())
        if (startup() !is CoreStartup.Ready) return exportAppLogOnly(name)
        return exportViaFd("application/zip", name, "logs.export_to_fd", JSONObject())
    }

    // ── helpers ─────────────────────────────────────────────────────────────────────────────
    /** User cancelled the system dialog → `E_STATE{reason:"cancelled"}` (D-S07); no Activity → `not_visible`. */
    private fun failureOf(p: PickOutcome<*>): CoreResult.Err =
        if (p is PickOutcome.NoUi) errState("not_visible") else errState("cancelled")

    private suspend fun exportViaFd(mime: String, fileName: String, cmd: String, args: JSONObject): CoreResult {
        val uri = when (val p = pickers.createDocument(mime, fileName)) {
            PickOutcome.NoUi -> return errState("not_visible")
            PickOutcome.Cancelled -> return errState("cancelled")
            is PickOutcome.Selected -> p.value
        }
        val fd = openFd(uri, "w") ?: return err("E_IO", retryable = true, message = "cannot open destination")
        val result = try {
            invoker.invoke(cmd, args.put("fd", fd))
        } finally {
            closeFd(fd)   // closing also tells the provider that the document is complete
        }
        if (result is CoreResult.Err) deleteQuietly(uri)    // do not leave an empty document behind
        return result
    }

    private suspend fun importViaFd(
        uri: Uri,
        cmd: String,
        args: JSONObject,
        transform: suspend (JSONObject) -> JSONObject,
    ): CoreResult {
        val fd = openFd(uri, "r") ?: return err("E_IO", retryable = true, message = "cannot open source")
        val result = try {
            invoker.invoke(cmd, args.put("fd", fd))
        } finally {
            closeFd(fd)
        }
        return when (val r = result) {
            is CoreResult.Ok -> ok(transform(r.data))
            is CoreResult.Err -> r
        }
    }

    private suspend fun exportAppLogOnly(fileName: String): CoreResult {
        val uri = when (val p = pickers.createDocument("application/zip", fileName)) {
            PickOutcome.NoUi -> return errState("not_visible")
            PickOutcome.Cancelled -> return errState("cancelled")
            is PickOutcome.Selected -> p.value
        }
        return withContext(Dispatchers.IO) {
            try {
                val out = ctx.contentResolver.openOutputStream(uri, "w") ?: return@withContext err("E_IO", true, message = "no output stream")
                val bytes = out.use { logFile.zipTo(it) }
                ok(jsonOf("bytes" to bytes))
            } catch (e: Exception) {
                log.w(TAG, "log export failed", e)
                deleteQuietly(uri)
                err("E_IO", retryable = true, message = "log export failed")
            }
        }
    }

    /** Closes a descriptor obtained from [openFd] (it was detached, so only [ParcelFileDescriptor.adoptFd] can own it again). */
    private suspend fun closeFd(fd: Int) = withContext(NonCancellable + Dispatchers.IO) {
        try {
            ParcelFileDescriptor.adoptFd(fd).close()
        } catch (e: Exception) {
            log.w(TAG, "closing fd failed", e)
        }
    }

    private suspend fun openFd(uri: Uri, mode: String): Int? = withContext(Dispatchers.IO) {
        try {
            ctx.contentResolver.openFileDescriptor(uri, mode)?.detachFd()
        } catch (e: Exception) {
            log.w(TAG, "openFileDescriptor($mode) failed", e)
            null
        }
    }

    private fun displayName(uri: Uri): String? = try {
        ctx.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
            if (c.moveToFirst() && !c.isNull(0)) c.getString(0) else null
        }
    } catch (_: Exception) {
        null
    }

    private fun deleteQuietly(uri: Uri) {
        try {
            DocumentsContract.deleteDocument(ctx.contentResolver, uri)
        } catch (_: Exception) {
            // best effort
        }
    }

    private companion object {
        const val TAG = "backup"
        val PASS_THROUGH_PACK_KEYS = listOf("collection_id", "selection")
    }
}
