package com.audioid.app.ui.screens.listen

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.audioid.app.R
import com.audioid.app.ui.components.AudioButton
import com.audioid.app.ui.components.AudioCard
import com.audioid.app.ui.components.Banner
import com.audioid.app.ui.components.Bar
import com.audioid.app.ui.components.BtnKind
import com.audioid.app.ui.components.Header
import com.audioid.app.ui.components.Ic
import com.audioid.app.ui.components.IconBtn
import com.audioid.app.ui.components.InfoSheet
import com.audioid.app.ui.components.Mut
import com.audioid.app.ui.components.SubTitle
import com.audioid.app.ui.components.Txt
import com.audioid.app.ui.components.rememberTexts
import com.audioid.app.ui.format.Formatters
import com.audioid.app.ui.model.ListenRun
import com.audioid.app.ui.model.ListenState
import com.audioid.app.ui.model.QueueRun
import com.audioid.app.ui.nav.Route
import com.audioid.app.ui.screens.AppBanners
import com.audioid.app.ui.screens.BannerActions
import com.audioid.app.ui.store.AppStore
import com.audioid.app.ui.theme.Ui
import kotlinx.coroutines.delay
import kotlin.math.PI
import kotlin.math.ceil
import kotlin.math.min
import kotlin.math.sin
import com.audioid.app.ui.model.SettingKeys

private val DEGRADED_CODES = setOf("W_MIC_SILENCED", "W_MIC_CLIPPING", "W_THERMAL")

