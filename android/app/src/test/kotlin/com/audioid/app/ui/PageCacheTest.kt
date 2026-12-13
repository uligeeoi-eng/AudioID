package com.audioid.app.ui

import com.audioid.app.ui.store.PageCache
import com.audioid.app.ui.store.PageResult
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.atomic.AtomicInteger

class PageCacheTest {
    private data class Row(val id: Long, val v: String)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    private fun cache(total: Int = 1000, delayMs: Long = 0, calls: MutableList<Int>? = null, inFlight: AtomicInteger? = null, maxSeen: AtomicInteger? = null, fail: () -> Boolean = { false }) =
        PageCache<Row>(scope, { it.id }, staleDebounceMs = 10) { offset, limit ->
            calls?.let { synchronized(it) { it.add(offset) } }
            val n = inFlight?.incrementAndGet()
            if (n != null) maxSeen?.let { m -> while (true) { val c = m.get(); if (n <= c || m.compareAndSet(c, n)) break } }
            delay(delayMs)
            inFlight?.decrementAndGet()
            if (fail()) null else PageResult(total, (offset until minOf(offset + limit, total)).map { Row(it.toLong(), "r$it") })
        }

    @Test fun loadsFirstPageAndTotal() = runTest {
        val c = cache(); c.invalidate()
        awaitUntil { c.loaded.value }
        assertEquals(1000, c.total.value); assertEquals("r5", c.get(5)?.v); assertNull(c.get(500))
        scope.cancel()
    }

    @Test fun noDuplicateRequestsAndAtMostTwoInFlight() = runTest {
        val calls = ArrayList<Int>(); val cur = AtomicInteger(); val max = AtomicInteger()
        val c = cache(delayMs = 60, calls = calls, inFlight = cur, maxSeen = max); c.invalidate()
        awaitUntil { c.loaded.value }
        repeat(5) { c.ensure(250, 520) }                 // pages 1..6 requested repeatedly
        awaitUntil { (0..6).all { c.get(it * 100) != null } || c.get(600) != null }
        delay(150)
        synchronized(calls) { assertEquals("each page requested once", calls.size, calls.toSet().size) }
        assertTrue("max in flight was ${max.get()}", max.get() <= 2)
        scope.cancel()
    }

    @Test fun lruKeepsEightPages() = runTest {
        val c = cache(); c.invalidate(); awaitUntil { c.loaded.value }
        for (p in 1..9) { c.ensure(p * 100, p * 100); awaitUntil { c.get(p * 100) != null } }
        delay(50)
        val present = (0..9).count { c.get(it * 100) != null }
        assertTrue("pages cached: $present", present <= 8)
        scope.cancel()
    }

    @Test fun invalidateDropsStaleResponses() = runTest {
        var gen = 0
        val c = PageCache<Row>(scope, { it.id }) { offset, _ ->
            val g = gen; delay(if (g == 0) 120 else 5); PageResult(10, listOf(Row(0, "gen$g")))
        }
        c.invalidate()                     // slow generation 0
        gen = 1; c.invalidate()            // fast generation 1
        awaitUntil { c.loaded.value }
        delay(200)                         // the slow answer arrives later and must be ignored
        assertEquals("gen1", c.get(0)?.v)
        scope.cancel()
    }

    @Test fun errorThenRetry() = runTest {
        var failing = true
        val c = cache(fail = { failing }); c.invalidate()
        awaitUntil { c.error.value }
        failing = false; c.retry()
        awaitUntil { c.loaded.value }
        assertNotNull(c.get(0)); assertTrue(!c.error.value)
        scope.cancel()
    }

    @Test fun updateRowAndStaleRevalidate() = runTest {
        val calls = ArrayList<Int>()
        val c = cache(calls = calls); c.invalidate(); awaitUntil { c.loaded.value }
        c.ensure(0, 20); delay(30)
        val v0 = c.version.value
        c.updateRow(3) { it.copy(v = "changed") }
        assertEquals("changed", c.get(3)?.v); assertTrue(c.version.value > v0)
        val before = synchronized(calls) { calls.size }
        c.markStale(); delay(120)
        assertTrue("visible page reloaded", synchronized(calls) { calls.size } > before)
        assertEquals("r3", c.get(3)?.v)            // refreshed from the loader
        scope.cancel()
    }

    private fun hiddenCache(calls: MutableList<Int>) =
        PageCache<Row>(scope, { it.id }, startActive = false, staleDebounceMs = 10) { offset, limit ->
            synchronized(calls) { calls.add(offset) }
            PageResult(1000, (offset until minOf(offset + limit, 1000)).map { Row(it.toLong(), "r$it") })
        }

    @Test fun inactiveCacheDoesNotCallLoader() = runTest {
        val calls = ArrayList<Int>()
        val c = hiddenCache(calls)
        c.invalidate(); c.markStale()
        delay(150)
        synchronized(calls) { assertTrue("loader called while hidden: $calls", calls.isEmpty()) }
        assertTrue(!c.loaded.value)
        scope.cancel()
    }

    @Test fun activationRunsDeferredReloadOnce() = runTest {
        val calls = ArrayList<Int>()
        val c = hiddenCache(calls)
        c.invalidate(); c.markStale(); c.markStale()      // invalidate is stronger than markStale
        c.setActive(true)
        awaitUntil { c.loaded.value }
        delay(150)
        synchronized(calls) { assertEquals("one reload, not three", listOf(0), calls.toList()) }
        c.setActive(false); c.setActive(true)             // nothing pending: nothing to run
        delay(100)
        synchronized(calls) { assertEquals(listOf(0), calls.toList()) }
        scope.cancel()
    }

    @Test fun activationAfterOnlyStaleReloadsVisiblePages() = runTest {
        val calls = ArrayList<Int>()
        val c = hiddenCache(calls)
        c.setActive(true); c.invalidate(); awaitUntil { c.loaded.value }
        c.ensure(0, 20); delay(50)
        c.setActive(false)
        val before = synchronized(calls) { calls.size }
        c.markStale(); delay(100)
        synchronized(calls) { assertEquals("hidden: no request", before, calls.size) }
        c.setActive(true); delay(150)
        synchronized(calls) { assertEquals("shown: the visible page reloads once", before + 1, calls.size) }
        scope.cancel()
    }
}
