package com.audioid.app.ui

import com.audioid.app.api.CoreResult
import com.audioid.app.fake.FakeCoreApi
import com.audioid.app.fake.Scenario
import com.audioid.app.ui.model.jsonOf
import com.audioid.app.ui.model.Selection
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** The fake must behave like the real core for everything the UI relies on (00 §8). */
class FakeCoreContractTest {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private fun api(s: Scenario = fast()) = FakeCoreApi(scope, s)
    private suspend fun FakeCoreApi.ok(cmd: String, a: JSONObject = JSONObject()) = (call(cmd, a) as CoreResult.Ok).data
    private suspend fun FakeCoreApi.err(cmd: String, a: JSONObject = JSONObject()) = (call(cmd, a) as CoreResult.Err).code

    @Test fun unknownAndInternalCommandsAreRejected() = runTest {
        val a = api()
        assertEquals("E_UNKNOWN_CMD", a.err("nope.nothing"))
        assertEquals("E_UNKNOWN_CMD", a.err("library.import"))        // §8.3a is shell-only
        assertEquals("E_UNKNOWN_CMD", a.err("pack.export_to_fd"))
        scope.cancel()
    }

    @Test fun libraryListPagingSortSearchFilter() = runTest {
        val a = api(fast(tracks = 450))
        val p1 = a.ok("library.list", jsonOf("sort" to jsonOf("key" to "name", "dir" to "asc"), "offset" to 0, "limit" to 200))
        val p2 = a.ok("library.list", jsonOf("sort" to jsonOf("key" to "name", "dir" to "asc"), "offset" to 200, "limit" to 200))
        assertEquals(450, p1.getInt("total")); assertEquals(200, p1.getJSONArray("rows").length()); assertEquals(200, p2.getJSONArray("rows").length())
        assertEquals("E_BAD_REQUEST", a.err("library.list", jsonOf("limit" to 201, "offset" to 0)))
        val names = (0 until 200).map { p1.getJSONArray("rows").getJSONObject(it).getString("name").lowercase() }
        assertEquals(names.sortedWith(String.CASE_INSENSITIVE_ORDER), names)
        // case-insensitive Unicode search
        val found = a.ok("library.list", jsonOf("q" to "ПІСНЯ_0002", "offset" to 0, "limit" to 10))
        assertEquals(1, found.getInt("total"))
        // status filter and desc sort by duration
        val failed = a.ok("library.list", jsonOf("statuses" to JSONArray(listOf("failed")), "offset" to 0, "limit" to 200))
        (0 until failed.getJSONArray("rows").length()).forEach { assertEquals("failed", failed.getJSONArray("rows").getJSONObject(it).getString("status")) }
        val d = a.ok("library.list", jsonOf("sort" to jsonOf("key" to "duration", "dir" to "desc"), "offset" to 0, "limit" to 50)).getJSONArray("rows")
        val durs = (0 until d.length()).map { d.getJSONObject(it).getLong("duration_ms") }
        assertEquals(durs.sortedDescending(), durs)
        scope.cancel()
    }

    @Test fun collectionRulesAndDeleteModes() = runTest {
        val a = api(fast(tracks = 60).copy(libraries = 0))
        val c1 = a.ok("collection.create", jsonOf("name" to "  Вечірка ")).getJSONObject("collection")
        assertEquals("Вечірка", c1.getString("name"))
        assertEquals("E_NAME_EXISTS", a.err("collection.create", jsonOf("name" to "вечірка")))     // case-insensitive
        assertEquals("E_BAD_REQUEST", a.err("collection.create", jsonOf("name" to "")))
        assertEquals("E_BAD_REQUEST", a.err("collection.create", jsonOf("name" to "x".repeat(61))))
        val c2 = a.ok("collection.create", jsonOf("name" to "Дорога")).getJSONObject("collection")
        assertEquals("E_NAME_EXISTS", a.err("collection.rename", jsonOf("id" to c2.getLong("id"), "name" to "ВЕЧІРКА")))
        assertEquals("E_NOT_FOUND", a.err("collection.rename", jsonOf("id" to 999, "name" to "q")))
        // membership with all_matching selection
        val sel = Selection.AllMatching(statuses = listOf("compiled")).toJson()
        val add = a.ok("collection.add_tracks", jsonOf("id" to c1.getLong("id"), "selection" to sel))
        assertTrue(add.getInt("added") > 0)
        val add2 = a.ok("collection.add_tracks", jsonOf("id" to c1.getLong("id"), "selection" to sel))
        assertEquals(0, add2.getInt("added")); assertEquals(add.getInt("added"), add2.getInt("already_members"))
        val list = a.ok("collection.list")
        assertEquals(add.getInt("added"), list.getJSONArray("collections").getJSONObject(0).getInt("exclusive_count"))
        // share half with the second library, then delete the first with its tracks: shared ones are kept
        val some = a.ok("library.list", jsonOf("statuses" to JSONArray(listOf("compiled")), "offset" to 0, "limit" to 5)).getJSONArray("rows")
        val ids = (0 until 5).map { some.getJSONObject(it).getLong("id") }
        a.ok("collection.add_tracks", jsonOf("id" to c2.getLong("id"), "selection" to Selection.Ids(ids).toJson()))
        val del = a.ok("collection.delete", jsonOf("id" to c1.getLong("id"), "mode" to "with_tracks"))
        assertEquals(add.getInt("added") - 5, del.getInt("deleted_tracks")); assertEquals(5, del.getInt("kept_tracks"))
        scope.cancel()
    }

