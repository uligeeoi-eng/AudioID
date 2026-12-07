package com.audioid.app.shell

import android.os.Build
import com.audioid.app.api.CoreResult
import com.audioid.app.system.ApiCaps
import com.audioid.app.system.ExitInfoReader
import com.audioid.app.system.SettingsOpener
import com.audioid.app.system.StorageGuard
import com.audioid.app.system.ThermalWatcher
import com.audioid.app.system.WarningCenter
import org.json.JSONObject
import java.util.concurrent.atomic.AtomicBoolean

/** K-only commands and the Android fields added to `app.snapshot` / `diag.info` (03 §5.2). */
class SystemPortImpl(
    private val invoker: CoreInvoker,
    private val appVersion: String,
    private val perms: () -> JSONObject,
    private val notificationsEnabled: () -> Boolean,
    private val batteryUnrestricted: () -> Boolean,
    private val thermal: ThermalWatcher,
    private val storage: StorageGuard,
    private val exitInfo: ExitInfoReader,
    private val warnings: WarningCenter,
    private val opener: SettingsOpener,
    private val scheduleSourceScan: () -> Unit,
) : SystemPort {

    @Volatile private var algoVersion: Int? = null
    private val scanScheduled = AtomicBoolean(false)

    override suspend fun hello(): JSONObject = jsonOf(
        "protocol" to Protocol.VERSION,
        "app_version" to appVersion,
        "algo_version" to algoVersion(),
        "android_api" to ApiCaps.sdk,
    )

    /** `app.hello` is K-only (00 §8.3), but ALGO_VERSION lives in Rust: read it once via `diag.info.versions` (D-S05). */
    private suspend fun algoVersion(): Int {
        algoVersion?.let { return it }
        val r = invoker.invoke("diag.info")
        val versions = (r as? CoreResult.Ok)?.data?.optJSONObject("versions")
        val v = versions?.optInt("algo_version", versions.optInt("algo", DEFAULT_ALGO_VERSION)) ?: return DEFAULT_ALGO_VERSION
        algoVersion = v
        return v
    }

    override fun openSettings(target: String) = opener.open(target)

    override fun permsJson(): JSONObject = perms()

    override fun systemJson(): JSONObject = jsonOf(
        "thermal" to thermal.current().wire,
        "storage_free_bytes" to storage.freeBytes(),
    )

    override fun diagExtras(): JSONObject = jsonOf(
        "abi" to Build.SUPPORTED_ABIS.firstOrNull(),
        "thermal" to thermal.current().wire,
        "last_exit_reasons" to exitInfo.toJson(),
        "battery_optimized" to !batteryUnrestricted(),
    )

    override fun onSnapshot(snapshot: JSONObject) {
        warnings.set(Protocol.W_NOTIF_DENIED, !notificationsEnabled(), reassert = true)
        warnings.set(Protocol.W_STORAGE_LOW, storage.isLow(), reassert = true)

        // W_BATTERY_OPT (03 §12): API 30+ — system kill seen in ApplicationExitInfo; API 28–29 — heuristic.
        val flags = snapshot.optJSONObject("flags")
        val interrupted = flags?.optBoolean("interrupted_listen", false) == true || flags?.optBoolean("interrupted_queue", false) == true
        val killEvidence = if (ApiCaps.hasExitInfo) exitInfo.hasSuspiciousKill() else true
        warnings.set(Protocol.W_BATTERY_OPT, !batteryUnrestricted() && interrupted && killEvidence, reassert = true)

        if (scanScheduled.compareAndSet(false, true)) scheduleSourceScan()   // once per process (03 §6.4)
    }

    private companion object {
        const val DEFAULT_ALGO_VERSION = 1
    }
}
