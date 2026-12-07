package com.audioid.app.shell

import com.audioid.app.api.CoreResult
import com.audioid.app.diag.AppLog
import com.audioid.app.nativebridge.Core
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicLong

/**
 * The only place that wraps a command into the Kotlin→Rust envelope and runs `nCall`.
 * `nCall` never runs on the caller's thread: fast commands use `native-fast`, slow ones `native-long` (03 §4).
 */
class CoreInvoker(
    private val core: Core,
    private val fastDispatcher: CoroutineDispatcher,
    private val longDispatcher: CoroutineDispatcher,
    private val log: AppLog,
    private val ids: AtomicLong = AtomicLong(0),
) {
    suspend fun invoke(
        cmd: String,
        args: JSONObject = JSONObject(),
        useLong: Boolean = Protocol.isLong(cmd),
    ): CoreResult = withContext(if (useLong) longDispatcher else fastDispatcher) {
        val id = ids.incrementAndGet()
        val raw = try {
            core.call(Protocol.buildRequest(id, cmd, args))
        } catch (t: Throwable) {
            log.e(TAG, "nCall threw for $cmd", t)
            return@withContext Protocol.internalError("native call failed: ${t.javaClass.simpleName}")
        }
        Protocol.parseResponse(raw, id)
    }

    private companion object {
        const val TAG = "invoker"
    }
}
