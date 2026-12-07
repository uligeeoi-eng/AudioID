package com.audioid.app.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import com.audioid.app.R
import com.audioid.app.ui.components.Banner
import com.audioid.app.ui.components.rememberTexts
import com.audioid.app.ui.nav.Route
import com.audioid.app.ui.store.AppState

/** Callbacks the host screen provides for banner actions (01 §5 table). */
data class BannerActions(
    val requestMic: () -> Unit = {},
    val resumeListen: () -> Unit = {},
    val resumeQueue: () -> Unit = {},
    val recompile: () -> Unit = {},
    val openBattery: () -> Unit = {},
    val openNotifications: () -> Unit = {},
)

private class Spec(val text: String, val label: String? = null, val action: () -> Unit = {})

/**
 * Global banners (01 §5), built from `AppState` only.
 * [skipWarnings] lets a screen that shows some warnings itself (Listen: the "degraded" card) avoid duplicates.
 */
@Composable
fun AppBanners(state: AppState, route: Route, actions: BannerActions, skipWarnings: Set<String> = emptySet()) {
    val t = rememberTexts()
    val configure = stringResource(R.string.action_settings_short)
    val items = buildList {
        if (route == Route.Listen) {
            if (!state.perms.recordAudio) add(Spec(stringResource(R.string.banner_mic_needed), stringResource(R.string.action_allow), actions.requestMic))
            if (state.flags.interruptedListen) add(Spec(stringResource(R.string.banner_listen_interrupted), stringResource(R.string.action_resume), actions.resumeListen))
        }
        if (state.flags.interruptedQueue) add(Spec(stringResource(R.string.banner_queue_interrupted), stringResource(R.string.action_continue), actions.resumeQueue))
        if (state.flags.outdatedCount > 0) add(Spec(stringResource(R.string.banner_outdated, state.flags.outdatedCount), stringResource(R.string.action_recompile), actions.recompile))
        state.warnings.filter { it !in skipWarnings }.sorted().forEach { code ->
            when (code) {
                "W_BATTERY_OPT" -> add(Spec(t.warning(code), configure, actions.openBattery))
                "W_NOTIF_DENIED" -> add(Spec(t.warning(code), configure, actions.openNotifications))
                else -> add(Spec(t.warning(code)))
            }
        }
    }
    if (items.isEmpty()) return
    Column(Modifier.padding(bottom = 12.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
        items.forEach { Banner(it.text, it.label, onAction = it.action) }
    }
}
