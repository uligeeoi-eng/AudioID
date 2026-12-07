package com.audioid.app.system

import android.os.StatFs
import java.io.File

/** Free-space checks (03 §12): queue start is blocked below 50 MB, W_STORAGE_LOW below 200 MB. */
class StorageGuard(private val dir: File) {
    fun freeBytes(): Long = try {
        StatFs(dir.absolutePath).availableBytes
    } catch (_: Exception) {
        Long.MAX_VALUE
    }

    fun isLow(): Boolean = freeBytes() < LOW_WARNING_BYTES

    companion object {
        const val MIN_FREE_FOR_QUEUE = 50L * 1024 * 1024
        const val LOW_WARNING_BYTES = 200L * 1024 * 1024
    }
}
