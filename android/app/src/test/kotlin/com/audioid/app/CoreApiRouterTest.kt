package com.audioid.app

import com.audioid.app.api.CoreResult
import com.audioid.app.api.CoreStartup
import com.audioid.app.diag.NoopLog
import com.audioid.app.shell.CommandRouter
import com.audioid.app.shell.CoreApiImpl
import com.audioid.app.shell.CoreInvoker
import com.audioid.app.shell.EventHub
import com.audioid.app.shell.Protocol
import com.audioid.app.shell.jsonOf
import com.audioid.app.shell.ok
import com.audioid.app.testutil.FakeCore
import com.audioid.app.testutil.FakePorts
import com.audioid.app.testutil.errEnvelope
import com.audioid.app.testutil.okEnvelope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

@OptIn(ExperimentalCoroutinesApi::class)
class CoreApiRouterTest {
    private class Env(scope: TestScope, startup: CoreStartup = CoreStartup.Ready) {
        val core = FakeCore()
        val ports = FakePorts()
        val invoker = CoreInvoker(core, Dispatchers.Unconfined, Dispatchers.Unconfined, NoopLog)
        val router = CommandRouter(invoker, ports, ports, ports, ports, ports)
        val hub = EventHub(scope.backgroundScope, { true }, NoopLog)
        val state = MutableStateFlow(startup)
        val api = CoreApiImpl(router, hub, state, NoopLog, StandardTestDispatcher(scope.testScheduler))
    }

    private fun CoreResult.err(): CoreResult.Err = this as CoreResult.Err
    private fun CoreResult.ok(): CoreResult.Ok = this as CoreResult.Ok

    @Test fun everyUiCommandHasARouteAndInternalOnesDoNot() = runTest {
        val e = Env(this)
        Protocol.UI_COMMANDS.forEach { assertTrue(it, e.router.hasRoute(it)) }
        Protocol.INTERNAL.forEach { assertFalse(it, e.router.hasRoute(it)) }
    }

    @Test fun internalAndUnknownCommandsFromUiAreRefused() = runTest {
        val e = Env(this)
        for (cmd in Protocol.INTERNAL + "foo.bar" + "") {
            assertEquals(cmd, Protocol.E_UNKNOWN_CMD, e.api.call(cmd).err().code)
        }
        assertTrue(e.core.requests.isEmpty())
    }

    @Test fun passThroughCommandsReachRustUnchanged() = runTest {
        val e = Env(this)
        for (cmd in Protocol.PASSTHROUGH) {
            val args = JSONObject().put("x", cmd.length)
            assertTrue(cmd, e.api.call(cmd, args) is CoreResult.Ok)
            val sent = e.core.requests.last()
            assertEquals(cmd, sent.getString("cmd")); assertEquals(1, sent.getInt("v"))
            assertEquals(cmd.length, sent.getJSONObject("args").getInt("x"))
        }
    }

    @Test fun invalidAnswersFromRustBecomeInternalError() = runTest {
        val e = Env(this)
        e.core.responder = { "garbage" }
        assertEquals(Protocol.E_INTERNAL, e.api.call("settings.get").err().code)
        e.core.responder = { okEnvelope(12345) }
        assertEquals(Protocol.E_INTERNAL, e.api.call("settings.get").err().code)
        e.core.responder = { throw IllegalStateException("jni exploded") }
        assertEquals(Protocol.E_INTERNAL, e.api.call("settings.get").err().code)
    }

    @Test fun rustErrorsAreForwardedWithRetryable() = runTest {
        val e = Env(this)
        e.core.responder = { errEnvelope(it.getLong("id"), "E_BUSY", retryable = true) }
        val r = e.api.call("queue.add").err()
        assertEquals("E_BUSY", r.code); assertTrue(r.retryable)
    }

    @Test fun exceptionInHandlerBecomesInternalError() = runTest {
        val e = Env(this)
        e.ports.queueStartBody = { throw IllegalStateException("boom") }
        assertEquals(Protocol.E_INTERNAL, e.api.call("queue.start").err().code)
    }

    @Test fun fastCommandsTimeOutAfter15Seconds() = runTest {
        val e = Env(this)
        e.ports.queueStartBody = { delay(20_000); ok() }
        val r = e.api.call("queue.start")
        assertEquals(Protocol.E_TIMEOUT_UI, r.err().code); assertTrue(r.err().retryable)
        assertEquals(15_000L, testScheduler.currentTime)
    }

    @Test fun longCommandsHaveNoTimeout() = runTest {
        val e = Env(this)
        e.ports.slowMs = 10 * 60_000L
        assertTrue(e.api.call("library.scan_sources") is CoreResult.Ok)
    }

    @Test fun failedCoreAllowsOnlyTheExceptionalCommands() = runTest {
        val e = Env(this, CoreStartup.Failed("E_INTERNAL", "no .so"))
        assertEquals(Protocol.E_INTERNAL, e.api.call("library.list").err().code)
        assertEquals(Protocol.E_INTERNAL, e.api.call("app.snapshot").err().code)
        assertTrue(e.api.call("app.hello") is CoreResult.Ok)
        assertTrue(e.api.call("app.open_system_settings", JSONObject().put("target", "app")) is CoreResult.Ok)
        assertTrue(e.api.call("perm.request", JSONObject().put("name", "record_audio")) is CoreResult.Ok)
        assertTrue(e.api.call("diag.export_logs") is CoreResult.Ok)
    }

