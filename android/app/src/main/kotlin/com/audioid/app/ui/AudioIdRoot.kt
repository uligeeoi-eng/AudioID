package com.audioid.app.ui

import android.app.Activity
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawBehind
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.audioid.app.R
import com.audioid.app.api.CoreStartup
import com.audioid.app.ui.components.AudioButton
import com.audioid.app.ui.components.BtnKind
import com.audioid.app.ui.components.AudioSnackbars
import com.audioid.app.ui.components.Ic
import com.audioid.app.ui.components.Mut
import com.audioid.app.ui.components.Txt
import com.audioid.app.ui.model.SettingKeys
import com.audioid.app.ui.nav.NavState
import com.audioid.app.ui.nav.Route
import com.audioid.app.ui.screens.compile.CompileScreen
import com.audioid.app.ui.screens.compile.CompileViewModel
import com.audioid.app.ui.screens.history.HistoryScreen
import com.audioid.app.ui.screens.history.HistoryViewModel
import com.audioid.app.ui.screens.library.LibraryScreen
import com.audioid.app.ui.screens.library.LibraryViewModel
import com.audioid.app.ui.screens.listen.ListenScreen
import com.audioid.app.ui.screens.listen.ListenViewModel
import com.audioid.app.ui.screens.settings.SettingsScreen
import com.audioid.app.ui.screens.settings.SettingsViewModel
import com.audioid.app.ui.store.AppStore
import com.audioid.app.ui.theme.AudioIdTheme
import com.audioid.app.ui.theme.ThemeMode
import com.audioid.app.ui.theme.Ui
import kotlinx.coroutines.launch

private val NavSaver = Saver<NavState, String>(save = { it.encode() }, restore = { NavState.decode(it) })

/**
 * Root of the UI (01 §5). Bottom bar has three slots: Бібліотека · Слухання · Налаштування.
 * Compile is opened from Library, History from Listen; the former "Головна" is the summary inside Listen.
 * [onCloseApp] is called by the "Закрити" button of the start-up error screen.
 */
@Composable
fun AudioIdRoot(store: AppStore, onCloseApp: () -> Unit = {}) {
    val app by store.state.collectAsStateWithLifecycle()
    val startup by store.startup.collectAsStateWithLifecycle()
    val theme = ThemeMode.from(app.settings.str(SettingKeys.THEME, "system"))

    LifecycleEventEffect(Lifecycle.Event.ON_START) { store.onActivityStart() }

    AudioIdTheme(theme) {
        val c = Ui.c
        val view = LocalView.current
        SideEffect {
            val window = (view.context as? Activity)?.window
            if (window != null) {
                val controller = WindowCompat.getInsetsController(window, view)
                controller.isAppearanceLightStatusBars = !c.dark
                controller.isAppearanceLightNavigationBars = !c.dark
            }
        }
        Box(Modifier.fillMaxSize().background(c.bg)) {
            when (val s = startup) {
                is CoreStartup.Failed -> StartupError(s.code, store, onCloseApp)
                else -> if (!app.ready) Splash() else MainScaffold(store)
            }
        }
    }
}

@Composable
private fun Splash() {
    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Txt(stringResource(R.string.app_name), size = 28.sp, weight = FontWeight.SemiBold)
    }
}

/** Start-up failure screen (01 §5): error code, "Експортувати журнал" (`diag.export_logs`), "Закрити". Nothing else is shown. */
@Composable
private fun StartupError(code: String, store: AppStore, onClose: () -> Unit) {
    val scope = rememberCoroutineScope()
    var exporting by remember { mutableStateOf(false) }
    Column(
        Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing).verticalScroll(rememberScrollState()).padding(32.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Txt(stringResource(R.string.startup_failed_title), size = 22.sp, weight = FontWeight.SemiBold, align = TextAlign.Center)
        Mut(stringResource(R.string.startup_error_code, code), align = TextAlign.Center)
        AudioButton(stringResource(R.string.action_export_logs), Modifier.fillMaxWidth(), enabled = !exporting) {
            exporting = true
            scope.launch { store.call("diag.export_logs"); exporting = false }
        }
        AudioButton(stringResource(R.string.action_close), Modifier.fillMaxWidth(), BtnKind.Ghost, onClick = onClose)
    }
    AudioSnackbars(store, Modifier.fillMaxSize())
}

