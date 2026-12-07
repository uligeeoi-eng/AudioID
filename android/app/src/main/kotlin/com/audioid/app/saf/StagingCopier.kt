package com.audioid.app.saf

import android.content.Context
import android.net.Uri
import java.io.File
import java.io.IOException
import java.util.UUID
import java.util.concurrent.CancellationException

/** Stream-copies a SAF file into `filesDir/staging/<uuid>.mp3` via `.tmp` + rename (03 §6.3). Blocking: call on IO. */
class StagingCopier(private val ctx: Context) {
    val dir: File = File(ctx.filesDir, "staging")

    fun usedBytes(): Long =
        dir.listFiles()?.filter { it.isFile && !it.name.endsWith(".tmp") }?.sumOf { it.length() } ?: 0L

    /** Unfinished copies from an interrupted import. */
    fun deleteTmp() {
        dir.listFiles()?.filter { it.name.endsWith(".tmp") }?.forEach { it.delete() }
    }

    fun copy(uri: Uri, isCancelled: () -> Boolean): File {
        dir.mkdirs()
        val id = UUID.randomUUID().toString()
        val tmp = File(dir, "$id.mp3.tmp")
        val dst = File(dir, "$id.mp3")
        try {
            val input = ctx.contentResolver.openInputStream(uri) ?: throw IOException("provider returned no stream")
            input.use { ins ->
                tmp.outputStream().use { out ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        if (isCancelled()) throw CancellationException("staging cancelled")
                        val n = ins.read(buf)
                        if (n < 0) break
                        out.write(buf, 0, n)
                    }
                }
            }
            if (!tmp.renameTo(dst)) throw IOException("rename failed")
        } catch (t: Throwable) {
            tmp.delete()
            throw t
        }
        return dst
    }

    /** Deletes a path reported by Rust (`staged_paths`) only if it really is inside the staging directory. */
    fun deleteIfStaged(path: String): Boolean {
        val f = File(path)
        val inside = try {
            f.canonicalFile.parentFile == dir.canonicalFile
        } catch (_: IOException) {
            false
        }
        return inside && f.delete()
    }
}
