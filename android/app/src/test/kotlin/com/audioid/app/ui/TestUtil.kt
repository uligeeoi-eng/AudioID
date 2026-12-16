package com.audioid.app.ui

import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout

// Helpers without FakeCoreApi: they live in src/test so that the release unit-test variant compiles them too (I-B06).

fun runTest(block: suspend CoroutineScope.() -> Unit) = runBlocking { withTimeout(30_000) { block() } }

suspend fun awaitUntil(timeoutMs: Long = 8_000, what: String = "condition", cond: () -> Boolean) {
    val end = System.currentTimeMillis() + timeoutMs
    while (!cond()) {
        if (System.currentTimeMillis() > end) throw AssertionError("timeout waiting for $what")
        delay(10)
    }
}
