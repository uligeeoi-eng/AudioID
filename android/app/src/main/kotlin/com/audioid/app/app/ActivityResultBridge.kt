package com.audioid.app.app

import android.net.Uri
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.app.ActivityCompat
import com.audioid.app.perm.RuntimePermissionRequester
import com.audioid.app.saf.CreateDoc
import com.audioid.app.saf.OpenLocalTree
import com.audioid.app.saf.OpenMp3Documents
import com.audioid.app.saf.PickOutcome
import com.audioid.app.saf.PickerImpl
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

/**
 * Activity-bound launchers (registered in `onCreate`, before STARTED) exposed as suspend functions.
 * One system dialog at a time. If the Activity goes away while a dialog is open, [release] unblocks the caller.
 */
class ActivityResultBridge(private val activity: ComponentActivity) : PickerImpl, RuntimePermissionRequester {
    private val dialogLock = Mutex()

    private var filesWait: CompletableDeferred<List<Uri>>? = null
    private var folderWait: CompletableDeferred<Uri?>? = null
    private var createWait: CompletableDeferred<Uri?>? = null
    private var openWait: CompletableDeferred<Uri?>? = null
    private var permWait: CompletableDeferred<Boolean>? = null

    private val filesLauncher = activity.registerForActivityResult(OpenMp3Documents()) { filesWait?.complete(it) }
    private val folderLauncher = activity.registerForActivityResult(OpenLocalTree()) { folderWait?.complete(it) }
    private val createLauncher = activity.registerForActivityResult(CreateDoc()) { createWait?.complete(it) }
    private val openLauncher = activity.registerForActivityResult(ActivityResultContracts.OpenDocument()) { openWait?.complete(it) }
    private val permLauncher = activity.registerForActivityResult(ActivityResultContracts.RequestPermission()) { permWait?.complete(it) }

    override suspend fun pickFiles(): PickOutcome<List<Uri>> = dialogLock.withLock {
        val d = CompletableDeferred<List<Uri>>().also { filesWait = it }
        withContext(Dispatchers.Main) { filesLauncher.launch(Unit) }
        val r = d.await()
        filesWait = null
        if (r.isEmpty()) PickOutcome.Cancelled else PickOutcome.Selected(r)
    }

    override suspend fun pickFolder(): PickOutcome<Uri> = dialogLock.withLock {
        val d = CompletableDeferred<Uri?>().also { folderWait = it }
        withContext(Dispatchers.Main) { folderLauncher.launch(Unit) }
        val r = d.await()
        folderWait = null
        if (r == null) PickOutcome.Cancelled else PickOutcome.Selected(r)
    }

    override suspend fun createDocument(mime: String, suggestedName: String): PickOutcome<Uri> = dialogLock.withLock {
        val d = CompletableDeferred<Uri?>().also { createWait = it }
        withContext(Dispatchers.Main) { createLauncher.launch(mime to suggestedName) }
        val r = d.await()
        createWait = null
        if (r == null) PickOutcome.Cancelled else PickOutcome.Selected(r)
    }

    override suspend fun openDocument(mimes: Array<String>): PickOutcome<Uri> = dialogLock.withLock {
        val d = CompletableDeferred<Uri?>().also { openWait = it }
        withContext(Dispatchers.Main) { openLauncher.launch(mimes) }
        val r = d.await()
        openWait = null
        if (r == null) PickOutcome.Cancelled else PickOutcome.Selected(r)
    }

    override suspend fun request(permission: String): Boolean = dialogLock.withLock {
        val d = CompletableDeferred<Boolean>().also { permWait = it }
        withContext(Dispatchers.Main) { permLauncher.launch(permission) }
        val r = d.await()
        permWait = null
        r
    }

    override fun shouldShowRationale(permission: String): Boolean =
        ActivityCompat.shouldShowRequestPermissionRationale(activity, permission)

    /** Activity destroyed: complete everything that is still waiting so no caller hangs. */
    fun release() {
        filesWait?.complete(emptyList())
        folderWait?.complete(null)
        createWait?.complete(null)
        openWait?.complete(null)
        permWait?.complete(false)
    }
}
