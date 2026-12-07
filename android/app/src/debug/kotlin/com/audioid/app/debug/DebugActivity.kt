package com.audioid.app.debug

import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.lifecycle.ViewModel
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.viewModelScope
import com.audioid.app.fake.FakeCoreApi
import com.audioid.app.fake.Scenario
import com.audioid.app.ui.AudioIdRoot
import com.audioid.app.ui.store.AppStore

/** Holds the fake core and the store across rotation. */
class DebugHolder(api: FakeCoreApi, scope: kotlinx.coroutines.CoroutineScope) : ViewModel() {
    val store = AppStore(api, scope).also { it.start() }
}

/**
 * Debug-only stand-alone host (01 §11): runs the whole UI against `FakeCoreApi`, no Rust, no shell.
 * `adb shell am start -n <applicationId>/com.audioid.app.debug.DebugActivity --es mock interrupted --es perm blocked`
 * (default scenario when `mock` is absent). In the merged project the real MainActivity always uses CoreApiImpl; mocks are reached only through this activity.
 */
class DebugActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val holder = ViewModelProvider(this, object : ViewModelProvider.Factory {
            @Suppress("UNCHECKED_CAST")
            override fun <T : ViewModel> create(modelClass: Class<T>): T {
                // the scope lives as long as the holder; the holder is a ViewModel so its scope is its own
                val tmp = object : ViewModel() {}
                return DebugHolder(
                    FakeFromIntent.create(intent, assets, tmp.viewModelScope) ?: FakeCoreApi(tmp.viewModelScope, Scenario()),
                    tmp.viewModelScope,
                ) as T
            }
        })[DebugHolder::class.java]
        setContent { AudioIdRoot(holder.store, onCloseApp = { finish() }) }
    }
}
