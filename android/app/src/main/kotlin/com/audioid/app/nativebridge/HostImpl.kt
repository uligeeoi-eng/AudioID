package com.audioid.app.nativebridge

import android.content.ContentResolver
import android.net.Uri
import android.os.ParcelFileDescriptor
import com.audioid.app.diag.AppLog
import java.io.File
import java.io.FileNotFoundException

/**
 * Rust → Kotlin callbacks (03 §4). `openFd` returns a detached fd whose ownership passes to Rust.
 * No exception may cross the JNI boundary.
 */
class HostImpl(
    private val resolver: ContentResolver,
    private val sink: (String) -> Unit,
    private val log: AppLog,
) : HostCallbacks {

    override fun openFd(uri: String): Int = try {
        val pfd: ParcelFileDescriptor? =
            if (uri.startsWith("/")) {
                ParcelFileDescriptor.open(File(uri), ParcelFileDescriptor.MODE_READ_ONLY)
            } else {
                resolver.openFileDescriptor(Uri.parse(uri), "r")
            }
        if (pfd == null) {
            log.d(TAG, "openFd: provider returned null for $uri")
            ERR_IO
        } else {
            pfd.detachFd()
        }
    } catch (e: FileNotFoundException) {
        log.d(TAG, "openFd: not found $uri", e)
        ERR_NOT_FOUND
    } catch (e: SecurityException) {
        log.d(TAG, "openFd: denied $uri", e)
        ERR_DENIED
    } catch (e: Throwable) {
        log.d(TAG, "openFd: I/O $uri", e)
        ERR_IO
    }

    override fun onEvent(json: String) {
        try {
            sink(json)
        } catch (_: Throwable) {
            // must never throw into native code
        }
    }

    private companion object {
        const val TAG = "host"
        const val ERR_NOT_FOUND = -1
        const val ERR_DENIED = -2
        const val ERR_IO = -3
    }
}
