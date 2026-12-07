package com.audioid.app.shell

import com.audioid.app.api.CoreResult
import org.json.JSONObject

/**
 * Routing table for UI commands (03 §5.2, 00 §8.3). Pass-through commands are forwarded to Rust unchanged;
 * Android-side steps are delegated to ports. Internal commands (00 §8.3a) have NO route here.
 */
class CommandRouter(
    private val invoker: CoreInvoker,
    private val system: SystemPort,
    private val permissions: PermissionPort,
    private val imports: ImportPort,
    private val backups: BackupPort,
    private val services: ServicePort,
) {
    private val table: Map<String, suspend (JSONObject) -> CoreResult> = buildTable()

    fun hasRoute(cmd: String): Boolean = table.containsKey(cmd)

    suspend fun route(cmd: String, args: JSONObject): CoreResult {
        val handler = table[cmd] ?: return err(Protocol.E_UNKNOWN_CMD, message = "no route for $cmd")
        return try {
            handler(args)
        } catch (e: BadArgsException) {
            err(Protocol.E_BAD_REQUEST, message = e.message ?: "bad arguments")
        }
    }

    private fun buildTable(): Map<String, suspend (JSONObject) -> CoreResult> {
        val t = HashMap<String, suspend (JSONObject) -> CoreResult>()

        // K — local
        t["app.hello"] = { _ -> ok(system.hello()) }
        t["app.open_system_settings"] = { a ->
            val target = a.optString("target", "")
            if (target !in SETTINGS_TARGETS) throw BadArgsException("target must be one of $SETTINGS_TARGETS")
            system.openSettings(target)
            ok()
        }
        t["perm.request"] = { a ->
            val name = a.optString("name", "")
            if (name !in PERMISSION_NAMES) throw BadArgsException("name must be one of $PERMISSION_NAMES")
            permissions.request(name)
        }

        // R — forwarded as is
        for (cmd in Protocol.PASSTHROUGH) {
            t[cmd] = { a -> invoker.invoke(cmd, a) }
        }
        // …with a shell-side effect after success (user pause flags, 03 §8.1)
        t["queue.pause"] = { a -> invoker.invoke("queue.pause", a).also { if (it is CoreResult.Ok) services.onQueuePaused() } }
        t["queue.cancel"] = { a -> invoker.invoke("queue.cancel", a).also { if (it is CoreResult.Ok) services.onQueueCancelled() } }

        // K+R
        t["app.snapshot"] = { a ->
            val r = invoker.invoke("app.snapshot", a)
            if (r is CoreResult.Ok) {
                r.data.put("perms", system.permsJson())
                r.data.put("system", system.systemJson())
                system.onSnapshot(r.data)
            }
            r
        }
        t["diag.info"] = { a ->
            val r = invoker.invoke("diag.info", a)
            if (r is CoreResult.Ok) {
                val extra = system.diagExtras()
                for (k in extra.keys()) r.data.put(k, extra.get(k))
            }
            r
        }

        // K→R and R→K
        t["queue.start"] = { _ -> services.queueStart() }
        t["queue.resume"] = { _ -> services.queueResume() }
        t["listen.start"] = { _ -> services.listenStart() }
        t["listen.stop"] = { _ -> services.listenStop() }
        t["library.pick"] = { a ->
            val mode = a.optString("mode", "")
            if (mode != "files" && mode != "folder") throw BadArgsException("mode must be 'files' or 'folder'")
            imports.pick(mode, a.optIdOrNull("collection_id"))
        }
        t["library.scan_sources"] = { _ -> imports.scanSources() }
        t["library.remove"] = { a -> removeAndRelease("library.remove", a) }
        t["collection.delete"] = { a -> removeAndRelease("collection.delete", a) }
        t["backup.export"] = { _ -> backups.backupExport() }
        t["backup.import"] = { _ -> backups.backupImport() }
        t["pack.export"] = { a -> backups.packExport(a) }
        t["pack.import"] = { a -> backups.packImport(a) }
        t["diag.export_logs"] = { _ -> backups.exportLogs() }

        return t
    }

    /** Rust returns `released_uris`/`staged_paths`; the shell acts on them and strips them from the UI reply (00 §8.3). */
    private suspend fun removeAndRelease(cmd: String, args: JSONObject): CoreResult {
        val r = invoker.invoke(cmd, args)
        if (r is CoreResult.Ok) {
            val released = r.data.optJSONArray("released_uris").toStringList()
            val staged = r.data.optJSONArray("staged_paths").toStringList()
            r.data.remove("released_uris")
            r.data.remove("staged_paths")
            if (released.isNotEmpty() || staged.isNotEmpty()) imports.releaseAfterRemoval(released, staged)
        }
        return r
    }

    private companion object {
        val SETTINGS_TARGETS = setOf("app", "battery", "notifications")
        val PERMISSION_NAMES = setOf("record_audio", "notifications")
    }
}