@Composable
private fun MainScaffold(store: AppStore) {
    val factory = AudioViewModelFactory(store)
    val listenVm: ListenViewModel = viewModel(factory = factory)
    val libraryVm: LibraryViewModel = viewModel(factory = factory)
    val compileVm: CompileViewModel = viewModel(factory = factory)
    val historyVm: HistoryViewModel = viewModel(factory = factory)
    val settingsVm: SettingsViewModel = viewModel(factory = factory)

    var nav by rememberSaveable(stateSaver = NavSaver) { mutableStateOf(NavState()) }
    val libUi by libraryVm.ui.collectAsStateWithLifecycle()
    val compUi by compileVm.ui.collectAsStateWithLifecycle()
    val histUi by historyVm.ui.collectAsStateWithLifecycle()

    // `app.navigate` from Kotlin (notification tap): "home" maps to Listen
    LaunchedEffect(store) {
        store.navigate.collect { screen -> Route.fromWire(screen)?.let { nav = nav.go(it) } }
    }

    // Back priority (01 §5): sheets/dialogs consume it themselves; then selection / inner list; then screen hierarchy.
    val backEnabled = when (nav.route) {
        Route.Listen -> false
        Route.Library -> !libUi.isRoot || libUi.selection != null || libUi.collectionSelection != null
        else -> true
    }
    BackHandler(enabled = backEnabled) {
        val consumed = when (nav.route) {
            Route.Library -> libraryVm.back()
            Route.Compile -> compileVm.back()
            Route.History -> historyVm.back()
            else -> false
        }
        if (!consumed) nav.back()?.let { nav = it }
    }

    // Edge-to-edge: the window is not resized for the keyboard (adjustResize only reports it), so the content is lifted by the
    // IME inset here and the bottom bar is hidden while the keyboard is open. Otherwise the list/search is partly under the keyboard.
    val imeOpen = WindowInsets.ime.getBottom(LocalDensity.current) > 0
    Box(Modifier.fillMaxSize()) {
        Column(
            Modifier.fillMaxSize()
                .windowInsetsPadding(WindowInsets.safeDrawing.only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal))
                .imePadding(),
        ) {
            Box(Modifier.weight(1f).fillMaxWidth()) {
                when (nav.route) {
                    Route.Listen -> ListenScreen(
                        store, listenVm,
                        onOpenHistory = { nav = nav.go(Route.History) },
                        onOpenLibrary = { nav = nav.go(Route.Library) },
                        onOpenCompile = { nav = nav.go(Route.Compile) },
                    )
                    Route.History -> HistoryScreen(
                        historyVm, onBack = { nav = nav.go(Route.Listen) },
                        onOpenSong = { row -> libraryVm.showAllWithQuery(row.name); nav = nav.go(Route.Library) },
                    )
                    Route.Library -> LibraryScreen(store, libraryVm, onOpenCompile = { nav = nav.go(Route.Compile) })
                    Route.Compile -> CompileScreen(store, compileVm, onBack = { nav = nav.go(Route.Library) })
                    Route.Settings -> SettingsScreen(store, settingsVm)
                }
            }
            if (!imeOpen) BottomBar(
                route = nav.route,
                onLibrary = { if (nav.route == Route.Library) libraryVm.toRoot() else nav = nav.go(Route.Library) },
                onListen = { nav = nav.go(Route.Listen) },
                onSettings = { nav = nav.go(Route.Settings) },
            )
        }
        AudioSnackbars(store, Modifier.align(Alignment.BottomCenter))
    }
}

@Composable
private fun BottomBar(route: Route, onLibrary: () -> Unit, onListen: () -> Unit, onSettings: () -> Unit) {
    val c = Ui.c
    Column(
        Modifier.fillMaxWidth().background(c.sf).drawBehind {
            drawLine(c.ln, androidx.compose.ui.geometry.Offset(0f, 0f), androidx.compose.ui.geometry.Offset(size.width, 0f), 1.dp.toPx())
        }.navigationBarsPadding(),
    ) {
        Row(Modifier.fillMaxWidth().height(64.dp), verticalAlignment = Alignment.CenterVertically) {
            NavTab(Ic.Lib, stringResource(R.string.nav_library), route == Route.Library || route == Route.Compile, Modifier.weight(1f), onLibrary)
            ListenFab(route == Route.Listen || route == Route.History, onListen)
            NavTab(Ic.Settings, stringResource(R.string.nav_settings), route == Route.Settings, Modifier.weight(1f), onSettings)
        }
    }
}

@Composable
private fun NavTab(icon: ImageVector, label: String, on: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val c = Ui.c
    Column(
        modifier.fillMaxHeight().clickable(role = Role.Tab, onClick = onClick).semantics { selected = on; contentDescription = label },
        horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.Center,
    ) {
        Box(
            Modifier.width(56.dp).height(30.dp).clip(CircleShape).background(if (on) c.acb else Color.Transparent),
            contentAlignment = Alignment.Center,
        ) { Icon(icon, null, tint = if (on) c.ac else c.t2, modifier = Modifier.size(24.dp)) }
        Txt(label, size = 12.sp, weight = FontWeight.Medium, color = if (on) c.tx else c.t2, maxLines = 1)
    }
}

/** Raised round Listen button in the middle of the bar. */
@Composable
private fun ListenFab(on: Boolean, onClick: () -> Unit) {
    val c = Ui.c
    val label = stringResource(R.string.nav_listen)
    Box(
        Modifier.padding(horizontal = 12.dp).offset(y = (-15).dp).size(62.dp)
            .drawBehind { drawCircle(c.bg, radius = size.minDimension / 2 + 6.dp.toPx()) }
            .then(if (on) Modifier.shadow(10.dp, CircleShape, ambientColor = c.glow, spotColor = c.glow) else Modifier)
            .clip(CircleShape).background(if (on) c.ac else c.sf2)
            .clickable(role = Role.Tab, onClick = onClick).semantics { selected = on; contentDescription = label },
        contentAlignment = Alignment.Center,
    ) { Icon(Ic.Note, null, tint = if (on) c.on else c.t2, modifier = Modifier.size(26.dp)) }
}
