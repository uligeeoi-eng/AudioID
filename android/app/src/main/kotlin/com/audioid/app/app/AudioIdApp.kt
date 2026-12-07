package com.audioid.app.app

import android.app.Application
import com.audioid.app.notify.Channels

/** Process entry: builds the object graph, creates notification channels, starts the Rust core (03 §4). */
class AudioIdApp : Application() {
    override fun onCreate() {
        super.onCreate()
        AppGraph.init(this)
        AppGraph.store                 // subscribes the UI store to CoreApi.events before the core can emit anything
        Channels.ensure(this)
        AppGraph.startCore()
    }
}
