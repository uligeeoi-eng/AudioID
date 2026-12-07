package com.audioid.app.nativebridge

/**
 * Everything in Kotlin depends on this interface, never on JNI directly (03 §4).
 * `NativeCore` = JNI implementation; tests use a fake. Single access point: `AppGraph.core`.
 */
interface Core {
    /** Blocking. Always returns a valid JSON envelope. NEVER call from the main thread. */
    fun call(req: String): String

    /** PCM chunk from the microphone thread. Returns a directive (see [Directive]). */
    fun push(pcm: ShortArray, len: Int, monoMs: Long): Int

    /** Clock tick (≥ every 250 ms), also while the microphone is closed. Returns a directive. */
    fun tick(monoMs: Long): Int

    fun shutdown()
}

/** Directives returned by `nPush`/`nTick` (00 §8.3a). */
object Directive {
    const val NONE = 0
    const val MIC_OFF = 1
    const val MIC_ON = 2
    const val STOP = 3
}
