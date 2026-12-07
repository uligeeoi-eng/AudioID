package com.audioid.app

import com.audioid.app.audio.MicController
import com.audioid.app.diag.NoopLog
import com.audioid.app.nativebridge.Directive
import com.audioid.app.testutil.FakeCore
import com.audioid.app.testutil.FakePcmSource
import com.audioid.app.testutil.TestClock
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class MicControllerTest {
    private val clock = TestClock()
    private val core = FakeCore()
    private val sources = ArrayDeque<FakePcmSource>()
    private val sleeps = mutableListOf<Long>()
    private var stopRequests = 0
    private var fatals = 0

    private fun controller() = MicController(
        sourceFactory = { sources.removeFirst() },
        core = core,
        clock = { clock.now },
        log = NoopLog,
        onStopRequested = { stopRequests++ },
        onFatal = { fatals++ },
        sleeper = { ms -> sleeps += ms; clock.now += ms },
    )

    private fun src(startOk: Boolean = true, script: (Int) -> Int = { 4_410 }) =
        FakePcmSource(clock, startOk, script).also { sources.addLast(it) }

    @Test fun pushesEveryBlockAndStopsOnStopDirective() {
        val s = src()
        core.pushScript = { n -> if (n == 3) Directive.STOP else Directive.NONE }
        val c = controller()
        assertTrue(c.open()); c.runLoop()
        assertEquals(listOf(4_410, 4_410, 4_410), core.pushed)
        assertEquals(1, stopRequests); assertEquals(0, fatals)
        assertTrue(s.stopped && s.released)
    }

    @Test fun ticksAtLeastEvery250msWhileCapturing() {
        src()
        core.pushScript = { n -> if (n == 15) Directive.STOP else Directive.NONE }   // 1.5 s of audio
        val c = controller(); c.open(); c.runLoop()
        assertTrue("ticks=${core.ticks.size}", core.ticks.size >= 4)
        core.ticks.zipWithNext { a, b -> assertTrue(b - a >= 250) }
    }

    @Test fun pauseDoesNotReadTheSourceButKeepsTicking() {
        val first = src(); val second = src()
        core.pushScript = { n -> if (n == 2) Directive.MIC_OFF else Directive.NONE }
        core.tickScript = { n -> when (n) { 8 -> Directive.MIC_ON; 12 -> Directive.STOP; else -> Directive.NONE } }
        val c = controller(); c.open(); c.runLoop()

        assertEquals(2, first.reads)                 // closed right after MIC_OFF
        assertTrue(first.released)
        assertTrue("second source must be opened by MIC_ON", second.started)
        assertTrue(second.reads > 0)
        // while the microphone was closed the loop slept instead of reading, and ticks kept coming
        assertTrue(sleeps.contains(MicController.IDLE_SLEEP_MS))
        assertTrue(core.ticks.size >= 12)
        assertEquals(1, stopRequests)
    }

    @Test fun recoversFromDeadObjectAfterHalfASecond() {
        val broken = src { n -> if (n == 2) -6 else 4_410 }          // ERROR_DEAD_OBJECT on the 2nd read
        val healthy = src()
        core.pushScript = { n -> if (n == 4) Directive.STOP else Directive.NONE }
        val c = controller(); c.open(); c.runLoop()
        assertTrue(broken.released); assertTrue(healthy.started)
        assertTrue(sleeps.contains(500L))
        assertEquals(0, fatals); assertEquals(1, stopRequests)
    }

    @Test fun fatalAfterThreeFailedRecoveries() {
        src { -6 }
        repeat(3) { src(startOk = false) }
        val c = controller(); c.open(); c.runLoop()
        assertEquals(listOf(500L, 1_000L, 2_000L), sleeps.filter { it >= 500 })
        assertEquals(1, fatals); assertEquals(0, stopRequests)
        assertTrue(core.pushed.isEmpty())
    }

    @Test fun firstOpenFailsAfterThreeAttempts() {
        repeat(3) { src(startOk = false) }
        assertFalse(controller().open())
        assertEquals(listOf(500L, 1_000L), sleeps)
        assertTrue(sources.isEmpty())
    }

    @Test fun micOnFailureIsFatalAfterThreeAttempts() {
        src()                                                          // first source works
        repeat(3) { src(startOk = false) }                              // MIC_ON cannot reopen it
        core.pushScript = { n -> if (n == 1) Directive.MIC_OFF else Directive.NONE }
        core.tickScript = { n -> if (n == 2) Directive.MIC_ON else Directive.NONE }
        val c = controller(); c.open(); c.runLoop()
        assertEquals(1, fatals)
    }
}
