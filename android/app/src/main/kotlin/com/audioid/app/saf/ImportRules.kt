package com.audioid.app.saf

/** Pure helpers for `library.import` batching (03 §6.3). */
object ImportRules {
    const val BATCH_SIZE = 100

    fun <T> batches(items: List<T>): List<List<T>> = items.chunked(BATCH_SIZE)
}

/** Throttles `import.progress` to ≤ 4 Hz; [force] always emits (phase boundaries). */
class ProgressThrottle(
    private val sink: (phase: String, done: Int, total: Int) -> Unit,
    private val clock: () -> Long = System::currentTimeMillis,
    private val minIntervalMs: Long = 250L,
) {
    private var last = Long.MIN_VALUE

    @Synchronized
    fun emit(phase: String, done: Int, total: Int, force: Boolean = false) {
        val now = clock()
        if (force || last == Long.MIN_VALUE || now - last >= minIntervalMs) {
            last = now
            sink(phase, done, total)
        }
    }
}
