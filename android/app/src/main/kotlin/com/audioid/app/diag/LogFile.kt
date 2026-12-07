package com.audioid.app.diag

import java.io.File
import java.io.IOException
import java.io.OutputStream
import java.text.SimpleDateFormat
import java.util.Locale
import java.util.TimeZone
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/**
 * `filesDir/logs/app.log`, rotation [maxBytes] × [files] (03 §13). Writes happen on a background thread.
 * Level `D` is written only when [debug] is true.
 */
class LogFile(
    private val dir: File,
    private val debug: Boolean,
    private val maxBytes: Long = 1_000_000L,
    private val files: Int = 3,
    private val clock: () -> Long = System::currentTimeMillis,
    private val mirror: ((level: Char, tag: String, msg: String, t: Throwable?) -> Unit)? = null,
) : AppLog {

    private val executor = Executors.newSingleThreadExecutor { r -> Thread(r, "audioid-log").apply { isDaemon = true } }
    private val base = File(dir, "app.log")

    override fun e(tag: String, msg: String, t: Throwable?) = log('E', tag, msg, t)
    override fun w(tag: String, msg: String, t: Throwable?) = log('W', tag, msg, t)
    override fun i(tag: String, msg: String, t: Throwable?) = log('I', tag, msg, t)
    override fun d(tag: String, msg: String, t: Throwable?) {
        if (debug) log('D', tag, msg, t)
    }

    private fun log(level: Char, tag: String, msg: String, t: Throwable?) {
        mirror?.invoke(level, tag, msg, t)
        val line = format(clock(), level, tag, msg, t)
        try {
            executor.execute { append(line) }
        } catch (_: Exception) {
            // executor shut down — drop
        }
    }

    /** Synchronous write used by the crash handler: process may die right after. */
    fun writeNow(level: Char, tag: String, msg: String, t: Throwable?) {
        val line = format(clock(), level, tag, msg, t)
        try {
            executor.submit { append(line) }.get(1, TimeUnit.SECONDS)
        } catch (_: Exception) {
            append(line)
        }
    }

    /** Blocks until all queued lines are on disk (tests, export). */
    fun flush() {
        try {
            executor.submit { }.get(2, TimeUnit.SECONDS)
        } catch (_: Exception) {
        }
    }

    @Synchronized
    private fun append(line: String) {
        try {
            dir.mkdirs()
            if (base.length() + line.length > maxBytes) rotate()
            base.appendText(line, Charsets.UTF_8)
        } catch (_: IOException) {
            // logging must never crash the app
        }
    }

    private fun rotate() {
        // app.log.(files-1) is dropped; app.log.N → app.log.N+1; app.log → app.log.1
        File(dir, "app.log.${files - 1}").delete()
        for (n in files - 2 downTo 1) {
            val src = File(dir, "app.log.$n")
            if (src.exists()) src.renameTo(File(dir, "app.log.${n + 1}"))
        }
        if (files > 1) base.renameTo(File(dir, "app.log.1")) else base.delete()
    }

    /** Archives `app.log*` only (used when the core did not start, 00 §8.6). Returns bytes written. */
    fun zipTo(out: OutputStream): Long {
        flush()
        val counting = CountingOutputStream(out)
        ZipOutputStream(counting).use { zip ->
            val names = listOf("app.log") + (1 until files).map { "app.log.$it" }
            for (name in names) {
                val f = File(dir, name)
                if (!f.isFile) continue
                zip.putNextEntry(ZipEntry(name))
                f.inputStream().use { it.copyTo(zip) }
                zip.closeEntry()
            }
        }
        return counting.count
    }

    private class CountingOutputStream(private val inner: OutputStream) : OutputStream() {
        var count = 0L
            private set

        override fun write(b: Int) {
            inner.write(b); count++
        }

        override fun write(b: ByteArray, off: Int, len: Int) {
            inner.write(b, off, len); count += len
        }

        override fun flush() = inner.flush()
        override fun close() = inner.close()
    }

    companion object {
        internal fun format(tsMs: Long, level: Char, tag: String, msg: String, t: Throwable?): String {
            val fmt = SimpleDateFormat("yyyy-MM-dd'T'HH:mm:ss.SSS'Z'", Locale.US).apply { timeZone = TimeZone.getTimeZone("UTC") }
            val sb = StringBuilder(fmt.format(tsMs)).append(' ').append(level).append('/').append(tag).append(": ").append(msg).append('\n')
            if (t != null) sb.append(t.stackTraceToString()).append('\n')
            return sb.toString()
        }
    }
}
