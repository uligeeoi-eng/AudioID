package com.audioid.app

import com.audioid.app.api.CoreResult
import com.audioid.app.api.CoreStartup
import com.audioid.app.diag.NoopLog
import com.audioid.app.shell.CommandRouter
import com.audioid.app.shell.CoreApiImpl
import com.audioid.app.shell.CoreInvoker
import com.audioid.app.shell.EventHub
import com.audioid.app.shell.Protocol
import com.audioid.app.testutil.FakeCore
import com.audioid.app.testutil.FakePorts
import com.audioid.app.testutil.okEnvelope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.runTest
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test
import java.io.File

/**
 * B-003: the shell (`CoreApiImpl` → `CommandRouter` → `CoreInvoker`) against the shared contract fixtures in
 * `docs/contract-fixtures` (00 §14 L2) — the same files `ContractFixturesTest` (UI side) and the Rust `fixtures_tests`
 * (core side) use. A scripted core answers what the fixture says Rust answers; the shell has to pass it on unchanged
 * or complete it with the Android fields, as 00 §8.3 says.
 */
@OptIn(ExperimentalCoroutinesApi::class)
class ShellContractFixturesTest {
    private val dir = File("../../docs/contract-fixtures")

    private class Env(scope: TestScope) {
        val core = FakeCore()
        val ports = FakePorts()
        val invoker = CoreInvoker(core, Dispatchers.Unconfined, Dispatchers.Unconfined, NoopLog)
        val router = CommandRouter(invoker, ports, ports, ports, ports, ports)
        val hub = EventHub(scope.backgroundScope, { true }, NoopLog)
        val state = MutableStateFlow<CoreStartup>(CoreStartup.Ready)
        val api = CoreApiImpl(router, hub, state, NoopLog, StandardTestDispatcher(scope.testScheduler))
    }

    // ---------- fixture helpers (notation: docs/contract-fixtures/README.md) ----------
    private fun commandFiles(): List<File> =
        dir.listFiles { f -> f.extension == "json" && f.name !in setOf("events.json", "types.json") }!!.sortedBy { it.name }

    private fun cases(cmd: String): List<JSONObject> {
        val a = JSONObject(File(dir, "$cmd.json").readText()).getJSONArray("cases")
        return (0 until a.length()).map { a.getJSONObject(it) }
    }

    /** Fixture notation → the JSON a real core sends: the optional-key mark `key?` becomes `key`. */
    private fun plain(x: Any?): Any? = when (x) {
        is JSONObject -> JSONObject().also { o -> x.keys().forEach { k -> o.put(k.removeSuffix("?"), plain(x.get(k))) } }
        is JSONArray -> JSONArray().also { a -> for (i in 0 until x.length()) a.put(plain(x.get(i))) }
        else -> x
    }

    private fun keysOf(o: JSONObject): Set<String> = o.keys().asSequence().toSet()

    /** Deep equality of two JSON values; numbers compare by value, so 2 and 2.0 are the same. */
    private fun same(path: String, want: Any?, got: Any?, problems: MutableList<String>) {
        when {
            want is JSONObject && got is JSONObject -> {
                val w = keysOf(want)
                val g = keysOf(got)
                if (w != g) problems += "$path: keys ${w.sorted()} != ${g.sorted()}"
                for (k in w intersect g) same("$path.$k", want.get(k), got.get(k), problems)
            }
            want is JSONArray && got is JSONArray -> {
                if (want.length() != got.length()) problems += "$path: length ${want.length()} != ${got.length()}"
                else for (i in 0 until want.length()) same("$path[$i]", want.get(i), got.get(i), problems)
            }
            want is Number && got is Number -> if (want.toDouble() != got.toDouble()) problems += "$path: $want != $got"
            want == got -> Unit
            else -> problems += "$path: $want != $got"
        }
    }

    // ---------- 1. every command of the fixtures is known to the shell ----------
    @Test fun everyFixtureCommandHasAShellRouteOrIsInternal() = runTest {
        val e = Env(this)
        val names = commandFiles().map { it.nameWithoutExtension }
        assertTrue("too few fixtures (${names.size})", names.size >= 40)
        for (n in names) {
            if (n in Protocol.INTERNAL) assertFalse("$n is internal, the UI must not reach it", e.router.hasRoute(n))
            else assertTrue("$n has a fixture but no route in the shell", e.router.hasRoute(n))
        }
    }

