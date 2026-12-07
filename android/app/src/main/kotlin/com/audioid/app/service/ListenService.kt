package com.audioid.app.service

import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import android.os.Process
import android.os.SystemClock
import androidx.core.app.ServiceCompat
import com.audioid.app.R
import com.audioid.app.api.CoreResult
import com.audioid.app.app.AppGraph
import com.audioid.app.app.AppIntents
import com.audioid.app.audio.MicController
import com.audioid.app.notify.Channels
import com.audioid.app.shell.Protocol
import com.audioid.app.shell.err
import com.audioid.app.shell.errState
import com.audioid.app.shell.jsonOf
import com.audioid.app.shell.ok
import com.audioid.app.system.WakeLockHolder
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Foreground service `microphone` (03 §8.2, D-10). Started ONLY from a visible UI (00 §11), `START_NOT_STICKY`:
 * after a process kill nothing restarts by itself (W4). All Rust calls are made off the main thread.
 */
class ListenService : Service() {
    private val graph = AppGraph
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    @Volatile private var preparing = false
    @Volatile private var sessionActive = false
    @Volatile private var cancelRequested = false
    @Volatile private var lastStartId = 0
    private val stopStarted = AtomicBoolean(false)
    private val stopResult = CompletableDeferred<CoreResult>()

    private var mic: MicController? = null
    private var wake: WakeLockHolder? = null
    private var stateJob: Job? = null
    private var thermalOff: (() -> Unit)? = null
    private var startedWallMs = 0L
    @Volatile private var lastLabel: String? = null
    @Volatile private var thermalWarned = false

    val isRunningOrPreparing: Boolean get() = preparing || sessionActive

    override fun onCreate() {
        super.onCreate()
        instance = this
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        lastStartId = startId
        when (intent?.action) {
            ACTION_START -> beginSession()
            ACTION_STOP -> requestStop()
            else -> if (!isRunningOrPreparing) stopSelf(startId)
        }
        return START_NOT_STICKY   // W4: no self-resurrection; the UI offers "Resume"
    }

    /** Task removal does not stop listening (03 §8.2). */
    override fun onTaskRemoved(rootIntent: Intent?) = Unit

    override fun onDestroy() {
        instance = null
        if (isRunningOrPreparing && stopStarted.compareAndSet(false, true)) {
            // killed by the system while active: best-effort cleanup off the main thread
            val m = mic
            wake?.release()
            graph.appScope.launch {
                m?.stop()
                graph.invoker.invoke("listen.stop")
                graph.services.onListenStopped(ok())
            }
        }
        scope.cancel()
        super.onDestroy()
    }

    // ── start ───────────────────────────────────────────────────────────────────────────────
    private fun beginSession() {
        if (isRunningOrPreparing) return
        preparing = true
        cancelRequested = false
        stopStarted.set(false)
        startedWallMs = System.currentTimeMillis()

        val label = getString(R.string.shell_listen_preparing)
        try {
            ServiceCompat.startForeground(
                this, Channels.ID_LISTEN_FGS, graph.notifications.listen(label),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE,
            )
        } catch (e: Exception) {
            graph.log.e(TAG, "startForeground failed", e)
            preparing = false
            graph.services.completeListenStart(errState("fgs_not_allowed"))
            stopSelf(lastStartId)
            return
        }
        lastLabel = label
        wake = WakeLockHolder(this).also { it.acquire() }
        stateJob = scope.launch { observeState() }
        scope.launch { runStart() }
    }

