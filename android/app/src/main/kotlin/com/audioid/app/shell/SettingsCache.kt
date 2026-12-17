package com.audioid.app.shell

import com.audioid.app.api.CoreEvent
import com.audioid.app.api.CoreResult
import org.json.JSONObject

/**
 * The only two settings Kotlin needs (03 §4): `compile.only_charging`, `notify.on_compile_done`.
 * Loaded from `settings.get`, kept fresh by `settings.changed`. Rust stays the owner.
 */
class SettingsCache(private val invoker: CoreInvoker) : InternalEventConsumer {
    @Volatile var compileOnlyCharging = false
        private set
    @Volatile var notifyOnCompileDone = false
        private set
    /** Temporary, test/mic-compare only. */
    @Volatile var micVoice = false
        private set
    @Volatile private var loaded = false

    suspend fun ensureLoaded() {
        if (!loaded) refresh()
    }

    suspend fun refresh() {
        val r = invoker.invoke("settings.get")
        if (r is CoreResult.Ok) {
            apply(r.data.optJSONObject("values"))
            loaded = true
        }
    }

    override fun onEvent(event: CoreEvent) {
        if (event.name == "settings.changed") apply(event.data.optJSONObject("values"))
    }

    private fun apply(values: JSONObject?) {
        if (values == null) return
        if (values.has("compile.only_charging")) compileOnlyCharging = values.optBoolean("compile.only_charging", false)
        if (values.has("listen.mic_voice")) micVoice = values.optBoolean("listen.mic_voice", false)
        if (values.has("notify.on_compile_done")) notifyOnCompileDone = values.optBoolean("notify.on_compile_done", false)
    }
}