    @Test fun settingsClampAndValidate() = runTest {
        val a = api()
        val v = a.ok("settings.set", jsonOf("patch" to jsonOf("listen.window_s" to 3, "compile.concurrency" to 99, "ui.theme" to "dark"))).getJSONObject("values")
        assertEquals(8, v.getInt("listen.window_s")); assertEquals(4, v.getInt("compile.concurrency")); assertEquals("dark", v.getString("ui.theme"))
        assertEquals("E_BAD_REQUEST", a.err("settings.set", jsonOf("patch" to jsonOf("ui.theme" to "pink"))))
        assertEquals("E_BAD_REQUEST", a.err("settings.set", jsonOf("patch" to jsonOf("nope" to 1))))
        scope.cancel()
    }

    @Test fun robustListeningReportsTheWiderWindow() = runTest {
        val a = api()
        assertEquals(10_000L, a.ok("listen.state").getLong("window_ms"))
        a.ok("settings.set", jsonOf("patch" to jsonOf("listen.robust" to true)))
        assertEquals(20_000L, a.ok("listen.state").getLong("window_ms"))
        scope.cancel()
    }

    @Test fun robustIsFixedWhenListeningStarts() = runTest {
        val a = api()
        a.ok("listen.start")
        a.ok("settings.set", jsonOf("patch" to jsonOf("listen.robust" to true)))
        assertEquals(10_000L, a.ok("listen.state").getLong("window_ms"))
        val b = api()
        b.ok("settings.set", jsonOf("patch" to jsonOf("listen.robust" to true)))
        b.ok("listen.start")
        b.ok("settings.set", jsonOf("patch" to jsonOf("listen.robust" to false)))
        assertEquals(20_000L, b.ok("listen.state").getLong("window_ms"))
        scope.cancel()
    }

    @Test fun packRules() = runTest {
        val a = api()
        assertEquals("E_BAD_REQUEST", a.err("pack.export", jsonOf("collection_id" to 1, "selection" to jsonOf("ids" to JSONArray()))))
        val r = a.ok("pack.import")                                   // without collection_id -> NEW library
        assertEquals("Імпортована бібліотека", r.getJSONObject("collection").getString("name"))
        assertEquals("Імпортована бібліотека (2)", a.ok("pack.import").getJSONObject("collection").getString("name"))
        assertEquals("E_PACK_INCOMPATIBLE", FakeCoreApi(scope, fast().copy(packError = "incompatible")).err("pack.import"))
        scope.cancel()
    }

    @Test fun queueRunsAndFinishes() = runTest {
        val a = api(fast(tracks = 40).copy(queued = 4))
        val finished = kotlinx.coroutines.CompletableDeferred<JSONObject>()
        val job = scope.launch0 { a.events.collect { if (it.name == "queue.finished") finished.complete(it.data) } }
        kotlinx.coroutines.delay(30)
        val st = a.ok("queue.start")
        assertEquals("running", st.getString("state")); assertEquals(4, st.getInt("total"))
        val f = kotlinx.coroutines.withTimeout(8000) { finished.await() }
        assertEquals(4, f.getInt("done") + f.getInt("failed"))
        assertEquals("idle", a.ok("queue.state").getString("state")); assertEquals(0, a.ok("queue.state").getInt("remaining"))
        job.cancel(); scope.cancel()
    }

    @Test fun backupImportOnlyWhenIdle() = runTest {
        val a = api(fast(tracks = 30).copy(queued = 3))
        a.ok("queue.start")
        assertEquals("E_STATE", a.err("backup.import"))
        scope.cancel()
    }

    @Test fun listenNeedsPermissionAndIndex() = runTest {
        assertEquals("E_PERMISSION", FakeCoreApi(scope, fast().copy(perm = "denied")).err("listen.start"))
        assertEquals("E_INDEX_EMPTY", FakeCoreApi(scope, fast(tracks = 0)).err("listen.start"))
        scope.cancel()
    }

    private fun CoroutineScope.launch0(b: suspend () -> Unit) = this.launch(start = kotlinx.coroutines.CoroutineStart.UNDISPATCHED) { b() }
}