/** Listen area: waves + big button, live progress, last result; also carries the former "Головна" summary. */
@Composable
fun ListenScreen(
    store: AppStore,
    vm: ListenViewModel,
    onOpenHistory: () -> Unit,
    onOpenLibrary: () -> Unit,
    onOpenCompile: () -> Unit,
) {
    val state by store.state.collectAsStateWithLifecycle()
    val prompt by vm.prompt.collectAsStateWithLifecycle()
    val busy by vm.busy.collectAsStateWithLifecycle()
    val session by vm.session.collectAsStateWithLifecycle()
    val last by vm.lastHistory.collectAsStateWithLifecycle()
    val t = rememberTexts()
    val run = state.listen.state
    val transitional = run == ListenRun.Preparing || run == ListenRun.Stopping
    val active = run == ListenRun.Listening || run == ListenRun.Cooldown

    Column(Modifier.fillMaxSize()) {
        Header {
            Spacer(Modifier.weight(1f))
            IconBtn(Ic.Hist, stringResource(R.string.cd_history), label = stringResource(R.string.history_title), onClick = onOpenHistory)
        }
        Column(Modifier.padding(horizontal = 20.dp)) {
            AppBanners(
                state, Route.Listen,
                BannerActions(
                    requestMic = vm::requestMicFromBanner, resumeListen = vm::startFlow,
                    resumeQueue = store::startQueue, recompile = store::recompileOutdated,
                    openBattery = vm::openBatterySettings, openNotifications = vm::openNotificationSettings,
                ),
                // while listening, the mic/thermal warnings are shown by the "degraded" card below (01 §6.4)
                skipWarnings = if (active) DEGRADED_CODES else setOf("W_MIC_SILENCED", "W_MIC_CLIPPING"),
            )
        }
        Column(
            Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(bottom = 20.dp),
            verticalArrangement = Arrangement.spacedBy(20.dp, Alignment.CenterVertically),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Stage(store, run, busy || transitional) { vm.toggle() }

            Column(Modifier.padding(horizontal = 20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                val title = when (run) {
                    ListenRun.Idle -> stringResource(R.string.listen_idle)
                    ListenRun.Preparing -> stringResource(R.string.listen_preparing)
                    ListenRun.Listening -> stringResource(R.string.listen_listening)
                    ListenRun.Cooldown -> stringResource(R.string.listen_cooldown_label)
                    ListenRun.Stopping -> stringResource(R.string.listen_stopping)
                    ListenRun.Error -> stringResource(R.string.listen_error)
                }
                Txt(title, size = 28.sp, weight = FontWeight.SemiBold, align = TextAlign.Center)
                if (run == ListenRun.Cooldown) Countdown(state.listen.pauseLeftMs ?: 0L)
                if (run == ListenRun.Idle) Mut(stringResource(R.string.listen_tap_hint), Modifier.padding(top = 4.dp))
                if (run == ListenRun.Error && state.listen.errorCode != null) Mut(t.error(state.listen.errorCode!!), Modifier.padding(top = 4.dp), color = Ui.c.er, align = TextAlign.Center)
                val s = state.settings
                Mut(
                    stringResource(R.string.listen_settings_line, s.int(SettingKeys.WINDOW_S, 10), s.int(SettingKeys.PAUSE_S, 5)),
                    Modifier.padding(top = 4.dp),
                )
            }

            if (run == ListenRun.Preparing) IndexBar(store)

            if (active) {
                Column(Modifier.padding(horizontal = 20.dp).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    LiveBars(store)
                    DEGRADED_CODES.filter { it in state.listen.degraded || it in state.warnings }.forEach { Banner(t.warning(it)) }
                }
            }

            // result card
            Column(Modifier.padding(horizontal = 20.dp).fillMaxWidth().semantics { liveRegion = LiveRegionMode.Polite }) {
                val m = session.firstOrNull()
                val playing = state.listen.nowPlaying
                if (m != null) {
                    AudioCard {
                        Mut(stringResource(R.string.listen_recognized))
                        Txt(m.name, Modifier.padding(vertical = 4.dp), 20.sp, FontWeight.Medium)
                        Mut(stringResource(R.string.listen_match_line, Formatters.position(m.positionMs), Formatters.time(m.tsMs)))
                        if (playing != null) Mut(stringResource(R.string.listen_now_playing, playing.name, Formatters.position(playing.positionMs)), Modifier.padding(top = 4.dp))
                    }
                } else if (last != null && run == ListenRun.Idle) {
                    AudioCard {
                        Mut(stringResource(R.string.listen_last))
                        Txt(last!!.name, Modifier.padding(vertical = 4.dp), 20.sp, FontWeight.Medium)
                        Mut(Formatters.dateTime(last!!.tsMs))
                    }
                }
            }

            // summary (former Home): library size and compile progress
            if (run == ListenRun.Idle) {
                Column(Modifier.padding(horizontal = 20.dp).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    val q = state.queue
                    if (state.stats.total == 0) {
                        AudioCard {
                            Mut(stringResource(R.string.home_empty))
                            AudioButton(stringResource(R.string.home_add_songs), Modifier.padding(top = 12.dp)) { onOpenLibrary() }
                        }
                    } else {
                        Row(Modifier.fillMaxWidth().clickable(onClick = onOpenLibrary).padding(horizontal = 4.dp, vertical = 8.dp)) {
                            Mut(stringResource(R.string.home_compiled, state.stats.compiled, state.stats.total), Modifier.weight(1f))
                        }
                    }
                    if (q.state != QueueRun.Idle) {
                        AudioCard(Modifier.clickable(onClick = onOpenCompile)) {
                            Mut(stringResource(R.string.home_compiling, q.processed, q.total))
                            Box(Modifier.padding(top = 8.dp)) { Bar({ q.progress }) }
                        }
                    }
                }
            }

            if (session.isNotEmpty()) {
                Column(Modifier.padding(horizontal = 20.dp).fillMaxWidth()) {
                    SubTitle(stringResource(R.string.listen_session_title))
                    session.take(5).forEach {
                        Row(Modifier.fillMaxWidth().padding(4.dp), horizontalArrangement = Arrangement.SpaceBetween) {
                            Mut(it.name, Modifier.weight(1f))
                            Mut(Formatters.time(it.tsMs))
                        }
                    }
                }
            }
        }
    }

    when (prompt) {
        ListenPrompt.None -> Unit
        ListenPrompt.MicExplain -> InfoSheet(
            stringResource(R.string.mic_title), vm::dismissPrompt, lines = listOf(stringResource(R.string.mic_explain)),
            primary = stringResource(R.string.action_allow), onPrimary = vm::allowMic,
            secondary = stringResource(R.string.action_not_now),
        )
        ListenPrompt.MicBlocked -> InfoSheet(
            stringResource(R.string.mic_blocked_title), vm::dismissPrompt, lines = listOf(stringResource(R.string.mic_blocked_text)),
            primary = stringResource(R.string.action_open_app_settings), onPrimary = vm::openAppSettings,
            secondary = stringResource(R.string.action_close),
        )
        ListenPrompt.NoIndex -> InfoSheet(
            t.error("E_INDEX_EMPTY"), vm::dismissPrompt, lines = listOf(stringResource(R.string.no_index_hint)),
            primary = stringResource(R.string.action_to_library), onPrimary = onOpenLibrary,
            secondary = stringResource(R.string.action_close),
        )
        ListenPrompt.NotificationHint -> InfoSheet(
            stringResource(R.string.notif_title), vm::dismissPrompt, lines = listOf(stringResource(R.string.notif_explain)),
            primary = stringResource(R.string.action_allow), onPrimary = vm::allowNotifications,
            secondary = stringResource(R.string.action_not_now), onSecondary = vm::skipNotifications,
        )
    }
}

@Composable
private fun LiveBars(store: AppStore) {
    val ev by store.latest("listen.state").collectAsStateWithLifecycle()
    val ls = remember(ev) { ev?.data?.let(ListenState::fromJson) ?: ListenState.IDLE }
    Column(Modifier.fillMaxWidth()) {
        Mut(stringResource(R.string.listen_analyzing))
        Mut(stringResource(R.string.listen_window), Modifier.padding(top = 8.dp))
        Box(Modifier.padding(top = 6.dp)) { Bar({ ls.windowFraction }) }
        Mut(stringResource(R.string.listen_confidence), Modifier.padding(top = 12.dp, bottom = 6.dp))
        Bar({ ls.confidence })
    }
}

/** `preparing`: progress of `index.progress` (latest-wins stream, read only here). */
@Composable
private fun IndexBar(store: AppStore) {
    val ev by store.latest("index.progress").collectAsStateWithLifecycle()
    val pct = ev?.data?.optDouble("pct", 0.0)?.toFloat() ?: 0f
    Box(Modifier.padding(horizontal = 20.dp)) { Bar({ pct / 100f }) }
}

/** Client-side countdown of `pause_left_ms`, re-calibrated by every new `listen.state` event (01 §6.4). */
@Composable
private fun Countdown(pauseLeftMs: Long) {
    var left by remember(pauseLeftMs) { mutableLongStateOf(pauseLeftMs) }
    LaunchedEffect(pauseLeftMs) {
        val t0 = System.currentTimeMillis()
        while (left > 0) { delay(250); left = (pauseLeftMs - (System.currentTimeMillis() - t0)).coerceAtLeast(0) }
    }
    Mut(stringResource(R.string.listen_cooldown_seconds, ceil(left / 1000.0).toInt()), Modifier.padding(top = 4.dp))
}

@Composable
private fun Stage(store: AppStore, run: ListenRun, disabled: Boolean, onClick: () -> Unit) {
    val c = Ui.c
    val idle = run == ListenRun.Idle || run == ListenRun.Error
    val desc = stringResource(if (idle) R.string.cd_listen else R.string.cd_stop)
    val levelEv by store.latest("listen.level").collectAsStateWithLifecycle()
    Box(Modifier.fillMaxWidth().height(240.dp), contentAlignment = Alignment.Center) {
        Waves(run) { levelEv?.data?.let { ((it.optDouble("db", -90.0) + 90.0) / 90.0).coerceIn(0.0, 1.0).toFloat() } ?: 0f }
        Box(
            Modifier.alpha(if (disabled) .7f else 1f).size(128.dp)
                .drawBehind {
                    drawCircle(c.acb2, radius = size.minDimension / 2 + 30.dp.toPx())
                    drawCircle(c.acb, radius = size.minDimension / 2 + 14.dp.toPx())
                }
                .shadow(16.dp, CircleShape, ambientColor = c.glow, spotColor = c.glow)
                .clip(CircleShape).background(c.ac)
                .clickable(enabled = !disabled, role = Role.Button, onClick = onClick)
                .semantics { contentDescription = desc },
            contentAlignment = Alignment.Center,
        ) { Icon(if (idle) Ic.Note else Ic.Stop, null, tint = c.on, modifier = Modifier.size(48.dp)) }
    }
}

@Composable
private fun Waves(run: ListenRun, level: () -> Float) {
    val color = Ui.c.ac
    val strength = if (Ui.c.dark) 1f else 1.7f
    var t by remember { mutableFloatStateOf(0f) }
    var amp by remember { mutableFloatStateOf(.08f) }
    LaunchedEffect(run) {
        while (true) {
            withFrameNanos {
                val target = when (run) {
                    ListenRun.Listening -> .14f + level() * .55f
                    ListenRun.Preparing -> .12f
                    else -> .07f
                }
                amp += (target - amp) * .06f
                t += .015f + amp * .03f
            }
        }
    }
    androidx.compose.foundation.Canvas(Modifier.fillMaxWidth().height(240.dp)) {
        val w = size.width
        val h = size.height
        listOf(Triple(1f, .5f, 0f), Triple(1.6f, .3f, 1.7f), Triple(2.3f, .18f, 3.1f)).forEach { (freq, alpha, off) ->
            val path = Path()
            var x = 0f
            var first = true
            while (x <= w) {
                val k = x / w
                val env = sin(PI.toFloat() * k)
                val y = h / 2 + sin(k * PI.toFloat() * 2f * freq * 2f + t * (1f + off * .2f) + off) * amp * h * .5f * env
                if (first) { path.moveTo(x, y); first = false } else path.lineTo(x, y)
                x += 3f
            }
            drawPath(path, color.copy(alpha = min(1f, alpha * strength)), style = Stroke(width = 2.dp.toPx()))
        }
    }
}
