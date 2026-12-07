package com.audioid.app.saf

import android.net.Uri

/** Outcome of a system picker: no Activity alive, user cancelled, or a selection. */
sealed interface PickOutcome<out T> {
    data object NoUi : PickOutcome<Nothing>
    data object Cancelled : PickOutcome<Nothing>
    data class Selected<T>(val value: T) : PickOutcome<T>
}

/** Activity-side implementation (registered launchers). */
interface PickerImpl {
    suspend fun pickFiles(): PickOutcome<List<Uri>>
    suspend fun pickFolder(): PickOutcome<Uri>
    suspend fun createDocument(mime: String, suggestedName: String): PickOutcome<Uri>
    suspend fun openDocument(mimes: Array<String>): PickOutcome<Uri>
}

/** Stable facade over the (replaceable) Activity-bound picker. Without an Activity every call is [PickOutcome.NoUi]. */
class SystemPickers : PickerImpl {
    @Volatile private var impl: PickerImpl? = null

    fun attach(i: PickerImpl) {
        impl = i
    }

    fun detach(i: PickerImpl) {
        if (impl === i) impl = null
    }

    override suspend fun pickFiles() = impl?.pickFiles() ?: PickOutcome.NoUi
    override suspend fun pickFolder() = impl?.pickFolder() ?: PickOutcome.NoUi
    override suspend fun createDocument(mime: String, suggestedName: String) =
        impl?.createDocument(mime, suggestedName) ?: PickOutcome.NoUi
    override suspend fun openDocument(mimes: Array<String>) = impl?.openDocument(mimes) ?: PickOutcome.NoUi
}
