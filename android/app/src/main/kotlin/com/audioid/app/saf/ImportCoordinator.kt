package com.audioid.app.saf

import android.content.Context
import android.content.Intent
import android.database.Cursor
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.OpenableColumns
import com.audioid.app.api.CoreResult
import com.audioid.app.diag.AppLog
import com.audioid.app.shell.CoreInvoker
import com.audioid.app.shell.ImportPort
import com.audioid.app.shell.Protocol
import com.audioid.app.shell.countOf
import com.audioid.app.shell.err
import com.audioid.app.shell.errState
import com.audioid.app.shell.jsonOf
import com.audioid.app.shell.ok
import com.audioid.app.system.ApiCaps
import com.audioid.app.system.StorageGuard
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import kotlin.coroutines.cancellation.CancellationException

/**
 * `library.pick` (03 §6): SAF selection → grants/staging → `library.import` in batches of 100.
 * The shell reads only `mode` and `collection_id`; everything else is Rust's business.
 */
class ImportCoordinator(
    private val ctx: Context,
    private val pickers: SystemPickers,
    private val invoker: CoreInvoker,
    private val staging: StagingCopier,
    private val storage: StorageGuard,
    private val scanner: SourceScanner,
    private val progress: ProgressThrottle,
    private val log: AppLog,
) : ImportPort {

    override suspend fun scanSources(): CoreResult = scanner.scan()

    override suspend fun pick(mode: String, collectionId: Long?): CoreResult {
        staging.deleteTmp()
        return if (mode == "files") {
            when (val p = pickers.pickFiles()) {
                PickOutcome.NoUi -> errState("not_visible")
                PickOutcome.Cancelled -> ok(Summary().toJson())
                is PickOutcome.Selected -> importFiles(p.value, collectionId)
            }
        } else {
            when (val p = pickers.pickFolder()) {
                PickOutcome.NoUi -> errState("not_visible")
                PickOutcome.Cancelled -> ok(Summary().toJson())
                is PickOutcome.Selected -> importFolder(p.value, collectionId)
            }
        }
    }

    override fun releaseAfterRemoval(releasedUris: List<String>, stagedPaths: List<String>) {
        releaseGrants(releasedUris)
        for (p in stagedPaths) {
            if (!staging.deleteIfStaged(p)) log.d(TAG, "staged path not deleted: $p")
        }
    }

    // ── files ───────────────────────────────────────────────────────────────────────────────
    private suspend fun importFiles(uris: List<Uri>, collectionId: Long?): CoreResult {
        val summary = Summary().also { it.picked = uris.size }
        val metas = withContext(Dispatchers.IO) { uris.map { queryMeta(it) } }
        val policy = GrantPolicy(ApiCaps.persistSafe, ctx.contentResolver.persistedUriPermissions.size)
        val budget = StagingBudget(storage.freeBytes(), staging.usedBytes())
        val candidates = ArrayList<Candidate>()
        val grantedBefore = ctx.contentResolver.persistedUriPermissions.map { it.uri.toString() }.toHashSet()
        val newGrants = HashSet<String>()   // grants taken by this call: released again if Rust does not keep the file

        for (m in metas) {
            currentCoroutineContext().ensureActive()
            if (!Mp3Filter.accept(m.name, m.mime)) {
                summary.reject(m.name, Protocol.E_NOT_MP3)
                continue
            }
            if (policy.decideFile() == GrantPolicy.Decision.PERSIST && tryPersist(m.uri)) {
                policy.onPersisted()
                if (m.uri.toString() !in grantedBefore) newGrants += m.uri.toString()
                candidates += Candidate(m, m.uri.toString(), "saf_doc")
                continue
            }
            // over the safe limit or the provider refused a persistable grant → private copy
            when (val s = stage(m, budget)) {
                is StageResult.Staged -> {
                    summary.staged++
                    candidates += Candidate(m, s.file.absolutePath, "staged")
                }
                is StageResult.Rejected -> summary.reject(m.name, s.code)
            }
            progress.emit("staging", candidates.size, metas.size)
        }
        progress.emit("staging", candidates.size, metas.size, force = true)
        return importBatches(candidates, collectionId, summary, newGrants)
    }

    private sealed interface StageResult {
        class Staged(val file: File) : StageResult
        class Rejected(val code: String) : StageResult
    }

    private suspend fun stage(m: FileMeta, budget: StagingBudget): StageResult {
        if (m.size > 0 && !budget.tryReserve(m.size)) return StageResult.Rejected(Protocol.E_STORAGE_FULL)
        return try {
            val f = withContext(Dispatchers.IO) { staging.copy(m.uri) { !isActive } }
            if (m.size <= 0 && !budget.tryReserve(f.length())) {
                f.delete()
                StageResult.Rejected(Protocol.E_STORAGE_FULL)
            } else {
                StageResult.Staged(f)
            }
        } catch (e: CancellationException) {
            if (m.size > 0) budget.release(m.size)
            throw e
        } catch (e: Exception) {
            if (m.size > 0) budget.release(m.size)
            log.w(TAG, "staging failed", e)
            StageResult.Rejected(
                when (e) {
                    is SecurityException -> "E_SOURCE_DENIED"
                    is FileNotFoundException -> "E_SOURCE_MISSING"
                    else -> "E_IO"
                }
            )
        }
    }

    private fun tryPersist(uri: Uri): Boolean = try {
        ctx.contentResolver.takePersistableUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION)
        true
    } catch (e: SecurityException) {
        log.d(TAG, "persistable grant refused", e)
        false
    } catch (e: IllegalArgumentException) {
        false
    }

    // ── folder ──────────────────────────────────────────────────────────────────────────────
    private suspend fun importFolder(tree: Uri, collectionId: Long?): CoreResult {
        val summary = Summary()
        val treeWasPersisted = ctx.contentResolver.persistedUriPermissions.any { it.uri == tree && it.isReadPermission }
        if (!ensureTreePersisted(tree)) {
            return err(Protocol.E_SOURCE_DENIED, details = jsonOf("reason" to "persist_failed"), message = "cannot persist tree grant")
        }
        val rootId = try {
            DocumentsContract.getTreeDocumentId(tree)
        } catch (_: IllegalArgumentException) {
            return ok(summary.toJson())
        }
        progress.emit("scanning", 0, 0, force = true)
        val scan = try {
            withContext(Dispatchers.IO) {
                DocumentScanner(ContentResolverChildSource(ctx.contentResolver, tree)).scan(
                    rootDocId = rootId,
                    isCancelled = { !isActive },
                    onFound = { n -> progress.emit("scanning", n, 0) },
                )
            }
        } catch (e: SecurityException) {
            return err(Protocol.E_SOURCE_DENIED, message = "tree not readable")
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            log.w(TAG, "folder scan failed", e)
            return err("E_IO", retryable = true, message = "folder scan failed")
        }
        progress.emit("scanning", scan.entries.size, scan.entries.size, force = true)
        if (scan.truncated) log.w(TAG, "folder scan truncated (depth/file limits)")

        summary.picked = scan.entries.size
        val candidates = scan.entries.map { e ->
            Candidate(
                FileMeta(tree, e.name, e.size, e.mtime, e.mime),
                DocumentsContract.buildDocumentUriUsingTree(tree, e.docId).toString(),
                "saf_tree",
            )
        }
        val result = importBatches(candidates, collectionId, summary, emptySet())
        // a brand-new tree grant that kept nothing is released again (03 §15: library.pick releases grants correctly)
        val keptNothing = result is CoreResult.Err ||
            (summary.added == 0 && summary.linkedExisting == 0 && summary.suspectedDup == 0)
        if (!treeWasPersisted && keptNothing) releaseGrants(listOf(tree.toString()))
        return result
    }

    private fun ensureTreePersisted(tree: Uri): Boolean {
        val resolver = ctx.contentResolver
        if (resolver.persistedUriPermissions.any { it.uri == tree && it.isReadPermission }) return true
        return tryPersist(tree)
    }

    // ── shared ──────────────────────────────────────────────────────────────────────────────
    private suspend fun importBatches(
        candidates: List<Candidate>,
        collectionId: Long?,
        summary: Summary,
        newGrants: Set<String>,
    ): CoreResult {
        if (candidates.isEmpty()) return ok(summary.toJson())
        var firstError: CoreResult.Err? = null
        var okBatches = 0
        var done = 0
        progress.emit("adding", 0, candidates.size, force = true)
        for (batch in ImportRules.batches(candidates)) {
            currentCoroutineContext().ensureActive()
            val items = JSONArray()
            batch.forEach { items.put(it.toJson()) }
            val args = JSONObject().put("items", items)
            if (collectionId != null) args.put("collection_id", collectionId)   // passed through unchanged
            when (val r = invoker.invoke("library.import", args)) {
                is CoreResult.Ok -> {
                    okBatches++
                    summary.merge(r.data)
                    releaseRejected(batch, r.data.optJSONArray("rejected"), newGrants)
                }
                is CoreResult.Err -> {
                    if (firstError == null) firstError = r
                    batch.forEach { summary.reject(it.meta.name, r.code) }
                    releaseGrants(batch.filter { it.kind == "saf_doc" && it.uri in newGrants }.map { it.uri })
                }
            }
            done += batch.size
            progress.emit("adding", done, candidates.size)
        }
        progress.emit("adding", done, candidates.size, force = true)
        val failure = firstError
        return if (okBatches == 0 && failure != null) failure else ok(summary.toJson())
    }

    /**
     * Files that Rust reported as rejected (matched by name, only when the name is unique in the batch) lose the grant
     * this call took. Duplicates are never released: their grant already belongs to an existing track.
     */
    private fun releaseRejected(batch: List<Candidate>, rejected: JSONArray?, newGrants: Set<String>) {
        if (rejected == null || rejected.length() == 0 || newGrants.isEmpty()) return
        val names = HashSet<String>()
        for (i in 0 until rejected.length()) rejected.optJSONObject(i)?.optString("name")?.let { names += it }
        val byName = batch.groupBy { it.meta.name }
        val toRelease = names.mapNotNull { n ->
            byName[n]?.singleOrNull()?.takeIf { it.kind == "saf_doc" && it.uri in newGrants }?.uri
        }
        releaseGrants(toRelease)
    }

    private fun releaseGrants(uris: List<String>) {
        for (u in uris) {
            try {
                ctx.contentResolver.releasePersistableUriPermission(Uri.parse(u), Intent.FLAG_GRANT_READ_URI_PERMISSION)
            } catch (e: Exception) {
                log.d(TAG, "release grant failed", e)
            }
        }
    }

    private class FileMeta(val uri: Uri, val name: String, val size: Long, val mtime: Long, val mime: String?)

    private class Candidate(val meta: FileMeta, val uri: String, val kind: String) {
        fun toJson(): JSONObject = jsonOf(
            "uri" to uri, "kind" to kind, "name" to meta.name,
            "size" to meta.size, "mtime" to meta.mtime, "mime" to meta.mime,
        )
    }

    /** `library.pick` reply: all counters are plain numbers (D-S06). */
    private class Summary {
        var picked = 0
        var added = 0
        var duplicateUri = 0
        var suspectedDup = 0
        var linkedExisting = 0
        var staged = 0
        val rejected = JSONArray()

        fun reject(name: String, code: String) {
            rejected.put(jsonOf("name" to name, "code" to code))
        }

        fun merge(data: JSONObject) {
            added += countOf(data.opt("added"))
            duplicateUri += countOf(data.opt("duplicate_uri"))
            suspectedDup += countOf(data.opt("suspected_dup"))
            linkedExisting += countOf(data.opt("linked_existing"))
            val rej = data.optJSONArray("rejected")
            if (rej != null) {
                for (i in 0 until rej.length()) rejected.put(rej.get(i))
            }
        }

        fun toJson(): JSONObject = jsonOf(
            "picked" to picked, "added" to added, "duplicate_uri" to duplicateUri,
            "suspected_dup" to suspectedDup, "rejected" to rejected,
            "staged" to staged, "linked_existing" to linkedExisting,
        )
    }

    private fun queryMeta(uri: Uri): FileMeta {
        val resolver = ctx.contentResolver
        val mime = try {
            resolver.getType(uri)
        } catch (_: Exception) {
            null
        }
        var name: String? = null
        var size = -1L
        var mtime = 0L
        fun read(projection: Array<String>) {
            resolver.query(uri, projection, null, null, null)?.use { c ->
                if (c.moveToFirst()) {
                    name = c.stringOrNull(OpenableColumns.DISPLAY_NAME)
                    size = c.longOrNull(OpenableColumns.SIZE) ?: -1L
                    mtime = c.longOrNull(Document.COLUMN_LAST_MODIFIED) ?: 0L
                }
            }
        }
        try {
            read(arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE, Document.COLUMN_LAST_MODIFIED))
        } catch (_: Exception) {
            try {
                read(arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE))
            } catch (e: Exception) {
                log.w(TAG, "cannot query metadata", e)
            }
        }
        return FileMeta(uri, name ?: (uri.lastPathSegment ?: "unknown"), size, mtime, mime)
    }

    private fun Cursor.stringOrNull(col: String): String? {
        val i = getColumnIndex(col)
        return if (i >= 0 && !isNull(i)) getString(i) else null
    }

    private fun Cursor.longOrNull(col: String): Long? {
        val i = getColumnIndex(col)
        return if (i >= 0 && !isNull(i)) getLong(i) else null
    }

    private companion object {
        const val TAG = "import"
    }
}