    private suspend fun runStart() {
        val started = graph.invoker.invoke("listen.start", JSONObject(), true)   // may build the index
        if (started is CoreResult.Err) {
            failStart(started)
            return
        }
        if (cancelRequested || stopStarted.get()) {
            graph.services.completeListenStart(doStop())
            return
        }
        val controller = MicController(
            sourceFactory = { graph.pcmSourceFactory(applicationContext) { silenced -> scope.launch { onSilenced(silenced) } } },
            core = graph.core,
            clock = { SystemClock.elapsedRealtime() },
            log = graph.log,
            onStopRequested = { scope.launch { doStop() } },
            onFatal = { scope.launch { onMicFatal() } },
            onTick = { wake?.renewIfDue() },
            prioritize = { Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO) },
        )
        if (!controller.start()) {
            graph.invoker.invoke("listen.stop")
            failStart(err(Protocol.E_MIC_UNAVAILABLE, retryable = true, message = "microphone did not open"))
            return
        }
        mic = controller
        sessionActive = true
        preparing = false
        thermalOff = graph.thermal.register { level -> scope.launch { onThermal(level.isSevere) } }
        graph.services.completeListenStart(started)
        if (cancelRequested) doStop()
    }

    private fun failStart(error: CoreResult.Err) {
        graph.services.completeListenStart(error)
        releaseResources()
        sessionActive = false
        preparing = false
        stopStarted.set(true)
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        graph.services.onListenStopped(ok())
        stopResult.complete(ok())
        stopSelf(lastStartId)
    }

    // ── stop ────────────────────────────────────────────────────────────────────────────────
    /** Thread-safe. During `preparing` the stop is applied right after `listen.start` returns (03 §8.2). */
    fun requestStop() {
        if (preparing && !sessionActive) {
            cancelRequested = true
            return
        }
        scope.launch { doStop() }
    }

    /** Idempotent: microphone → `listen.stop` → wake lock → foreground off → stopSelf. */
    private suspend fun doStop(): CoreResult {
        if (!stopStarted.compareAndSet(false, true)) return stopResult.await()
        mic?.stop()
        mic = null
        val r = graph.invoker.invoke("listen.stop")
        releaseResources()
        sessionActive = false
        preparing = false
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        graph.services.onListenStopped(r)
        stopResult.complete(r)
        stopSelf(lastStartId)
        return r
    }

    private fun releaseResources() {
        stateJob?.cancel()
        stateJob = null
        thermalOff?.invoke()
        thermalOff = null
        wake?.release()
        wake = null
    }

    // ── events ──────────────────────────────────────────────────────────────────────────────
    private suspend fun observeState() {
        graph.eventHub.latest("listen.state").filterNotNull().collect { e ->
            if (e.tsMs < startedWallMs - STALE_SKEW_MS) return@collect   // replayed value from a previous session
            val state = e.data.optString("state", "")
            if (state == "error") {
                val code = e.data.optJSONObject("error")?.optString("code", "")
                scope.launch { onListenError(code) }
            } else {
                labelFor(state)?.let { updateNotification(it) }
            }
        }
    }

    private fun labelFor(state: String): String? = when (state) {
        "preparing" -> getString(R.string.shell_listen_preparing)
        "listening" -> getString(R.string.shell_listen_active)
        "cooldown" -> getString(R.string.shell_listen_paused)
        else -> null
    }

    /** Only when the state label changes (03 §8.2). */
    private fun updateNotification(label: String) {
        if (label == lastLabel) return
        lastLabel = label
        graph.notifier.update(Channels.ID_LISTEN_FGS, graph.notifications.listen(label))
    }

    private suspend fun onListenError(code: String?) {
        val text = if (code == Protocol.E_MIC_UNAVAILABLE) R.string.shell_alert_listen_mic else R.string.shell_alert_listen_error
        graph.notifier.alert(getString(text), AppIntents.resumeListen(this))
        doStop()
    }

    private suspend fun onMicFatal() {
        graph.notifier.alert(getString(R.string.shell_alert_listen_mic), AppIntents.resumeListen(this))
        doStop()
    }

    private suspend fun onSilenced(active: Boolean) {
        graph.invoker.invoke("listen.host_warning", jsonOf("code" to Protocol.W_MIC_SILENCED, "active" to active))
    }

    private suspend fun onThermal(severe: Boolean) {
        if (severe == thermalWarned) return
        thermalWarned = severe
        graph.invoker.invoke("listen.host_warning", jsonOf("code" to Protocol.W_THERMAL, "active" to severe))
    }

    companion object {
        private const val TAG = "listen"
        private const val STALE_SKEW_MS = 1_000L
        const val ACTION_START = "com.audioid.app.action.LISTEN_START"
        const val ACTION_STOP = "com.audioid.app.action.LISTEN_STOP"

        @Volatile
        var instance: ListenService? = null
            private set
    }
}
