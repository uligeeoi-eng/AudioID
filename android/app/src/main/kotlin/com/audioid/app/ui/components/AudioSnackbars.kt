package com.audioid.app.ui.components

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Snackbar
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.buffer
import androidx.compose.ui.unit.dp
import com.audioid.app.R
import com.audioid.app.ui.model.UiMsg
import com.audioid.app.ui.store.AppStore
import com.audioid.app.ui.theme.Ui

/** Shows `AppStore.messages` as snackbars (errors by code, results). Error snackbars offer "Повторити" when retryable. */
@Composable
fun AudioSnackbars(store: AppStore, modifier: Modifier = Modifier) {
    val host = remember { SnackbarHostState() }
    val t = rememberTexts()
    val retryLabel = stringResource(R.string.action_retry)
    val c = Ui.c
    LaunchedEffect(store) {
        store.messages.buffer(capacity = 3, onBufferOverflow = BufferOverflow.DROP_OLDEST).collect { m ->
            when (m) {
                is UiMsg.Error -> {
                    val r = host.showSnackbar(t.error(m.code, m.reason), if (m.retry != null) retryLabel else null, duration = SnackbarDuration.Short)
                    if (r == SnackbarResult.ActionPerformed) m.retry?.invoke()
                }
                is UiMsg.CompileFinished -> host.showSnackbar(t.finished(m.done, m.failed))
                is UiMsg.Info -> host.showSnackbar(t.info(m))
            }
        }
    }
    Box(modifier.fillMaxWidth().navigationBarsPadding().padding(bottom = 80.dp, start = 12.dp, end = 12.dp), contentAlignment = Alignment.BottomCenter) {
        SnackbarHost(host) { data ->
            Snackbar(
                data, Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                shape = com.audioid.app.ui.theme.AudioShapes.control, containerColor = c.tx, contentColor = c.on, actionColor = c.on,
            )
        }
    }
}
