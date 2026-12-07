package com.audioid.app.system

import android.app.Activity
import android.app.Application
import android.os.Bundle
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import java.util.concurrent.atomic.AtomicInteger

/**
 * `visible == true` between ON_START and ON_STOP of the Activity (03 §11). Internal shell state
 * (used by ListenService preconditions and EventHub), not a UI event.
 */
class AppVisibility : Application.ActivityLifecycleCallbacks {
    private val started = AtomicInteger(0)
    private val state = MutableStateFlow(false)

    val flow: StateFlow<Boolean> get() = state
    val visible: Boolean get() = state.value

    override fun onActivityStarted(activity: Activity) {
        started.incrementAndGet()
        state.value = true
    }

    override fun onActivityStopped(activity: Activity) {
        if (started.decrementAndGet() <= 0) {
            started.set(0)
            state.value = false
        }
    }

    override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) = Unit
    override fun onActivityResumed(activity: Activity) = Unit
    override fun onActivityPaused(activity: Activity) = Unit
    override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) = Unit
    override fun onActivityDestroyed(activity: Activity) = Unit
}
