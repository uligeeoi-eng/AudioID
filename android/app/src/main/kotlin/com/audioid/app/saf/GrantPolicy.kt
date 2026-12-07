package com.audioid.app.saf

/**
 * Persisted-URI-permission policy (03 §6.2, W3): persist while `persisted < persistSafe`
 * (96 on Android 9–10, 480 on 11+), otherwise stage a private copy.
 * Pure logic; `persistSafe` comes from `ApiCaps`.
 */
class GrantPolicy(private val persistSafe: Int, initiallyPersisted: Int) {
    enum class Decision { PERSIST, STAGE }

    var persisted: Int = initiallyPersisted
        private set

    fun decideFile(): Decision = if (persisted < persistSafe) Decision.PERSIST else Decision.STAGE

    fun onPersisted() {
        persisted++
    }
}

/** Staging budget: `min(free/3, 3 GB)` in total, counting what is already staged (03 §6.3). */
class StagingBudget(freeBytes: Long, alreadyUsedBytes: Long) {
    val limitBytes: Long = minOf(freeBytes / 3, MAX_BYTES)
    private var used: Long = alreadyUsedBytes

    /** Reserves [bytes]; false (and no change) if it would exceed the budget. */
    fun tryReserve(bytes: Long): Boolean {
        if (bytes < 0 || used + bytes > limitBytes) return false
        used += bytes
        return true
    }

    fun release(bytes: Long) {
        used = maxOf(0L, used - bytes)
    }

    companion object {
        const val MAX_BYTES = 3L * 1024 * 1024 * 1024
    }
}
