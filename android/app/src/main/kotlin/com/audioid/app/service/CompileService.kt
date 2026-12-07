package com.audioid.app.service

import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import androidx.core.app.ServiceCompat
import com.audioid.app.R
import com.audioid.app.api.CoreEvent
import com.audioid.app.app.AppGraph
import com.audioid.app.app.AppIntents
import com.audioid.app.notify.Channels
import com.audioid.app.shell.Protocol
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Foreground service `dataSync` for the compile queue (03 §8.1, D-10). It only mirrors the queue in a notification
 * and keeps the process alive; the work itself runs in Rust. Stops on `queue.state=idle`; auto-stops 30 min after a pause.
 */
class CompileService : Service() {
    private val graph = AppGraph
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    @Volatile private var foregrounded = false
    @Volatile private var lastStartId = 0
    private val shuttingDown = AtomicBoolean(false)
    @Volatile private var dirty = false
    @Volatile private var processed = 0
    @Volatile private var total = 0
    @Volatile private var paused = false
    private var startedWallMs = 0L
    private var pauseStopJob: Job? = null
    private var powerOff: (() -> Unit)? = null
    private var thermalOff: (() -> Unit)? = null

    override fun onCreate() {
        super.onCreate()
        instance = this
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        lastStartId = startId
        when (intent?.action) {
            ACTION_START -> startForegroundWork()
            ACTION_PAUSE -> scope.launch { graph.services.pauseFromNotification() }
            ACTION_CANCEL -> scope.launch { graph.services.cancelFromNotification() }
            else -> Unit
        }
        if (!foregrounded) stopSelf(startId)   // e.g. a stale notification action after the process was recreated
        return START_NOT_STICKY
    }

    private fun startForegroundWork() {
        if (foregrounded) return
        shuttingDown.set(false)
        startedWallMs = System.currentTimeMillis()
        try {
            ServiceCompat.startForeground(
                this, Channels.ID_COMPILE_FGS, graph.notifications.compile(0, 0, false),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
            )
        } catch (e: Exception) {
            graph.log.e(TAG, "startForeground failed", e)
            return
        }
        foregrounded = true
        powerOff = graph.power.register { connected -> scope.launch { graph.services.onPowerChanged(connected) } }
        thermalOff = graph.thermal.register { level -> scope.launch { graph.services.onThermalChanged(level) } }
        scope.launch { graph.eventHub.latest("queue.state").collect { handleState(it) } }
        scope.launch { ticker() }
    }

    private fun handleState(e: CoreEvent?) {
        if (e == null) return
        val state = e.data.optString("state", "")
        if (state == "idle") {
            // an `idle` older than this service start is a replay from a previous run
            if (e.tsMs >= startedWallMs - STALE_SKEW_MS) shutdown()
            return
        }
        val wasPaused = paused
        processed = e.data.optInt("done", 0) + e.data.optInt("failed", 0) + e.data.optInt("skipped", 0)
        total = e.data.optInt("total", 0)
        paused = state == "paused"

        pauseStopJob?.cancel()
        pauseStopJob = if (paused) scope.launch { delay(PAUSE_AUTOSTOP_MS); shutdown() } else null

        if (wasPaused != paused) render() else dirty = true
    }

    /** Notification refresh ≤ 1/s (03 §8.1); also re-checks free space once a minute. */
    private suspend fun ticker() {
        var n = 0
        while (true) {
            delay(1_000)
            if (dirty) {
                dirty = false
                render()
            }
            if (++n % 60 == 0) graph.warnings.set(Protocol.W_STORAGE_LOW, graph.storage.isLow())
        }
    }

    private fun render() {
        graph.notifier.update(Channels.ID_COMPILE_FGS, graph.notifications.compile(processed, total, paused))
    }

    fun shutdown() {
        if (!shuttingDown.compareAndSet(false, true)) return
        foregrounded = false
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf(lastStartId)
    }

    // ── Android 14/15: FGS time limit ───────────────────────────────────────────────────────
    override fun onTimeout(startId: Int) = handleTimeout()

    override fun onTimeout(startId: Int, fgsType: Int) = handleTimeout()

    /** Must stop quickly or the system raises an ANR (03 §8.1): pause the queue in app scope, alert, stop now. */
    private fun handleTimeout() {
        graph.notifier.alert(getString(R.string.shell_alert_compile_timeout), AppIntents.open(this, "compile"))
        graph.services.onSystemTimeout()
        shutdown()
    }

    override fun onDestroy() {
        instance = null
        powerOff?.invoke()
        thermalOff?.invoke()
        graph.services.onCompileServiceStopped()
        scope.cancel()
        super.onDestroy()
    }

    companion object {
        private const val TAG = "compile"
        private const val STALE_SKEW_MS = 1_000L
        private const val PAUSE_AUTOSTOP_MS = 30L * 60_000L
        const val ACTION_START = "com.audioid.app.action.COMPILE_START"
        const val ACTION_PAUSE = "com.audioid.app.action.COMPILE_PAUSE"
        const val ACTION_CANCEL = "com.audioid.app.action.COMPILE_CANCEL"

        @Volatile
        var instance: CompileService? = null
            private set

        val isActive: Boolean get() = instance?.foregrounded == true

        fun requestStop() {
            instance?.shutdown()
        }
    }
}
