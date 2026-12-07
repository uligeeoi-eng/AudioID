package com.audioid.app.service

/**
 * Why the queue is paused (03 §8.1). Automatic resume is allowed only when every system flag is cleared
 * AND the user did not pause by hand — a manual pause is never undone automatically.
 */
class CompilePauseFlags {
    @Volatile var userPaused = false
    @Volatile var pausedByThermal = false
    @Volatile var pausedByPower = false

    fun canAutoResume(): Boolean = !userPaused && !pausedByThermal && !pausedByPower

    fun clearAll() {
        userPaused = false
        pausedByThermal = false
        pausedByPower = false
    }
}
