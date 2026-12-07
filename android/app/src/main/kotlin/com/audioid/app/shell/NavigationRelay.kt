package com.audioid.app.shell

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import java.util.concurrent.atomic.AtomicReference

/**
 * `app.navigate` (03 §11): holds the last undelivered request until the UI store subscribes to `events`
 * (e.g. a notification tap that cold-starts the process), then emits it once.
 */
class NavigationRelay(private val hub: EventHub, scope: CoroutineScope) {
    private val pending = AtomicReference<String?>(null)

    init {
        scope.launch {
            hub.subscriptionCount.collect { if (it > 0) deliver() }
        }
    }

    fun request(screen: String) {
        if (screen !in Protocol.SCREENS) return
        pending.set(screen)
        if (hub.subscriptionCount.value > 0) deliver()
    }

    private fun deliver() {
        val screen = pending.getAndSet(null) ?: return
        hub.emitLocal("app.navigate", jsonOf("screen" to screen))
    }
}
