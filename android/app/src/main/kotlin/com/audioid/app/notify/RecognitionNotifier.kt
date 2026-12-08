package com.audioid.app.notify

import com.audioid.app.api.CoreEvent
import com.audioid.app.diag.AppLog
import com.audioid.app.shell.InternalEventConsumer
import com.audioid.app.shell.Protocol
import com.audioid.app.system.WarningCenter
import java.util.concurrent.atomic.AtomicInteger

/** Shows one recognition notification. The Android implementation builds it with the file name as its text. */
fun interface RecognitionPoster {
    fun show(id: Int, title: String)
}

/** Ring of 10 ids 1100..1109: a new recognition takes the next id and replaces the oldest (03 §9). */
class RecognitionRing(private val size: Int = 10, private val base: Int = Channels.ID_RECOGNITION_BASE) {
    private val counter = AtomicInteger(0)
    fun next(): Int = base + Math.floorMod(counter.getAndIncrement(), size)
}

/**
 * `listen.match` with `notify=true` → notification whose body text is EXACTLY `name` (D-22).
 * Works without UI. If notifications are disabled: show nothing and raise W_NOTIF_DENIED once.
 */
class RecognitionNotifier(
    private val poster: RecognitionPoster,
    private val notificationsEnabled: () -> Boolean,
    private val warnings: WarningCenter,
    private val log: AppLog,
    private val ring: RecognitionRing = RecognitionRing(),
) : InternalEventConsumer {

    override fun onEvent(event: CoreEvent) {
        if (event.name != "listen.match") return
        if (!event.data.optBoolean("notify", false)) return
        val name = event.data.optString("name", "")
        if (name.isEmpty()) {
            log.w(TAG, "listen.match without name")
            return
        }
        if (!notificationsEnabled()) {
            warnings.set(Protocol.W_NOTIF_DENIED, true)
            return
        }
        poster.show(ring.next(), name)
    }

    private companion object {
        const val TAG = "recognition"
    }
}
