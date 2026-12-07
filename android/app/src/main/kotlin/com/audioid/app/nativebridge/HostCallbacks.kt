package com.audioid.app.nativebridge

/** Rust → Kotlin callbacks (00 §8.3a). Implementations MUST NOT throw into native code. */
interface HostCallbacks {
    /** ≥0 = fd (ownership passes to Rust); -1 not found; -2 permission denied; -3 I/O. */
    fun openFd(uri: String): Int

    /** Called from arbitrary Rust threads. Must not block. */
    fun onEvent(json: String)
}
