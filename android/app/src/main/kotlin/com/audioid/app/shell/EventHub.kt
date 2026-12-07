package com.audioid.app.shell

import com.audioid.app.api.CoreEvent
import com.audioid.app.diag.AppLog
import com.audioid.app.nativebridge.NativeEvents
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList

/** Shell-internal consumer of events; works without UI/Activity. Must be quick and non-blocking. */
fun interface InternalEventConsumer {
    fun onEvent(event: CoreEvent)
}

/**
 * Rust events → internal consumers → UI (03 §5.3).
 *  - [dispatch] is called from arbitrary Rust threads and never blocks (unbounded channel).
 *  - One pump coroutine keeps the order.
 *  - latest-wins events are merged into `StateFlow`s; reliable events go to [events] in order, never dropped
 *    (a slow subscriber suspends the pump, events wait in the channel).
 */
class EventHub(
    pumpScope: CoroutineScope,
    private val isVisible: () -> Boolean,
    private val log: AppLog,
    private val clock: () -> Long = System::currentTimeMillis,
) {
    private sealed interface Incoming {
        class Raw(val json: String) : Incoming
        class Local(val event: CoreEvent) : Incoming
    }

    private val inbox = Channel<Incoming>(Channel.UNLIMITED)
    private val consumers = CopyOnWriteArrayList<InternalEventConsumer>()
    private val latestFlows = ConcurrentHashMap<String, MutableStateFlow<CoreEvent?>>()
    private val reliable = MutableSharedFlow<CoreEvent>(extraBufferCapacity = 512, onBufferOverflow = BufferOverflow.SUSPEND)

    val events: SharedFlow<CoreEvent> = reliable.asSharedFlow()

    /** Number of active collectors of [events] (used by [NavigationRelay] to wait for the UI store). */
    val subscriptionCount: StateFlow<Int> get() = reliable.subscriptionCount

    init {
        LATEST_NAMES.forEach { latestFlows[it] = MutableStateFlow(null) }
        pumpScope.launch {
            for (msg in inbox) {
                try {
                    handle(msg)
                } catch (t: kotlinx.coroutines.CancellationException) {
                    throw t
                } catch (t: Throwable) {
                    log.e(TAG, "event handling failed", t)
                }
            }
        }
    }

    fun addConsumer(consumer: InternalEventConsumer) {
        consumers += consumer
    }

    fun latest(name: String): StateFlow<CoreEvent?> = latestFlow(name)

    private fun latestFlow(name: String): MutableStateFlow<CoreEvent?> = latestFlows.getOrPut(name) { MutableStateFlow(null) }

    /** Called by `HostImpl.onEvent` from Rust threads. */
    fun dispatch(json: String) {
        inbox.trySend(Incoming.Raw(json))
    }

    /** Kotlin-generated events (`seq:0`): perm.changed, app.navigate, shell system.warning, import.progress. */
    fun emitLocal(name: String, data: JSONObject) {
        inbox.trySend(Incoming.Local(CoreEvent(name, 0L, clock(), data)))
    }

    private suspend fun handle(msg: Incoming) {
        val event: CoreEvent
        val fromRust: Boolean
        when (msg) {
            is Incoming.Raw -> {
                event = NativeEvents.parse(msg.json) ?: run { log.w(TAG, "dropped malformed event"); return }
                fromRust = true
            }
            is Incoming.Local -> {
                event = msg.event
                fromRust = false
            }
        }
        if (fromRust) {
            for (c in consumers) {
                try {
                    c.onEvent(event)
                } catch (t: Throwable) {
                    log.e(TAG, "internal consumer failed on ${event.name}", t)
                }
            }
        }
        if (event.name in LATEST_NAMES) {
            if (event.name == "listen.level" && !isVisible()) return
            latestFlow(event.name).value = event
        } else {
            reliable.emit(event)   // no subscriber → dropped by SharedFlow; the store recovers via app.snapshot (seq gap)
        }
    }

    companion object {
        private const val TAG = "events"

        val LATEST_NAMES = setOf(
            "queue.state", "queue.progress", "listen.state", "listen.level",
            "index.progress", "import.progress", "pack.progress",
        )
    }
}
