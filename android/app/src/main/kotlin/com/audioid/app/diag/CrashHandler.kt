package com.audioid.app.diag

/** Writes the stack to app.log, then delegates to the previous handler (03 §13). */
object CrashHandler {
    fun install(log: LogFile) {
        val previous = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, throwable ->
            try {
                log.writeNow('E', "crash", "Uncaught exception in thread '${thread.name}'", throwable)
            } catch (_: Throwable) {
                // never mask the original crash
            }
            previous?.uncaughtException(thread, throwable)
        }
    }
}
