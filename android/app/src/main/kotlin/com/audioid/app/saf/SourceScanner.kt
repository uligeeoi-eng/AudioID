package com.audioid.app.saf

import android.content.Context
import android.net.Uri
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

/**
 * `library.scan_sources` (03 §6.4): pages through `library.list_sources`, checks every source on the
 * Android side and reports back with `library.apply_source_scan`. Rust decides what "changed/missing" means.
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
            while (true) {
                val page = invoker.invoke("library.list_sources", jsonOf("after_id" to after, "limit" to PAGE))
                if (page !is CoreResult.Ok) return page
                val items = page.data.optJSONArray("items") ?: JSONArray()
                val results = withContext(Dispatchers.IO) { probeAll(items) }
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

    private fun probeAll(items: JSONArray): JSONArray {
        val out = JSONArray()
        for (i in 0 until items.length()) out.put(probe(items.getJSONObject(i)))
        return out
    }

    private fun probe(item: JSONObject): JSONObject {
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
    }
}
