package com.audioid.app.perm

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.PowerManager
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import com.audioid.app.api.CoreResult
import com.audioid.app.shell.PermissionPort
import com.audioid.app.shell.Protocol
import com.audioid.app.shell.err
import com.audioid.app.shell.errState
import com.audioid.app.shell.jsonOf
import com.audioid.app.shell.ok
import com.audioid.app.system.ApiCaps
import com.audioid.app.system.PlatformPrefs
import com.audioid.app.system.SettingsOpener
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONObject

/** Implemented by the Activity (launchers are registered in `onCreate`). */
interface RuntimePermissionRequester {
    /** Shows the system dialog; returns whether the permission is now granted. */
    suspend fun request(permission: String): Boolean
    fun shouldShowRationale(permission: String): Boolean
}

/** Permissions state and requests (03 §10). */
class PermissionCoordinator(
    private val ctx: Context,
    private val prefs: PlatformPrefs,
    private val opener: SettingsOpener,
    private val emit: (name: String, data: JSONObject) -> Unit,
) : PermissionPort {

    @Volatile private var requester: RuntimePermissionRequester? = null
    private val mutex = Mutex()

    fun attach(r: RuntimePermissionRequester) {
        requester = r
    }

    fun detach(r: RuntimePermissionRequester) {
        if (requester === r) requester = null
    }

    fun hasRecordAudio(): Boolean =
        ContextCompat.checkSelfPermission(ctx, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    fun notificationsEnabled(): Boolean = NotificationManagerCompat.from(ctx).areNotificationsEnabled()

    fun batteryUnrestricted(): Boolean =
        (ctx.getSystemService(Context.POWER_SERVICE) as PowerManager).isIgnoringBatteryOptimizations(ctx.packageName)

    fun permsJson(): JSONObject = jsonOf(
        "record_audio" to hasRecordAudio(),
        "notifications" to notificationsEnabled(),
        "battery_unrestricted" to batteryUnrestricted(),
    )

    /** `perm.changed` (Kotlin → UI): on Activity ON_START and after every request result. */
    fun emitChanged() {
        emit("perm.changed", jsonOf("record_audio" to hasRecordAudio(), "notifications" to notificationsEnabled()))
    }

    override suspend fun request(name: String): CoreResult = mutex.withLock {
        when (name) {
            "record_audio" -> requestRuntime(Manifest.permission.RECORD_AUDIO, name, hasRecordAudio())
            "notifications" ->
                if (ApiCaps.needsNotifPermission) {
                    requestRuntime(Manifest.permission.POST_NOTIFICATIONS, name, notificationsEnabled())
                } else {
                    // Android 9–12: no runtime permission; the user can only switch notifications off in system settings.
                    opener.open("notifications")
                    ok(result(granted = notificationsEnabled(), permanentlyDenied = false))
                }
            else -> err(Protocol.E_BAD_REQUEST, message = "unknown permission $name")
        }
    }

    private suspend fun requestRuntime(permission: String, name: String, alreadyGranted: Boolean): CoreResult {
        if (alreadyGranted) return ok(result(granted = true, permanentlyDenied = false))
        val r = requester ?: return errState("not_visible")
        val askedBefore = prefs.wasAsked(name)
        prefs.markAsked(name)
        val granted = r.request(permission)
        // permanently denied = denied, no rationale to show, and we have asked before (03 §10)
        val permanent = !granted && !r.shouldShowRationale(permission) && askedBefore
        emitChanged()
        return ok(result(granted, permanent))
    }

    private fun result(granted: Boolean, permanentlyDenied: Boolean) =
        jsonOf("granted" to granted, "permanently_denied" to permanentlyDenied)
}
