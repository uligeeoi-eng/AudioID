package com.audioid.app.saf

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import android.provider.OpenableColumns
import com.audioid.app.api.CoreResult
import com.audioid.app.diag.AppLog
import com.audioid.app.shell.CoreInvoker
import com.audioid.app.shell.Protocol
import com.audioid.app.shell.err
import com.audioid.app.shell.jsonOf
import com.audioid.app.shell.ok
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/** `content://a/tree/<id>` for a document URI made by `buildDocumentUriUsingTree`; null for a single-file URI. */
internal fun treePrefix(uri: String): String? {
    val tree = uri.indexOf("/tree/")
    if (tree < 0) return null
    val doc = uri.indexOf("/document/", tree)
    return if (doc < 0) null else uri.substring(0, doc)
}

/**
 * Size and mtime from a folder listing. The listing puts 0 where the provider gave nothing, so 0 keeps the
 * stored value; otherwise the whole library would look "changed" on a provider without sizes.
 */
internal fun mergeListed(storedSize: Long, storedMtime: Long, e: DocEntry): Pair<Long, Long> =
    (if (e.size > 0L) e.size else storedSize) to (if (e.mtime > 0L) e.mtime else storedMtime)

/**
 * `library.scan_sources` (03 §6.4): pages through `library.list_sources`, checks every source on the
 * Android side and reports back with `library.apply_source_scan`. Rust decides what "changed/missing" means.
 *
 * Files of a folder library are looked up in one listing of their tree per scan (one provider call per
 * directory) instead of one provider call per file; a file the listing does not show is probed on its own.
 */
class SourceScanner(
    private val ctx: Context,
    private val invoker: CoreInvoker,
    private val log: AppLog,
) {
    private val lock = Mutex()

    suspend fun scan(): CoreResult {
        if (!lock.tryLock()) return err(Protocol.E_BUSY, retryable = true, message = "source scan already running")
        try {
            var after = 0L
            var checked = 0
            var missing = 0
            var changed = 0
            val listings = HashMap<String, Map<String, DocEntry>?>()
            while (true) {
                val page = invoker.invoke("library.list_sources", jsonOf("after_id" to after, "limit" to PAGE))
                if (page !is CoreResult.Ok) return page
                val items = page.data.optJSONArray("items") ?: JSONArray()
                val results = withContext(Dispatchers.IO) { probeAll(items, listings) }
                if (results.length() > 0) {
                    val applied = invoker.invoke("library.apply_source_scan", jsonOf("items" to results))
                    if (applied !is CoreResult.Ok) return applied
                    checked += applied.data.optInt("checked", 0)
                    missing += applied.data.optInt("missing", 0)
                    changed += applied.data.optInt("changed", 0)
                }
                if (!page.data.has("next_after_id") || page.data.isNull("next_after_id")) break
                after = page.data.getLong("next_after_id")
            }
            return ok(jsonOf("checked" to checked, "missing" to missing, "changed" to changed))
        } finally {
            lock.unlock()
        }
    }

    private fun probeAll(items: JSONArray, listings: MutableMap<String, Map<String, DocEntry>?>): JSONArray {
        listTreesWithManyItems(items, listings)
        val out = JSONArray()
        for (i in 0 until items.length()) out.put(probe(items.getJSONObject(i), listings))
        return out
    }

    /** Lists each tree that has [TREE_LIST_MIN]+ items on this page, once per scan; a failed listing is remembered as null. */
    private fun listTreesWithManyItems(items: JSONArray, listings: MutableMap<String, Map<String, DocEntry>?>) {
        val perTree = HashMap<String, Int>()
        for (i in 0 until items.length()) {
            val o = items.getJSONObject(i)
            if (o.optString("kind", "") == "staged") continue
            val prefix = treePrefix(o.getString("uri")) ?: continue
            if (prefix !in listings) perTree[prefix] = (perTree[prefix] ?: 0) + 1
        }
        for ((prefix, n) in perTree) if (n >= TREE_LIST_MIN) listings[prefix] = listTree(prefix)
    }

    private fun listTree(prefix: String): Map<String, DocEntry>? = try {
        val tree = Uri.parse(prefix)
        val found = DocumentScanner(ContentResolverChildSource(ctx.contentResolver, tree))
            .scan(DocumentsContract.getTreeDocumentId(tree))
        found.entries.associateBy { DocumentsContract.buildDocumentUriUsingTree(tree, it.docId).toString() }
    } catch (e: Exception) {
        log.d(TAG, "tree listing failed, probing files one by one", e)
        null
    }

    private fun probe(item: JSONObject, listings: Map<String, Map<String, DocEntry>?>): JSONObject {
        val id = item.getLong("id")
        val uri = item.getString("uri")
        val storedSize = item.optLong("size_bytes", 0L)
        val storedMtime = item.optLong("mtime_ms", 0L)
        val kind = item.optString("kind", "")

        if (kind == "staged") {
            // the private copy is immutable: keep the stored mtime so a copy is never reported as "changed"
            val f = File(uri)
            return jsonOf("id" to id, "exists" to f.exists(), "size" to (if (f.exists()) f.length() else storedSize), "mtime" to storedMtime)
        }
        val listed = treePrefix(uri)?.let { listings[it] }?.get(uri)
        if (listed != null) {
            val (size, mtime) = mergeListed(storedSize, storedMtime, listed)
            return jsonOf("id" to id, "exists" to true, "size" to size, "mtime" to mtime)
        }
        return try {
            val projection = arrayOf(OpenableColumns.SIZE, Document.COLUMN_LAST_MODIFIED)
            val cursor = ctx.contentResolver.query(Uri.parse(uri), projection, null, null, null)
            if (cursor == null) {
                jsonOf("id" to id, "exists" to false, "size" to storedSize, "mtime" to storedMtime)
            } else {
                cursor.use { c ->
                    if (!c.moveToFirst()) {
                        jsonOf("id" to id, "exists" to false, "size" to storedSize, "mtime" to storedMtime)
                    } else {
                        val si = c.getColumnIndex(OpenableColumns.SIZE)
                        val mi = c.getColumnIndex(Document.COLUMN_LAST_MODIFIED)
                        val size = if (si >= 0 && !c.isNull(si)) c.getLong(si) else storedSize
                        val mtime = if (mi >= 0 && !c.isNull(mi)) c.getLong(mi) else storedMtime
                        jsonOf("id" to id, "exists" to true, "size" to size, "mtime" to mtime)
                    }
                }
            }
        } catch (e: Exception) {
            // FileNotFoundException / SecurityException / IllegalArgumentException (provider gone) → not available
            log.d(TAG, "source not available: id=$id", e)
            jsonOf("id" to id, "exists" to false, "size" to storedSize, "mtime" to storedMtime)
        }
    }

    private companion object {
        const val TAG = "scan"
        const val PAGE = 500
        const val TREE_LIST_MIN = 50
    }
}
