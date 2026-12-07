package com.audioid.app.testutil

import com.audioid.app.api.CoreResult
import com.audioid.app.audio.PcmSource
import com.audioid.app.nativebridge.Core
import com.audioid.app.shell.BackupPort
import com.audioid.app.shell.ImportPort
import com.audioid.app.shell.PermissionPort
import com.audioid.app.shell.ServicePort
import com.audioid.app.shell.SystemPort
import com.audioid.app.shell.jsonOf
import com.audioid.app.shell.ok
import kotlinx.coroutines.delay
import org.json.JSONObject

fun okEnvelope(id: Long, data: JSONObject = JSONObject()): String =
    JSONObject().put("v", 1).put("id", id).put("ok", true).put("data", data).toString()

fun errEnvelope(id: Long, code: String, retryable: Boolean = false): String =
    JSONObject().put("v", 1).put("id", id).put("ok", false)
        .put("error", JSONObject().put("code", code).put("message", code).put("retryable", retryable)).toString()

/** Scriptable stand-in for the Rust core. */
class FakeCore : Core {
    val requests = mutableListOf<JSONObject>()
    var responder: (JSONObject) -> String = { okEnvelope(it.getLong("id")) }

    val pushed = mutableListOf<Int>()
    val ticks = mutableListOf<Long>()
    var pushScript: (callIndex: Int) -> Int = { 0 }
    var tickScript: (callIndex: Int) -> Int = { 0 }

    override fun call(req: String): String {
        val o = JSONObject(req)
        requests += o
        return responder(o)
    }

    override fun push(pcm: ShortArray, len: Int, monoMs: Long): Int {
        pushed += len
        return pushScript(pushed.size)
    }

    override fun tick(monoMs: Long): Int {
        ticks += monoMs
        return tickScript(ticks.size)
    }

    override fun shutdown() = Unit

    fun commands(): List<String> = requests.map { it.getString("cmd") }
}

/** Records every call made through the ports; replies are configurable. */
class FakePorts : SystemPort, PermissionPort, ImportPort, BackupPort, ServicePort {
    val calls = mutableListOf<String>()
    var released: Pair<List<String>, List<String>>? = null
    var pickArgs: Pair<String, Long?>? = null
    var queueStartBody: suspend () -> CoreResult = { ok() }
    var snapshotSeen = false
    var slowMs = 0L

    // SystemPort
    override suspend fun hello(): JSONObject = jsonOf("protocol" to 1, "app_version" to "t", "algo_version" to 1, "android_api" to 34)
    override fun openSettings(target: String) { calls += "settings:$target" }
    override fun permsJson(): JSONObject = jsonOf("record_audio" to true, "notifications" to false, "battery_unrestricted" to false)
    override fun systemJson(): JSONObject = jsonOf("thermal" to "none", "storage_free_bytes" to 1L)
    override fun diagExtras(): JSONObject = jsonOf("abi" to "arm64-v8a", "thermal" to "none", "last_exit_reasons" to org.json.JSONArray(), "battery_optimized" to true)
    override fun onSnapshot(snapshot: JSONObject) { snapshotSeen = true }

    // PermissionPort
    override suspend fun request(name: String): CoreResult { calls += "perm:$name"; return ok(jsonOf("granted" to true, "permanently_denied" to false)) }

    // ImportPort
    override suspend fun pick(mode: String, collectionId: Long?): CoreResult { pickArgs = mode to collectionId; return ok(jsonOf("picked" to 0)) }
    override suspend fun scanSources(): CoreResult {
        if (slowMs > 0) delay(slowMs)
        return ok(jsonOf("checked" to 0, "missing" to 0, "changed" to 0))
    }
    override fun releaseAfterRemoval(releasedUris: List<String>, stagedPaths: List<String>) { released = releasedUris to stagedPaths }

    // BackupPort
    override suspend fun backupExport(): CoreResult { calls += "backup.export"; return ok() }
    override suspend fun backupImport(): CoreResult { calls += "backup.import"; return ok() }
    override suspend fun packExport(args: JSONObject): CoreResult { calls += "pack.export"; return ok() }
    override suspend fun packImport(args: JSONObject): CoreResult { calls += "pack.import"; return ok() }
    override suspend fun exportLogs(): CoreResult { calls += "diag.export_logs"; return ok() }

    // ServicePort
    override suspend fun queueStart(): CoreResult = queueStartBody()
    override suspend fun queueResume(): CoreResult { calls += "queue.resume"; return ok() }
    override suspend fun listenStart(): CoreResult { calls += "listen.start"; return ok() }
    override suspend fun listenStop(): CoreResult { calls += "listen.stop"; return ok() }
    override fun onQueuePaused() { calls += "onQueuePaused" }
    override fun onQueueCancelled() { calls += "onQueueCancelled" }
}

/** Shared virtual clock; every blocking `read` takes 100 ms like a real AudioRecord block. */
class TestClock {
    var now = 0L
}

class FakePcmSource(
    private val clock: TestClock,
    private val startOk: Boolean = true,
    private val readScript: (readIndex: Int) -> Int = { 4_410 },
) : PcmSource {
    var started = false
    var stopped = false
    var released = false
    var reads = 0

    override fun start(): Boolean {
        if (startOk) started = true
        return startOk
    }

    override fun read(buf: ShortArray, n: Int): Int {
        reads++
        clock.now += 100
        return readScript(reads)
    }

    override fun stop() { stopped = true }
    override fun release() { released = true }
}
