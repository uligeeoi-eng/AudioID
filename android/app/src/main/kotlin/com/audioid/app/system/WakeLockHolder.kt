package com.audioid.app.system

import android.content.Context
import android.os.PowerManager
import android.os.SystemClock

/**
 * PARTIAL_WAKE_LOCK for the listening session (03 §8.2): `acquire(15 min)`, renewed every 10 min
 * from the microphone thread, released on stop. Not reference counted.
 */
class WakeLockHolder(
    ctx: Context,
    private val clock: () -> Long = { SystemClock.elapsedRealtime() },
) {
    private val lock: PowerManager.WakeLock =
        (ctx.getSystemService(Context.POWER_SERVICE) as PowerManager)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "audioid:listen")
            .apply { setReferenceCounted(false) }

    @Volatile private var acquiredAt = 0L
    @Volatile private var held = false

    fun acquire() {
        lock.acquire(TIMEOUT_MS)
        acquiredAt = clock()
        held = true
    }

    /** Cheap; call from the microphone loop. */
    fun renewIfDue() {
        if (held && clock() - acquiredAt >= RENEW_MS) acquire()
    }

    fun release() {
        held = false
        if (lock.isHeld) lock.release()
    }

    companion object {
        const val TIMEOUT_MS = 15L * 60_000L
        const val RENEW_MS = 10L * 60_000L
    }
}
