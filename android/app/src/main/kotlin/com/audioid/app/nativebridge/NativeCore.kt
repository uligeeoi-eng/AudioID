package com.audioid.app.nativebridge

/**
 * JNI implementation of [Core]. The `external` methods are INSTANCE methods of this Kotlin `object`
 * (no @JvmStatic), so the native symbols are `Java_com_audioid_app_nativebridge_NativeCore_n*`
 * and receive a `jobject` as the second argument (see docs/DECISIONS_LOG.md, D-S03).
 */
object NativeCore : Core {
    @Volatile private var loaded = false
    @Volatile private var loadError: Throwable? = null

    /** Loads `libaudioid_jni.so` once. Returns null on success, otherwise the failure (no exception escapes). */
    @Synchronized
    fun load(): Throwable? {
        if (!loaded && loadError == null) {
            try {
                System.loadLibrary("audioid_jni")
                loaded = true
            } catch (t: Throwable) {
                loadError = t
            }
        }
        return loadError
    }

    /** 0 = ok. */
    external fun nInit(configJson: String, host: HostCallbacks): Int

    /** Blocking; always returns a valid JSON envelope. */
    external fun nCall(requestJson: String): String

    /** Directive 0..3. */
    external fun nPush(pcm: ShortArray, len: Int, monoMs: Long): Int
    external fun nTick(monoMs: Long): Int
    external fun nShutdown()

    override fun call(req: String): String = nCall(req)
    override fun push(pcm: ShortArray, len: Int, monoMs: Long): Int = nPush(pcm, len, monoMs)
    override fun tick(monoMs: Long): Int = nTick(monoMs)
    override fun shutdown() = nShutdown()
}
