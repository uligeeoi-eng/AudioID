package com.audioid.app.shell

import com.audioid.app.api.CoreResult
import org.json.JSONObject

/*
 * Ports between the router and Android-bound collaborators. The router depends only on these interfaces,
 * so it is fully testable on the JVM; concrete classes live in saf/, perm/, backup/, service/, system/.
 */

interface SystemPort {
    suspend fun hello(): JSONObject
    fun openSettings(target: String)
    fun permsJson(): JSONObject
    fun systemJson(): JSONObject
    fun diagExtras(): JSONObject

    /** After a successful `app.snapshot` from Rust: re-evaluate warnings, schedule the one-off source scan. */
    fun onSnapshot(snapshot: JSONObject)
}

interface PermissionPort {
    suspend fun request(name: String): CoreResult
}

interface ImportPort {
    suspend fun pick(mode: String, collectionId: Long?): CoreResult
    suspend fun scanSources(): CoreResult

    /** After `library.remove` / `collection.delete`: release SAF grants and delete staging files. */
    fun releaseAfterRemoval(releasedUris: List<String>, stagedPaths: List<String>)
}

interface BackupPort {
    suspend fun backupExport(): CoreResult
    suspend fun backupImport(): CoreResult
    suspend fun packExport(args: JSONObject): CoreResult
    suspend fun packImport(args: JSONObject): CoreResult
    suspend fun exportLogs(): CoreResult
}

interface ServicePort {
    suspend fun queueStart(): CoreResult
    suspend fun queueResume(): CoreResult
    suspend fun listenStart(): CoreResult
    suspend fun listenStop(): CoreResult
    fun onQueuePaused()
    fun onQueueCancelled()
}
