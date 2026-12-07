package com.audioid.app.audio

import com.audioid.app.diag.AppLog
import com.audioid.app.nativebridge.Core
import com.audioid.app.nativebridge.Directive

/**
 * Single capture thread `audioid-mic` (03 §7.3): reads 100 ms blocks, feeds Rust with `push`, ticks every ≥ 250 ms
 * (also while the microphone is closed) and obeys the returned directive. Samples are never modified, logged or stored.
 *
 * Threading: [start] runs on the caller's thread, then the loop owns the source. [stop] may be called from any thread
 * (and from the loop thread itself — it then does not join).
 */
class MicController(
    private val sourceFactory: () -> PcmSource,
    private val core: Core,
    private val clock: () -> Long,
    private val log: AppLog,
    private val onStopRequested: () -> Unit,
    private val onFatal: () -> Unit,
    private val onTick: () -> Unit = {},
    private val sleeper: (Long) -> Unit = { Thread.sleep(it) },
    private val prioritize: () -> Unit = {},
) {
    @Volatile private var running = false
    @Volatile private var failed = false
    private var capturing = false
    private var source: PcmSource? = null
    private var thread: Thread? = null
    private val buf = ShortArray(BLOCK)

    /** Opens the first source (3 attempts) and starts the loop. False → the caller reports E_MIC_UNAVAILABLE. */
    fun start(): Boolean {
        if (!open()) return false
        val t = Thread({ prioritize(); runLoop() }, "audioid-mic")
        thread = t
        t.start()
        return true
    }

    /** First source + `running` flag, without the thread (tests drive [runLoop] themselves). */
    internal fun open(): Boolean {
        if (!openWithRetries(START_DELAYS)) return false
        capturing = true
        running = true
        return true
    }

    fun stop() {
        running = false
        val t = thread
        if (t != null && t !== Thread.currentThread()) {
            try {
                t.join(JOIN_MS)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
            }
        }
    }

    /** The capture loop. Internal so that tests can drive it synchronously with a fake clock. */
    internal fun runLoop() {
        var lastTick = clock()
        try {
            while (running) {
                if (capturing) {
                    val n = source?.read(buf, BLOCK) ?: -1
                    when {
                        n > 0 -> handle(core.push(buf, n, clock()))
                        n < 0 -> if (!recover()) failed = true
                        else -> sleeper(1)
                    }
                } else {
                    sleeper(IDLE_SLEEP_MS)
                }
                val now = clock()
                if (running && now - lastTick >= TICK_MS) {
                    lastTick = now
                    handle(core.tick(now))
                    onTick()
                }
                if (failed) break
            }
        } catch (t: Throwable) {
            log.e(TAG, "capture loop crashed", t)
            failed = true
        } finally {
            releaseSource()
            running = false
        }
        if (failed) onFatal()
    }

    private fun handle(directive: Int) {
        when (directive) {
            Directive.MIC_OFF -> releaseSource()
            Directive.MIC_ON -> if (!capturing) {
                if (!openWithRetries(START_DELAYS)) failed = true   // 3 attempts, then fatal (03 §7.3)
            }
            Directive.STOP -> {
                running = false
                onStopRequested()
            }
            else -> Unit
        }
    }

    /** AudioRecord returned an error (e.g. ERROR_DEAD_OBJECT, or another app took the mic on Android 9): recreate, 0.5/1/2 s. */
    private fun recover(): Boolean {
        log.w(TAG, "read error, recreating AudioRecord")
        releaseSource()
        val ok = openWithRetries(RECOVER_DELAYS)
        capturing = ok
        return ok
    }

    private fun openWithRetries(delaysBefore: LongArray): Boolean {
        for ((i, d) in delaysBefore.withIndex()) {
            if (d > 0) sleeper(d)
            val s = sourceFactory()
            if (s.start()) {
                source = s
                capturing = true
                return true
            }
            runCatching { s.stop() }
            runCatching { s.release() }
            log.w(TAG, "open attempt ${i + 1}/${delaysBefore.size} failed")
        }
        return false
    }

    private fun releaseSource() {
        source?.let {
            runCatching { it.stop() }
            runCatching { it.release() }
        }
        source = null
        capturing = false
    }

    companion object {
        private const val TAG = "mic"
        const val BLOCK = 4_410            // 100 ms at 44.1 kHz
        const val TICK_MS = 250L
        const val IDLE_SLEEP_MS = 100L
        const val JOIN_MS = 2_000L
        val START_DELAYS = longArrayOf(0L, 500L, 1_000L)
        val RECOVER_DELAYS = longArrayOf(500L, 1_000L, 2_000L)
    }
}
