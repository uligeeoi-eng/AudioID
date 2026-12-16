package com.audioid.app.ui

import com.audioid.app.api.CoreResult
import com.audioid.app.api.CoreStartup
import com.audioid.app.fake.Scenario
import com.audioid.app.ui.model.ListenRun
import com.audioid.app.ui.model.QueueRun
import com.audioid.app.ui.model.UiMsg
import com.audioid.app.ui.model.jsonOf
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeout
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class AppStoreTest {
    @Test fun bootLoadsHelloAndSnapshot() = runTest {
        val r = Rig(fast()).boot(); val s = r.store.state.value
        assertEquals(1, s.protocol); assertEquals(30, s.androidApi); assertTrue(s.perms.recordAudio)
        assertTrue(s.collections.isNotEmpty()); assertTrue(s.stats.total == 120); assertEquals(s.stats.compiled, s.allTracks.compiledCount)
        assertTrue(s.settings.ranges.containsKey("listen.window_s")); assertEquals(10, s.settings.int("listen.window_s"))
        r.close()
    }

    @Test fun startupFailureIsExposed() = runTest {
        val r = Rig(Scenario(startupFailed = true)); r.store.start()
        awaitUntil { r.store.startup.value is CoreStartup.Failed }
        assertEquals(false, r.store.state.value.ready); r.close()
    }

    @Test fun libraryChangedBumpsRevAndRefreshesStats() = runTest {
        val r = Rig(fast(60)).boot(); val rev0 = r.store.state.value.libraryRev; val total0 = r.store.state.value.stats.total
        r.store.call("library.pick", jsonOf("mode" to "files"))
        awaitUntil { r.store.state.value.libraryRev > rev0 }
        awaitUntil(what = "stats refreshed") { r.store.state.value.stats.total == total0 + 19 }
        r.close()
    }

    @Test fun collectionAndHistoryAndSettingsEvents() = runTest {
        val r = Rig(fast(60)).boot()
        val n0 = r.store.state.value.collections.size
        r.store.call("collection.create", jsonOf("name" to "Нова"))
        awaitUntil { r.store.state.value.collections.size == n0 + 1 }
        val h0 = r.store.state.value.historyRev
        r.store.call("history.clear")
        awaitUntil { r.store.state.value.historyRev > h0 }
        r.store.call("settings.set", jsonOf("patch" to jsonOf("listen.pause_s" to 30)))
        awaitUntil { r.store.state.value.settings.int("listen.pause_s") == 30 }
        r.close()
    }

    @Test fun seqGapTriggersResync() = runTest {
        val r = Rig(fast(60).copy(eventGap = true)).boot()
        var snapshots = 0
        val before = r.store.state.value
        // drive >6 reliable events; the 6th is emitted with a skipped seq
        repeat(8) { r.store.call("collection.create", jsonOf("name" to "C$it")); kotlinx.coroutines.delay(30) }
        awaitUntil(what = "collections consistent after resync") { r.store.state.value.collections.size == before.collections.size + 8 }
        r.close()
    }

    @Test fun warningsPermAndNavigateEvents() = runTest {
        val r = Rig(fast(60).copy(warnings = listOf("W_THERMAL", "W_STORAGE_LOW"))).boot()
        awaitUntil { r.store.state.value.warnings.containsAll(listOf("W_THERMAL", "W_STORAGE_LOW")) }
        r.api.emit("system.warning", jsonOf("code" to "W_THERMAL", "active" to false), reliable = true)
        awaitUntil { "W_THERMAL" !in r.store.state.value.warnings }
        val nav = scopeFirst(r) { r.api.emit("app.navigate", jsonOf("screen" to "history")) }
        assertEquals("history", nav)
        r.api.emit("perm.changed", jsonOf("record_audio" to false, "notifications" to true))
        awaitUntil { !r.store.state.value.perms.recordAudio && r.store.state.value.perms.notifications }
        r.close()
    }

    private suspend fun scopeFirst(r: Rig, trigger: () -> Unit): String {
        val d = kotlinx.coroutines.CompletableDeferred<String>()
        val j = r.scope.launch(start = kotlinx.coroutines.CoroutineStart.UNDISPATCHED) { d.complete(r.store.navigate.first()) }
        trigger(); val v = withTimeout(3000) { d.await() }; j.cancel(); return v
    }

    @Test fun queueAndListenStateFollowLatestEvents() = runTest {
        val r = Rig(fast(60).copy(queued = 3)).boot()
        assertEquals(3, r.store.state.value.queue.remaining)
        r.store.call("queue.start")
        awaitUntil { r.store.state.value.queue.state == QueueRun.Running }
        awaitUntil(what = "queue idle again") { r.store.state.value.queue.state == QueueRun.Idle && r.store.state.value.queue.remaining == 0 }
        r.store.call("listen.start")
        awaitUntil { r.store.state.value.listen.state == ListenRun.Listening }
        awaitUntil(what = "match") { r.store.state.value.lastMatch != null }
        r.store.call("listen.stop")
        awaitUntil { r.store.state.value.listen.state == ListenRun.Idle }
        r.close()
    }

    @Test fun errorsBecomeMessages() = runTest {
        val r = Rig(fast(60)).boot()
        val d = kotlinx.coroutines.CompletableDeferred<UiMsg>()
        val j = r.scope.launch(start = kotlinx.coroutines.CoroutineStart.UNDISPATCHED) { d.complete(r.store.messages.first()) }
        r.store.call("collection.rename", jsonOf("id" to 9999, "name" to "x"))
        val m = withTimeout(3000) { d.await() } as UiMsg.Error
        assertEquals("E_NOT_FOUND", m.code); j.cancel(); r.close()
    }

    /** Q2: a cancelled system dialog arrives as `E_STATE{reason:"cancelled"}` and must stay silent; the next real error is shown. */
    @Test fun aCancelledSystemDialogIsNotShownAsAnError() = runTest {
        val r = Rig(fast(10)).boot()
        val d = kotlinx.coroutines.CompletableDeferred<UiMsg>()
        val j = r.scope.launch(start = kotlinx.coroutines.CoroutineStart.UNDISPATCHED) { d.complete(r.store.messages.first()) }
        r.store.report(CoreResult.Err("E_STATE", false, JSONObject().put("reason", "cancelled"), ""))
        r.store.report(CoreResult.Err("E_NOT_FOUND", false, JSONObject(), ""))
        val m = withTimeout(3000) { d.await() } as UiMsg.Error
        assertEquals("E_NOT_FOUND", m.code); j.cancel(); r.close()
    }

    @Test fun commandsWorkUnderSlowApi() = runTest {
        val r = Rig(fast(30).copy(latencyMs = 80, latencyJitterMs = 40)).boot()
        assertTrue(r.store.state.value.ready); r.close()
    }
}