    // ---------- 2. commands forwarded unchanged ----------
    @Test fun passThroughCommandsForwardTheFixtureRequestAndReplyUnchanged() = runTest {
        var checked = 0
        for (cmd in Protocol.PASSTHROUGH) {
            for (c in cases(cmd)) {
                if (!c.has("ok") || c.has("scenario")) continue
                val name = "$cmd [${c.getString("name")}]"
                val reply = plain(c.getJSONObject("ok")) as JSONObject
                val args = c.getJSONObject("args")
                val e = Env(this)
                e.core.responder = { okEnvelope(it.getLong("id"), reply) }

                val got = e.api.call(cmd, args)
                assertTrue("$name: $got", got is CoreResult.Ok)
                val problems = mutableListOf<String>()
                same("$name reply", reply, (got as CoreResult.Ok).data, problems)
                val sent = e.core.requests.last()
                assertEquals(name, cmd, sent.getString("cmd"))
                same("$name args", args, sent.getJSONObject("args"), problems)
                if (problems.isNotEmpty()) fail("shell changed what it should only forward:\n" + problems.joinToString("\n"))
                checked++
            }
        }
        assertTrue("too few cases checked ($checked)", checked >= 20)
    }

    @Test fun rustErrorsOfTheFixturesKeepCodeRetryableAndDetails() = runTest {
        var checked = 0
        for (cmd in Protocol.PASSTHROUGH) {
            for (c in cases(cmd)) {
                if (!c.has("err")) continue
                val name = "$cmd [${c.getString("name")}]"
                val err = c.getJSONObject("err")
                val e = Env(this)
                e.core.responder = {
                    JSONObject().put("v", 1).put("id", it.getLong("id")).put("ok", false).put(
                        "error",
                        JSONObject().put("code", err.getString("code")).put("message", "m")
                            .put("retryable", err.getBoolean("retryable")).put("details", err.getJSONObject("details")),
                    ).toString()
                }

                val got = e.api.call(cmd, c.getJSONObject("args"))
                assertTrue("$name: $got", got is CoreResult.Err)
                val r = got as CoreResult.Err
                assertEquals("$name: code", err.getString("code"), r.code)
                assertEquals("$name: retryable", err.getBoolean("retryable"), r.retryable)
                val problems = mutableListOf<String>()
                same("$name details", err.getJSONObject("details"), r.details, problems)
                if (problems.isNotEmpty()) fail(problems.joinToString("\n"))
                checked++
            }
        }
        assertTrue("too few error cases checked ($checked)", checked >= 5)
    }

    // ---------- 3. Rust answers, Kotlin adds fields (K+R) ----------
    @Test fun snapshotAndDiagInfoAreCompletedToTheFixtureShape() = runTest {
        val androidKeys = mapOf(
            "app.snapshot" to listOf("perms", "system"),
            "diag.info" to listOf("abi", "thermal", "battery_optimized", "last_exit_reasons"),
        )
        for ((cmd, added) in androidKeys) {
            val c = cases(cmd).first { it.has("ok") }
            val full = plain(c.getJSONObject("ok")) as JSONObject
            val rustPart = JSONObject(full.toString())
            added.forEach { rustPart.remove(it) }
            val e = Env(this)
            e.core.responder = { okEnvelope(it.getLong("id"), rustPart) }

            val got = (e.api.call(cmd, c.getJSONObject("args")) as CoreResult.Ok).data
            assertEquals("$cmd: top-level keys", keysOf(full), keysOf(got))
            val problems = mutableListOf<String>()
            for (k in keysOf(rustPart)) same("$cmd.$k", rustPart.get(k), got.get(k), problems)
            if (problems.isNotEmpty()) fail("shell changed the Rust part of $cmd:\n" + problems.joinToString("\n"))
            for (k in added) {
                val want = full.get(k)
                val actual = got.get(k)
                assertEquals("$cmd.$k: type", want.javaClass, actual.javaClass)
                if (want is JSONObject) assertEquals("$cmd.$k: keys", keysOf(want), keysOf(actual as JSONObject))
            }
        }
    }
}
