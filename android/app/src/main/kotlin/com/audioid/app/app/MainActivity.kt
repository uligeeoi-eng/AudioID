package com.audioid.app.app

import android.content.Intent
import android.os.Bundle
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import com.audioid.app.ui.AudioIdRoot
import kotlinx.coroutines.launch

/**
 * Hosts the Compose UI and the system launchers (03 §11). No screen code, no business logic.
 * Not re-created on configuration changes (`configChanges` in the manifest).
 */
class MainActivity : ComponentActivity() {
    private lateinit var bridge: ActivityResultBridge
    private var pendingResumeListen = false

    /** Registered BEFORE `setContent`, so it runs last — only when the UI did not consume "back". */
    private val rootBack = object : OnBackPressedCallback(true) {
        override fun handleOnBackPressed() {
            if (AppGraph.anyServiceRunning()) moveTaskToBack(true) else finish()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()   // AudioIdRoot re-applies bar styles for the current theme (01 §3)
        super.onCreate(savedInstanceState)
        window.attributes = window.attributes.apply {
            layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        }
        bridge = ActivityResultBridge(this)
        AppGraph.attachActivity(bridge)
        onBackPressedDispatcher.addCallback(this, rootBack)
        handleIntent(intent)
        setContent { AudioIdRoot(AppGraph.store, onCloseApp = { finish() }) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleIntent(intent)
    }

    override fun onStart() {
        super.onStart()
        AppGraph.permissions.emitChanged()   // perm.changed on ON_START (03 §10)
    }

    override fun onResume() {
        super.onResume()
        if (pendingResumeListen) {
            pendingResumeListen = false
            // the Activity is visible now: restart listening exactly as the UI would (03 §8.2)
            AppGraph.appScope.launch {
                AppGraph.coreApi.call("listen.start")
                AppGraph.navigation.request("listen")
            }
        }
    }

    override fun onDestroy() {
        AppGraph.detachActivity(bridge)
        bridge.release()
        super.onDestroy()
    }

    private fun handleIntent(intent: Intent?) {
        if (intent == null) return
        intent.getStringExtra(AppIntents.EXTRA_OPEN)?.let { AppGraph.navigation.request(it) }
        if (intent.getBooleanExtra(AppIntents.EXTRA_RESUME_LISTEN, false)) pendingResumeListen = true
        // consume, so that re-delivery of the same intent (recreate) does not repeat the action
        intent.removeExtra(AppIntents.EXTRA_OPEN)
        intent.removeExtra(AppIntents.EXTRA_RESUME_LISTEN)
    }
}
