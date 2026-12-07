package com.audioid.app.system

import android.os.Build
import androidx.annotation.ChecksSdkIntAtLeast

/** Pure values for a given SDK level — testable on the JVM for any API (03 §2.1). */
class ApiCapsValues(val sdk: Int) {
    val persistLimit: Int = if (sdk >= 30) 512 else 128       // persisted URI permissions
    val persistSafe: Int = persistLimit - 32                  // 480 / 96
    val hasThermalApi: Boolean = sdk >= 29                    // PowerManager thermal status
    val hasClientSilenced: Boolean = sdk >= 29                // AudioRecordingConfiguration.isClientSilenced
    val hasExitInfo: Boolean = sdk >= 30                      // ApplicationExitInfo
    val needsNotifPermission: Boolean = sdk >= 33             // POST_NOTIFICATIONS runtime
}

/**
 * The ONLY place where Android-version differences live (D-31). The rest of the code reads these
 * values and contains no `SDK_INT` checks. `@ChecksSdkIntAtLeast` lets lint accept guarded API calls.
 */
object ApiCaps {
    private val v = ApiCapsValues(Build.VERSION.SDK_INT)

    val sdk: Int get() = v.sdk
    val persistLimit: Int get() = v.persistLimit
    val persistSafe: Int get() = v.persistSafe

    val hasThermalApi: Boolean
        @ChecksSdkIntAtLeast(api = 29) get() = v.hasThermalApi
    val hasClientSilenced: Boolean
        @ChecksSdkIntAtLeast(api = 29) get() = v.hasClientSilenced
    val hasExitInfo: Boolean
        @ChecksSdkIntAtLeast(api = 30) get() = v.hasExitInfo
    val needsNotifPermission: Boolean
        @ChecksSdkIntAtLeast(api = 33) get() = v.needsNotifPermission
}
