package com.audioid.app

import com.audioid.app.api.CoreEvent
import com.audioid.app.diag.NoopLog
import com.audioid.app.shell.EventHub
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

// The pump runs in `backgroundScope`, which `advanceUntilIdle()` does not drive: use runCurrent/advanceTimeBy.
@OptIn(ExperimentalCoroutinesApi::class)
class EventHubTest {
    private fun raw(name: String, seq: Long, extra: Int = 0) =
        JSONObject().put("v", 1).put("event", name).put("seq", seq).put("ts", 1_000L + seq)
            .put("data", JSONObject().put("n", extra)).toString()

    @Test fun latestWinsEventsAreMerged() = runTest {
        val hub = EventHub(backgroundScope, { true }, NoopLog)
        for (i in 1..3) hub.dispatch(raw("queue.progress", 0, i))
        runCurrent()
        assertEquals(3, hub.latest("queue.progress").value!!.data.getInt("n"))
    }

    @Test fun listenLevelIsDroppedWhileUiIsInvisible() = runTest {
        var visible = false
        val hub = EventHub(backgroundScope, { visible }, NoopLog)
        hub.dispatch(raw("listen.level", 0, 1)); runCurrent()
        assertNull(hub.latest("listen.level").value)
        visible = true
        hub.dispatch(raw("listen.level", 0, 2)); runCurrent()
        assertEquals(2, hub.latest("listen.level").value!!.data.getInt("n"))
    }

    @Test fun reliableEventsAllArriveInOrderEvenWithASlowSubscriber() = runTest {
        val hub = EventHub(backgroundScope, { true }, NoopLog)
        val got = mutableListOf<Long>()
        backgroundScope.launch { hub.events.collect { delay(10); got += it.seq } }
        runCurrent()
        for (i in 1L..1000L) hub.dispatch(raw("library.changed", i))
        advanceTimeBy(1000 * 10L + 1); runCurrent()
        assertEquals((1L..1000L).toList(), got)
    }

    @Test fun internalConsumersWorkWithoutSubscribersAndSurviveFailures() = runTest {
        val hub = EventHub(backgroundScope, { true }, NoopLog)
        val seen = mutableListOf<String>()
        hub.addConsumer { throw IllegalStateException("bad consumer") }
        hub.addConsumer { seen += it.name }
        hub.dispatch(raw("listen.match", 5)); hub.dispatch(raw("queue.finished", 6))
        runCurrent()
        assertEquals(listOf("listen.match", "queue.finished"), seen)
    }

    @Test fun malformedEventsAreDropped() = runTest {
        val hub = EventHub(backgroundScope, { true }, NoopLog)
        val seen = mutableListOf<CoreEvent>()
        hub.addConsumer { seen += it }
        hub.dispatch("{not json"); hub.dispatch("""{"v":1,"seq":1}""")
        runCurrent()
        assertTrue(seen.isEmpty())
    }

    @Test fun localEventsReachTheUiButNotInternalConsumers() = runTest {
        val hub = EventHub(backgroundScope, { true }, NoopLog)
        val internalSeen = mutableListOf<String>()
        val ui = mutableListOf<CoreEvent>()
        hub.addConsumer { internalSeen += it.name }
        backgroundScope.launch { hub.events.collect { ui += it } }
        runCurrent()
        hub.emitLocal("perm.changed", JSONObject().put("record_audio", true))
        hub.emitLocal("import.progress", JSONObject().put("phase", "adding"))
        runCurrent()
        assertEquals(listOf("perm.changed"), ui.map { it.name })      // import.progress is latest-wins (StateFlow)
        assertEquals(0L, ui.single().seq)
        assertTrue(internalSeen.isEmpty())
        assertEquals("adding", hub.latest("import.progress").value!!.data.getString("phase"))
    }
}
