package com.audioid.app.ui.screens.listen

import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.border
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentHeight
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.coerceAtLeast
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.audioid.app.R
import com.audioid.app.ui.components.AudioButton
import com.audioid.app.ui.components.AudioCard
import com.audioid.app.ui.components.Banner
import com.audioid.app.ui.components.Bar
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
import com.audioid.app.ui.theme.AudioShapes
import com.audioid.app.ui.theme.Ui
import kotlinx.coroutines.delay
import kotlin.math.ceil

private val DEGRADED_CODES = setOf("W_MIC_SILENCED", "W_MIC_CLIPPING", "W_THERMAL")

/** Listen area: big button + level meter, live progress, last result; also carries the former "Головна" summary. */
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
            // library size and compile progress, on one line with "History"; opens the library
            Box(Modifier.weight(1f)) {
                if (state.stats.total > 0) {
                    Txt(
                        stringResource(R.string.home_compiled, state.stats.compiled, state.stats.total),
                        Modifier.clip(AudioShapes.small).clickable(role = Role.Button, onClick = onOpenLibrary)
                            .heightIn(min = 48.dp).wrapContentHeight(),
                        15.sp, color = Ui.c.t2,
                    )
                }
            }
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
        BoxWithConstraints(Modifier.weight(1f).fillMaxWidth()) {
            // The button sits at the exact centre of this area and never moves. Everything else lives in the space
            // under it: details scroll there, the state title is pinned just above the navigation bar. Idle has no
            // title, so the details get the whole space.
            val free = (maxHeight / 2 - STAGE_HEIGHT / 2 - 8.dp).coerceAtLeast(0.dp)
            Box(Modifier.align(Alignment.Center)) { Stage(store, run, busy || transitional) { vm.toggle() } }

            Column(Modifier.align(Alignment.BottomCenter).fillMaxWidth().height(free)) {
                Column(
                    Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()).padding(top = 16.dp),
                    verticalArrangement = Arrangement.spacedBy(16.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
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

                    // summary (former Home): empty library hint and compile queue
                    if (run == ListenRun.Idle) {
                        Column(Modifier.padding(horizontal = 20.dp).fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                            val q = state.queue
                            if (state.stats.total == 0) {
                                AudioCard {
                                    Mut(stringResource(R.string.home_empty))
                                    AudioButton(stringResource(R.string.home_add_songs), Modifier.padding(top = 12.dp)) { onOpenLibrary() }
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

                // State title: pinned to the bottom. The block keeps room for the sub-line (pause countdown, error), so the
                // title itself never moves when that line appears. Idle has none: the button already says what to do.
                val title = when (run) {
                    ListenRun.Idle -> null
                    ListenRun.Preparing -> R.string.listen_preparing
                    ListenRun.Listening -> R.string.listen_listening
                    ListenRun.Cooldown -> R.string.listen_cooldown_label
                    ListenRun.Stopping -> R.string.listen_stopping
                    ListenRun.Error -> R.string.listen_error
                }
                if (title != null) {
                    Column(
                        Modifier.fillMaxWidth().padding(start = 20.dp, end = 20.dp, bottom = 12.dp).heightIn(min = TITLE_BLOCK_MIN),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        Txt(stringResource(title), size = 26.sp, weight = FontWeight.SemiBold, align = TextAlign.Center)
                        if (run == ListenRun.Cooldown) Countdown(state.listen.pauseLeftMs ?: 0L)
                        if (run == ListenRun.Error && state.listen.errorCode != null) Mut(t.error(state.listen.errorCode!!), Modifier.padding(top = 4.dp), color = Ui.c.er, align = TextAlign.Center)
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
        Mut(stringResource(R.string.listen_confidence), Modifier.padding(bottom = 6.dp))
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

private val STAGE_BUTTON = 128.dp
private val STAGE_METER_GAP = 28.dp
private val STAGE_METER_HEIGHT = 32.dp

/** Height of [Stage]; the screen centres the button + meter block, so the layout needs this number. */
private val STAGE_HEIGHT = STAGE_BUTTON + STAGE_METER_GAP + STAGE_METER_HEIGHT

/** State title plus one sub-line (pause countdown or error text). */
private val TITLE_BLOCK_MIN = 76.dp

/** The button carries its own word; under it a ruler-style meter whose ticks light up with `listen.level` (-90..0 dB). */
@Composable
private fun Stage(store: AppStore, run: ListenRun, disabled: Boolean, onClick: () -> Unit) {
    val c = Ui.c
    val idle = run == ListenRun.Idle || run == ListenRun.Error
    val label = stringResource(if (idle) R.string.cd_listen else R.string.cd_stop)
    val levelEv by store.latest("listen.level").collectAsStateWithLifecycle()
    val live = run == ListenRun.Listening
    val level = if (live) levelEv?.data?.let { ((it.optDouble("db", -90.0) + 90.0) / 90.0).coerceIn(0.0, 1.0).toFloat() } ?: 0f else 0f
    Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        Box(
            Modifier.alpha(if (disabled) .6f else 1f).size(STAGE_BUTTON).clip(CircleShape)
                .then(if (idle) Modifier.background(c.ac) else Modifier.border(1.5.dp, c.ac, CircleShape))
                .clickable(enabled = !disabled, role = Role.Button, onClick = onClick),
            contentAlignment = Alignment.Center,
        ) { Txt(label, size = 16.sp, weight = FontWeight.SemiBold, color = if (idle) c.on else c.tx, maxLines = 1) }
        LevelMeter(level, live, Modifier.padding(top = STAGE_METER_GAP).widthIn(max = 320.dp).fillMaxWidth().height(STAGE_METER_HEIGHT))
    }
}

/** 46 ticks, a long one every fifth (every 9 dB). Lit ticks are ink, the top of the scale warns, the very top is clipping. */
@Composable
private fun LevelMeter(level: Float, live: Boolean, modifier: Modifier = Modifier) {
    val c = Ui.c
    val shown by animateFloatAsState(level, tween(160), label = "level")
    Canvas(modifier) {
        val n = 46
        for (i in 0 until n) {
            val frac = i / (n - 1f)
            val major = i % 5 == 0
            val len = if (major) size.height else size.height * .55f
            val color = when {
                !live || frac > shown -> c.ln
                frac > .93f -> c.er
                frac > .8f -> c.wn
                else -> c.tx
            }
            val x = frac * size.width
            drawLine(color, Offset(x, size.height), Offset(x, size.height - len), strokeWidth = (if (major) 2.dp else 1.5.dp).toPx())
        }
    }
}
