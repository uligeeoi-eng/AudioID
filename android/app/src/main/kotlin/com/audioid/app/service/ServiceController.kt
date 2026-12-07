package com.audioid.app.service

import android.content.Context
import android.content.Intent
import androidx.core.content.ContextCompat
import com.audioid.app.api.CoreResult
import com.audioid.app.diag.AppLog
import com.audioid.app.shell.CoreInvoker
import com.audioid.app.shell.Protocol
import com.audioid.app.shell.ServicePort
import com.audioid.app.shell.SettingsCache
import com.audioid.app.shell.err
import com.audioid.app.shell.errState
import com.audioid.app.system.AppVisibility
import com.audioid.app.system.PowerGuard
import com.audioid.app.system.StorageGuard
import com.audioid.app.system.ThermalLevel
import com.audioid.app.system.WarningCenter
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.atomic.AtomicReference

/**
 * Android-side steps of `queue.start|resume` (03 §8.1) and `listen.start|stop` (03 §8.2):
 * preconditions → foreground service → Rust. Also reacts to thermal/power changes for the queue.
 */
class ServiceController(
    private val ctx: Context,
    private val invoker: CoreInvoker,
    private val settings: SettingsCache,
    private val storage: StorageGuard,
    private val power: PowerGuard,
    private val hasRecordAudio: () -> Boolean,
    private val visibility: AppVisibility,
    private val queueState: () -> String?,
    private val warnings: WarningCenter,
    private val scope: CoroutineScope,
    private val log: AppLog,
    val flags: CompilePauseFlags = CompilePauseFlags(),
) : ServicePort {

    // ── compile queue ───────────────────────────────────────────────────────────────────────
    override suspend fun queueStart(): CoreResult = queueLaunch("queue.start")

    override suspend fun queueResume(): CoreResult = queueLaunch("queue.resume")

    private suspend fun queueLaunch(cmd: String): CoreResult {
        settings.ensureLoaded()
        if (settings.compileOnlyCharging && !power.isCharging()) return errState("not_charging")
        if (storage.freeBytes() < StorageGuard.MIN_FREE_FOR_QUEUE) {
            return err(Protocol.E_STORAGE_FULL, retryable = true, message = "free space below 50 MB")
        }
        val wasActive = CompileService.isActive
        flags.clearAll()   // explicit user intent; the service re-raises thermal/power flags right after it starts
        if (!startForeground(Intent(ctx, CompileService::class.java).setAction(CompileService.ACTION_START))) {
            return errState("fgs_not_allowed")
        }
        val r = invoker.invoke(cmd)
        when (r) {
            is CoreResult.Ok -> {
                if (r.data.optString("state") == "idle") {
                    CompileService.requestStop()
                } else if (flags.pausedByThermal || flags.pausedByPower) {
                    invoker.invoke("queue.pause")
                }
            }
            is CoreResult.Err -> if (!wasActive) CompileService.requestStop()
        }
        return r
    }

    /** After a successful UI `queue.pause`. Pauses caused by the system (thermal, power, timeout) do not set it. */
    override fun onQueuePaused() {
        flags.userPaused = true
    }

    override fun onQueueCancelled() {
        flags.clearAll()
    }

    suspend fun pauseFromNotification(): CoreResult {
        val r = invoker.invoke("queue.pause")
        if (r is CoreResult.Ok) onQueuePaused()
        return r
    }

    suspend fun cancelFromNotification(): CoreResult {
        val r = invoker.invoke("queue.cancel")
        if (r is CoreResult.Ok) onQueueCancelled()
        return r
    }

    /** FGS `onTimeout` (Android 15+ dataSync limit): pause, never auto-resume. */
    fun onSystemTimeout() {
        flags.userPaused = true
        scope.launch { invoker.invoke("queue.pause") }
    }

    suspend fun onThermalChanged(level: ThermalLevel) {
        if (level.isSevere && !flags.pausedByThermal) {
            flags.pausedByThermal = true
            warnings.set(Protocol.W_THERMAL, true)
            if (queueState() == "running") invoker.invoke("queue.pause")
        } else if (level.isCool && flags.pausedByThermal) {
            flags.pausedByThermal = false
            warnings.set(Protocol.W_THERMAL, false)
            maybeAutoResume()
        }
    }

    suspend fun onPowerChanged(connected: Boolean) {
        settings.ensureLoaded()
        if (!settings.compileOnlyCharging) {
            flags.pausedByPower = false
            return
        }
        if (!connected && !flags.pausedByPower) {
            flags.pausedByPower = true
            if (queueState() == "running") invoker.invoke("queue.pause")
        } else if (connected && flags.pausedByPower) {
            flags.pausedByPower = false
            maybeAutoResume()
        }
    }

    fun onCompileServiceStopped() {
        flags.pausedByThermal = false
        flags.pausedByPower = false
        warnings.set(Protocol.W_THERMAL, false)
    }

    private suspend fun maybeAutoResume() {
        if (flags.canAutoResume() && queueState() in RESUMABLE) queueResume()
    }

    // ── listening ───────────────────────────────────────────────────────────────────────────
    private val startPending = AtomicReference<CompletableDeferred<CoreResult>?>(null)
    private val stopWaiters = ConcurrentLinkedQueue<CompletableDeferred<CoreResult>>()

    override suspend fun listenStart(): CoreResult {
        if (!hasRecordAudio()) return err(Protocol.E_PERMISSION, message = "RECORD_AUDIO not granted")
        // mic-FGS must be started while the UI is visible (00 §11)
        if (!visibility.visible) return errState("not_visible")
        if (ListenService.instance?.isRunningOrPreparing == true) return errState("already_listening")

        when (val stats = invoker.invoke("library.stats")) {
            is CoreResult.Err -> return stats
            is CoreResult.Ok -> if (stats.data.optInt("indexable_count", 1) == 0) return err(Protocol.E_INDEX_EMPTY, message = "nothing to index")
        }

        val pending = CompletableDeferred<CoreResult>()
        if (!startPending.compareAndSet(null, pending)) return err(Protocol.E_BUSY, retryable = true, message = "listen.start in progress")
        if (!startForeground(Intent(ctx, ListenService::class.java).setAction(ListenService.ACTION_START))) {
            startPending.compareAndSet(pending, null)
            return errState("fgs_not_allowed")
        }
        val result = withTimeoutOrNull(START_TIMEOUT_MS) { pending.await() }
        startPending.compareAndSet(pending, null)
        if (result == null) {
            ListenService.instance?.requestStop()
            return err(Protocol.E_TIMEOUT_UI, retryable = true, message = "listen.start timed out")
        }
        return result
    }

    override suspend fun listenStop(): CoreResult {
        val service = ListenService.instance
        if (service == null || !service.isRunningOrPreparing) return invoker.invoke("listen.stop")   // idempotent in Rust
        val waiter = CompletableDeferred<CoreResult>()
        stopWaiters.add(waiter)
        service.requestStop()
        val result = withTimeoutOrNull(STOP_TIMEOUT_MS) { waiter.await() }
        if (result == null) {
            stopWaiters.remove(waiter)
            return err(Protocol.E_TIMEOUT_UI, retryable = true, message = "listen.stop timed out")
        }
        return result
    }

    /** Called by [ListenService] when `listen.start` finished (success or failure). */
    fun completeListenStart(result: CoreResult) {
        startPending.get()?.complete(result)
    }

    /** Called by [ListenService] after the session has fully stopped. */
    fun onListenStopped(result: CoreResult) {
        while (true) stopWaiters.poll()?.complete(result) ?: break
    }

    // ── shared ──────────────────────────────────────────────────────────────────────────────
    /**
     * `ForegroundServiceStartNotAllowedException` (API 31+) is an `IllegalStateException`, so one catch covers it
     * without referencing the class on API 28–30 (03 §8.1).
     */
    private fun startForeground(intent: Intent): Boolean = try {
        ContextCompat.startForegroundService(ctx, intent)
        true
    } catch (e: IllegalStateException) {
        log.w(TAG, "startForegroundService refused", e)
        false
    } catch (e: SecurityException) {
        log.w(TAG, "startForegroundService denied", e)
        false
    }

    private companion object {
        const val TAG = "services"
        const val START_TIMEOUT_MS = 60_000L
        const val STOP_TIMEOUT_MS = 10_000L
        val RESUMABLE = setOf<String?>("paused", "pausing")
    }
}
