package com.audioid.app.shell

import com.audioid.app.api.CoreApi
import com.audioid.app.api.CoreEvent
import com.audioid.app.api.CoreResult
import com.audioid.app.api.CoreStartup
import com.audioid.app.diag.AppLog
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import org.json.JSONObject
import kotlin.coroutines.cancellation.CancellationException

/**
 * Implementation of the UI↔shell contract (00 §8.6, 03 §5.1).
 * `call` never throws (except cancellation) and never runs `nCall` on the main thread.
 */
class CoreApiImpl(
    private val router: CommandRouter,
    private val hub: EventHub,
    override val startup: StateFlow<CoreStartup>,
    private val log: AppLog,
    private val routingDispatcher: CoroutineDispatcher,
    private val fastTimeoutMs: Long = Protocol.FAST_TIMEOUT_MS,
) : CoreApi {

    override val events: SharedFlow<CoreEvent> get() = hub.events

    override fun latest(event: String): StateFlow<CoreEvent?> = hub.latest(event)

    override suspend fun call(cmd: String, args: JSONObject): CoreResult {
        // internal commands (00 §8.3a) and unknown names are refused with the same code
        if (!Protocol.isUiCommand(cmd)) return err(Protocol.E_UNKNOWN_CMD, message = "unknown command: $cmd")

        val state = awaitStartup()
        if (state !is CoreStartup.Ready && cmd !in Protocol.ALLOWED_WHEN_FAILED) {
            return err(Protocol.E_INTERNAL, retryable = true, message = "core is not running")
        }
        return try {
            if (Protocol.hasNoTimeout(cmd)) {
                withContext(routingDispatcher) { router.route(cmd, args) }
            } else {
                withTimeoutOrNull(fastTimeoutMs) { withContext(routingDispatcher) { router.route(cmd, args) } }
                    ?: err(Protocol.E_TIMEOUT_UI, retryable = true, message = "UI timeout for $cmd")
            }
        } catch (e: CancellationException) {
            throw e
        } catch (t: Throwable) {
            log.e(TAG, "handler for $cmd failed", t)
            err(Protocol.E_INTERNAL, retryable = true, message = t.javaClass.simpleName)
        }
    }

    private suspend fun awaitStartup(): CoreStartup {
        val current = startup.value
        if (current !is CoreStartup.Starting) return current
        return withTimeoutOrNull(fastTimeoutMs) { startup.first { it !is CoreStartup.Starting } } ?: startup.value
    }

    private companion object {
        const val TAG = "coreapi"
    }
}