    @Test fun callsWaitWhileTheCoreIsStarting() = runTest {
        val e = Env(this, CoreStartup.Starting)
        val d = async { e.api.call("settings.get") }
        runCurrent()
        assertTrue(d.isActive)
        e.state.value = CoreStartup.Ready
        assertTrue(d.await() is CoreResult.Ok)
    }

    @Test fun startingForeverEndsAsInternalError() = runTest {
        val e = Env(this, CoreStartup.Starting)
        val d = async { e.api.call("settings.get") }
        advanceTimeBy(16_000)
        assertEquals(Protocol.E_INTERNAL, d.await().err().code)
    }

    @Test fun libraryRemoveStripsReleaseFieldsAndReleasesAccess() = runTest {
        val e = Env(this)
        e.core.responder = {
            okEnvelope(it.getLong("id"), JSONObject().put("removed", 2)
                .put("released_uris", JSONArray().put("content://a/1")).put("staged_paths", JSONArray().put("/data/staging/1.mp3")))
        }
        val data = e.api.call("library.remove", JSONObject().put("selection", JSONObject())).ok().data
        assertEquals(2, data.getInt("removed"))
        assertFalse(data.has("released_uris")); assertFalse(data.has("staged_paths"))
        assertEquals(listOf("content://a/1") to listOf("/data/staging/1.mp3"), e.ports.released)
    }

    @Test fun collectionDeleteAlsoReleasesAccess() = runTest {
        val e = Env(this)
        e.core.responder = {
            okEnvelope(it.getLong("id"), JSONObject().put("deleted_tracks", 1).put("kept_tracks", 0)
                .put("released_uris", JSONArray().put("content://b")).put("staged_paths", JSONArray()))
        }
        val data = e.api.call("collection.delete", JSONObject().put("id", 1).put("mode", "with_tracks")).ok().data
        assertEquals(1, data.getInt("deleted_tracks")); assertFalse(data.has("released_uris"))
        assertEquals(listOf("content://b") to emptyList<String>(), e.ports.released)
    }

    @Test fun nothingToReleaseMeansNoCall() = runTest {
        val e = Env(this)
        e.core.responder = { okEnvelope(it.getLong("id"), JSONObject().put("removed", 0)) }
        e.api.call("library.remove")
        assertNull(e.ports.released)
    }

    @Test fun userPauseAndCancelUpdateShellFlagsOnlyOnSuccess() = runTest {
        val e = Env(this)
        e.api.call("queue.pause"); e.api.call("queue.cancel")
        assertEquals(listOf("onQueuePaused", "onQueueCancelled"), e.ports.calls)
        e.ports.calls.clear()
        e.core.responder = { errEnvelope(it.getLong("id"), "E_STATE") }
        e.api.call("queue.pause"); e.api.call("queue.cancel")
        assertTrue(e.ports.calls.isEmpty())
    }

    @Test fun snapshotGetsAndroidFields() = runTest {
        val e = Env(this)
        e.core.responder = { okEnvelope(it.getLong("id"), JSONObject().put("flags", JSONObject())) }
        val d = e.api.call("app.snapshot").ok().data
        assertTrue(d.getJSONObject("perms").getBoolean("record_audio"))
        assertEquals("none", d.getJSONObject("system").getString("thermal"))
        assertTrue(d.has("flags")); assertTrue(e.ports.snapshotSeen)
    }

    @Test fun diagInfoGetsAndroidFields() = runTest {
        val e = Env(this)
        e.core.responder = { okEnvelope(it.getLong("id"), JSONObject().put("versions", JSONObject().put("algo_version", 1))) }
        val d = e.api.call("diag.info").ok().data
        assertEquals("arm64-v8a", d.getString("abi")); assertEquals("none", d.getString("thermal")); assertTrue(d.getBoolean("battery_optimized")); assertTrue(d.has("versions"))
    }

    @Test fun argumentValidationOfShellCommands() = runTest {
        val e = Env(this)
        assertEquals(Protocol.E_BAD_REQUEST, e.api.call("library.pick", JSONObject().put("mode", "zip")).err().code)
        assertEquals(Protocol.E_BAD_REQUEST, e.api.call("library.pick", jsonOf("mode" to "files", "collection_id" to "abc")).err().code)
        assertEquals(Protocol.E_BAD_REQUEST, e.api.call("perm.request", JSONObject().put("name", "camera")).err().code)
        assertEquals(Protocol.E_BAD_REQUEST, e.api.call("app.open_system_settings", JSONObject().put("target", "wifi")).err().code)

        e.api.call("library.pick", jsonOf("mode" to "files", "collection_id" to 5))
        assertEquals("files" to 5L, e.ports.pickArgs)
        e.api.call("library.pick", jsonOf("mode" to "folder"))
        assertEquals("folder" to null, e.ports.pickArgs)
        e.api.call("app.open_system_settings", JSONObject().put("target", "battery"))
        assertTrue(e.ports.calls.contains("settings:battery"))
    }
}
