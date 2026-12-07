package com.audioid.app.ui.screens.listen

import androidx.lifecycle.ViewModel
import androidx.lifecycle.viewModelScope
import com.audioid.app.api.CoreResult
import com.audioid.app.ui.model.HistoryRow
import com.audioid.app.ui.model.ListenRun
import com.audioid.app.ui.model.Match
import com.audioid.app.ui.model.jsonOf
import com.audioid.app.ui.model.objects
import com.audioid.app.ui.store.AppStore
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** Sheets of the start flow (01 §6.4). */
enum class ListenPrompt { None, MicExplain, MicBlocked, NoIndex, NotificationHint }

/**
 * Listen area (also hosts the former "Головна" content: stats, queue mini-progress, last recognition).
 * Start flow: mic permission -> (first run) notification hint -> `listen.start`.
 */
class ListenViewModel(private val store: AppStore) : ViewModel() {
    private val _prompt = MutableStateFlow(ListenPrompt.None)
    val prompt: StateFlow<ListenPrompt> = _prompt.asStateFlow()

    private val _busy = MutableStateFlow(false)
    /** True while a start/stop command is in flight: the button ignores taps (no duplicate commands). */
    val busy: StateFlow<Boolean> = _busy.asStateFlow()

    private val _session = MutableStateFlow<List<Match>>(emptyList())
    /** Last 5 recognitions of this session. */
    val session: StateFlow<List<Match>> = _session.asStateFlow()

    private val _last = MutableStateFlow<HistoryRow?>(null)
    /** "Останнє розпізнавання": `history.list{limit:1}`. */
    val lastHistory: StateFlow<HistoryRow?> = _last.asStateFlow()

    private var notificationHintShown = false   // in-memory only: UI must not persist anything (01 MUST NOT)

    init {
        viewModelScope.launch {
            store.state.map { it.lastMatch }.filterNotNull().distinctUntilChanged { a, b -> a.historyId == b.historyId }
                .collect { m -> _session.update { (listOf(m) + it).take(5) } }
        }
        viewModelScope.launch {
            store.state.map { it.historyRev }.distinctUntilChanged().collect { loadLast() }
        }
    }

    private suspend fun loadLast() {
        val r = store.call("history.list", jsonOf("offset" to 0, "limit" to 1), report = false)
        if (r is CoreResult.Ok) _last.value = r.data.optJSONArray("rows").objects().firstOrNull()?.let(HistoryRow::fromJson)
    }

    /** Big round button. */
    fun toggle() {
        if (_busy.value) return
        when (store.state.value.listen.state) {
            ListenRun.Idle, ListenRun.Error -> startFlow()
            ListenRun.Listening, ListenRun.Cooldown -> command("listen.stop")
            ListenRun.Preparing, ListenRun.Stopping -> Unit
        }
    }

    /** Banner "Відновити" and the like. */
    fun startFlow() {
        val s = store.state.value
        if (!s.perms.recordAudio) { _prompt.value = ListenPrompt.MicExplain; return }
        if (s.androidApi >= 33 && !s.perms.notifications && !notificationHintShown) {
            notificationHintShown = true
            _prompt.value = ListenPrompt.NotificationHint
            return
        }
        command("listen.start")
    }

    private fun command(cmd: String) {
        _busy.value = true
        viewModelScope.launch {
            try {
                val r = store.call(cmd, report = false)
                if (r is CoreResult.Err) when (r.code) {
                    "E_INDEX_EMPTY" -> _prompt.value = ListenPrompt.NoIndex
                    "E_PERMISSION" -> _prompt.value = ListenPrompt.MicExplain
                    else -> store.report(r) { if (cmd == "listen.start") startFlow() }
                }
            } finally { _busy.value = false }
        }
    }

    // ---- prompt actions ----
    fun allowMic() {
        viewModelScope.launch {
            _prompt.value = ListenPrompt.None
            val r = store.requestPermission("record_audio")
            if (r is CoreResult.Ok) {
                if (r.data.optBoolean("granted")) startFlow()
                else if (r.data.optBoolean("permanently_denied")) _prompt.value = ListenPrompt.MicBlocked
            } else if (r is CoreResult.Err) store.report(r)
        }
    }

    fun allowNotifications() {
        viewModelScope.launch {
            _prompt.value = ListenPrompt.None
            store.requestPermission("notifications")
            command("listen.start")
        }
    }

    fun skipNotifications() { _prompt.value = ListenPrompt.None; command("listen.start") }
    fun openAppSettings() { _prompt.value = ListenPrompt.None; viewModelScope.launch { store.openSystemSettings("app") } }
    fun dismissPrompt() { _prompt.value = ListenPrompt.None }

    // ---- banners ----
    fun requestMicFromBanner() { _prompt.value = ListenPrompt.MicExplain }
    fun openBatterySettings() { viewModelScope.launch { store.openSystemSettings("battery") } }
    fun openNotificationSettings() { viewModelScope.launch { store.openSystemSettings("notifications") } }
}
