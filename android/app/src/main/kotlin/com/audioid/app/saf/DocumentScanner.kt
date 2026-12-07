package com.audioid.app.saf

import android.content.ContentResolver
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document

data class Child(val docId: String, val name: String, val mime: String?, val size: Long, val mtime: Long) {
    val isDir: Boolean get() = mime == Document.MIME_TYPE_DIR
}

data class DocEntry(val docId: String, val name: String, val size: Long, val mtime: Long, val mime: String?)

data class ScanResult(val entries: List<DocEntry>, val truncated: Boolean)

/** Lists the children of one directory. Abstracted so the BFS can be tested on the JVM. */
fun interface ChildSource {
    fun children(parentDocId: String): List<Child>
}

/**
 * BFS over a SAF tree (03 §6.3): depth ≤ [maxDepth], files ≤ [maxFiles], cancellable.
 * Root has depth 0; directories deeper than [maxDepth] are not entered. Only MP3 files are returned.
 */
class DocumentScanner(
    private val source: ChildSource,
    private val maxDepth: Int = 8,
    private val maxFiles: Int = 20_000,
) {
    fun scan(
        rootDocId: String,
        isCancelled: () -> Boolean = { false },
        onFound: (Int) -> Unit = {},
    ): ScanResult {
        val out = ArrayList<DocEntry>()
        val queue = ArrayDeque<Pair<String, Int>>()
        queue.addLast(rootDocId to 0)
        var truncated = false
        while (queue.isNotEmpty()) {
            if (isCancelled()) break
            val (dir, depth) = queue.removeFirst()
            for (c in source.children(dir)) {
                if (c.isDir) {
                    if (depth + 1 <= maxDepth) queue.addLast(c.docId to depth + 1) else truncated = true
                } else if (Mp3Filter.accept(c.name, c.mime)) {
                    if (out.size >= maxFiles) return ScanResult(out, truncated = true)
                    out += DocEntry(c.docId, c.name, c.size, c.mtime, c.mime)
                    onFound(out.size)
                }
            }
        }
        return ScanResult(out, truncated)
    }
}

/** `ContentResolver.query` over `buildChildDocumentsUriUsingTree` — faster than DocumentFile (03 §6.3). */
class ContentResolverChildSource(
    private val resolver: ContentResolver,
    private val treeUri: Uri,
) : ChildSource {
    override fun children(parentDocId: String): List<Child> {
        val uri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentDocId)
        val projection = arrayOf(
            Document.COLUMN_DOCUMENT_ID, Document.COLUMN_DISPLAY_NAME, Document.COLUMN_MIME_TYPE,
            Document.COLUMN_SIZE, Document.COLUMN_LAST_MODIFIED,
        )
        val out = ArrayList<Child>()
        resolver.query(uri, projection, null, null, null)?.use { c ->
            while (c.moveToNext()) {
                out += Child(
                    docId = c.getString(0) ?: continue,
                    name = c.getString(1) ?: "",
                    mime = c.getString(2),
                    size = if (c.isNull(3)) 0L else c.getLong(3),
                    mtime = if (c.isNull(4)) 0L else c.getLong(4),
                )
            }
        }
        return out
    }
}
