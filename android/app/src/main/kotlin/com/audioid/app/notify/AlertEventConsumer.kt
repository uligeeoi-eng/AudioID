package com.audioid.app.notify

import android.content.Context
import com.audioid.app.R
import com.audioid.app.api.CoreEvent
import com.audioid.app.app.AppIntents
import com.audioid.app.shell.InternalEventConsumer
import com.audioid.app.shell.Protocol
import com.audioid.app.shell.SettingsCache

/**
 * Alert notifications driven by Rust events (03 §5.3 step 2):
 *  - `queue.finished` (if `notify.on_compile_done`) → "Компіляцію завершено: N готово, M помилок";
 *  - `system.warning W_STORAGE_LOW active` (from Rust: the queue was paused for lack of space) → alert.
 * Shell-generated warnings never reach this consumer (the hub feeds consumers with Rust events only).
 */
class AlertEventConsumer(
    private val ctx: Context,
    private val notifier: AndroidNotifier,
    private val settings: SettingsCache,
) : InternalEventConsumer {

    override fun onEvent(event: CoreEvent) {
        when (event.name) {
            "queue.finished" -> if (settings.notifyOnCompileDone) {
                val text = ctx.getString(
                    R.string.shell_alert_compile_done,
                    event.data.optInt("done", 0),
                    event.data.optInt("failed", 0),
                )
                notifier.alert(text, AppIntents.open(ctx, "compile"))
            }
            "system.warning" -> if (event.data.optString("code") == Protocol.W_STORAGE_LOW && event.data.optBoolean("active", false)) {
                notifier.alert(ctx.getString(R.string.shell_alert_storage_low), AppIntents.open(ctx, "library"))
            }
        }
    }
}
