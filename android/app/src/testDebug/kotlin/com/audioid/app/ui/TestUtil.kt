package com.audioid.app.ui

import com.audioid.app.fake.FakeCoreApi
import com.audioid.app.fake.Scenario
import com.audioid.app.ui.screens.library.LibraryViewModel
import com.audioid.app.ui.store.AppStore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout

fun runTest(block: suspend CoroutineScope.() -> Unit) = runBlocking { withTimeout(30_000) { block() } }

suspend fun awaitUntil(timeoutMs: Long = 8_000, what: String = "condition", cond: () -> Boolean) {
    val end = System.currentTimeMillis() + timeoutMs
    while (!cond()) {
        if (System.currentTimeMillis() > end) throw AssertionError("timeout waiting for $what")
        delay(10)
    }
}

/** Fake core + store on an independent scope; fast timings so tests run in milliseconds. */
class Rig(scenario: Scenario = Scenario(tracks = 120), debounce: Long = 20) {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    val api = FakeCoreApi(scope, scenario)
    val store = AppStore(api, scope, resyncDebounceMs = debounce, refreshDebounceMs = debounce)
    fun close() = scope.coroutineContext[kotlinx.coroutines.Job]?.cancel()
    suspend fun boot(): Rig { store.start(); awaitUntil(what = "store ready") { store.state.value.ready }; return this }
}

fun fast(tracks: Int = 120, block: Scenario.() -> Scenario = { this }) =
    Scenario(tracks = tracks, queueItemMs = 20, androidApi = 30, prepareMs = 20, matchAfterMs = 120, cooldownMs = 80, levelEveryMs = 10).block()

@Suppress("unused") typealias Lib = LibraryViewModel
