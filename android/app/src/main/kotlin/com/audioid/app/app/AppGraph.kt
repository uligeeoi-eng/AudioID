package com.audioid.app.app

import android.app.Activity
import android.app.ActivityManager
import android.app.Application
import android.content.Context
import android.os.Build
import android.util.Log
import com.audioid.app.BuildConfig
import com.audioid.app.api.CoreStartup
import com.audioid.app.audio.AudioRecordSource
import com.audioid.app.audio.PcmSource
import com.audioid.app.backup.BackupCoordinator
import com.audioid.app.diag.CrashHandler
import com.audioid.app.diag.LogFile
import com.audioid.app.nativebridge.Core
import com.audioid.app.nativebridge.HostCallbacks
import com.audioid.app.nativebridge.HostImpl
import com.audioid.app.nativebridge.NativeCore
import com.audioid.app.notify.AlertEventConsumer
import com.audioid.app.notify.AndroidNotifier
import com.audioid.app.notify.NotificationFactory
import com.audioid.app.notify.RecognitionNotifier
import com.audioid.app.perm.PermissionCoordinator
import com.audioid.app.saf.ImportCoordinator
import com.audioid.app.saf.ProgressThrottle
import com.audioid.app.saf.SourceScanner
import com.audioid.app.saf.StagingCopier
import com.audioid.app.saf.SystemPickers
import com.audioid.app.service.CompileService
import com.audioid.app.service.ListenService
import com.audioid.app.service.ServiceController
import com.audioid.app.shell.CommandRouter
import com.audioid.app.shell.CoreApiImpl
import com.audioid.app.shell.CoreInvoker
import com.audioid.app.shell.EventHub
import com.audioid.app.shell.NavigationRelay
import com.audioid.app.shell.SettingsCache
import com.audioid.app.shell.SystemPortImpl
import com.audioid.app.shell.jsonOf
import com.audioid.app.system.ApiCaps
import com.audioid.app.system.AppVisibility
import com.audioid.app.system.ExitInfoReader
import com.audioid.app.system.PlatformPrefs
import com.audioid.app.system.PowerGuard
import com.audioid.app.system.SettingsOpener
import com.audioid.app.system.StorageGuard
import com.audioid.app.system.ThermalWatcher
import com.audioid.app.system.WarningCenter
import com.audioid.app.ui.store.AppStore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import org.json.JSONObject
import java.io.File

/**
 * Composition root and process-wide singleton (03 §2): no DI framework. The ONLY place that knows both `ui` and `shell`.
 * Built in `AudioIdApp.onCreate` before any Activity/service exists; services read their dependencies from here.
 */
object AppGraph {
    private var initialized = false

    lateinit var app: Application
        private set
    val appScope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    lateinit var log: LogFile
        private set
    lateinit var core: Core
        private set
    lateinit var visibility: AppVisibility
        private set
    lateinit var eventHub: EventHub
        private set
    lateinit var invoker: CoreInvoker
        private set
    lateinit var settings: SettingsCache
        private set
    lateinit var warnings: WarningCenter
        private set
    lateinit var thermal: ThermalWatcher
        private set
    lateinit var power: PowerGuard
        private set
    lateinit var storage: StorageGuard
        private set
    lateinit var exitInfo: ExitInfoReader
        private set
    lateinit var permissions: PermissionCoordinator
        private set
    lateinit var notifications: NotificationFactory
        private set
    lateinit var notifier: AndroidNotifier
        private set
    lateinit var imports: ImportCoordinator
        private set
    lateinit var backups: BackupCoordinator
        private set
    lateinit var services: ServiceController
        private set
    lateinit var navigation: NavigationRelay
        private set
    lateinit var coreApi: CoreApiImpl
        private set

    val pickers = SystemPickers()
    private val startupState = MutableStateFlow<CoreStartup>(CoreStartup.Starting)
    private lateinit var host: HostImpl

    /** Replaceable in instrumented tests (e.g. a WAV-file source instead of the microphone). */
    var pcmSourceFactory: (Context, (Boolean) -> Unit) -> PcmSource =
        { ctx, onSilenced -> AudioRecordSource(ctx, onSilenced, log, preferVoice = settings.micVoice) }

    /** Replaceable in tests: the JNI initialisation call. */
    var nativeInit: (String, HostCallbacks) -> Int = { cfg, h ->
        NativeCore.load()?.let { throw it }
        NativeCore.nInit(cfg, h)
    }

    /**
     * The UI's store (file 01 §2, UI_INTEGRATION §2). Lives in app scope and is started on first access; `AudioIdApp`
     * touches it right after [init] and BEFORE [startCore], so reliable events are not lost while the Activity is stopped.
     */
    val store: AppStore by lazy { AppStore(coreApi, appScope).also { it.start() } }

    @OptIn(ExperimentalCoroutinesApi::class)
    @Synchronized
    fun init(application: Application, coreImpl: Core = NativeCore) {
        if (initialized) return
        initialized = true
        app = application
        core = coreImpl

        val mirror: ((Char, String, String, Throwable?) -> Unit)? =
            if (BuildConfig.DEBUG) ({ level, tag, msg, t -> mirrorToLogcat(level, tag, msg, t) }) else null
        log = LogFile(dir = File(app.filesDir, "logs"), debug = BuildConfig.DEBUG, mirror = mirror)
        CrashHandler.install(log)

        visibility = AppVisibility().also { app.registerActivityLifecycleCallbacks(it) }

        val pumpScope = CoroutineScope(SupervisorJob() + Dispatchers.Default.limitedParallelism(1))
        eventHub = EventHub(pumpScope, { visibility.visible }, log)
        invoker = CoreInvoker(core, Dispatchers.IO.limitedParallelism(3), Dispatchers.IO.limitedParallelism(2), log)   // native-fast / native-long (03 §4)

        settings = SettingsCache(invoker).also { eventHub.addConsumer(it) }
        warnings = WarningCenter { name, data -> eventHub.emitLocal(name, data) }
        thermal = ThermalWatcher(app)
        power = PowerGuard(app)
        storage = StorageGuard(app.filesDir)
        exitInfo = ExitInfoReader(app, log)

        val opener = SettingsOpener(app, log)
        permissions = PermissionCoordinator(app, PlatformPrefs(app), opener) { name, data -> eventHub.emitLocal(name, data) }

        notifications = NotificationFactory(app)
        notifier = AndroidNotifier(app, notifications)
        eventHub.addConsumer(RecognitionNotifier(notifier, permissions::notificationsEnabled, warnings, log))
        eventHub.addConsumer(AlertEventConsumer(app, notifier, settings))

        val scanner = SourceScanner(app, invoker, log)
        val progress = ProgressThrottle({ phase, done, total ->
            eventHub.emitLocal("import.progress", jsonOf("phase" to phase, "done" to done, "total" to total))
        })
        imports = ImportCoordinator(app, pickers, invoker, StagingCopier(app), storage, scanner, progress, log)
        backups = BackupCoordinator(app, pickers, invoker, imports, log, { startupState.value }, { System.currentTimeMillis() }, log)

        services = ServiceController(
            ctx = app, invoker = invoker, settings = settings, storage = storage, power = power,
            hasRecordAudio = permissions::hasRecordAudio, visibility = visibility,
            queueState = { eventHub.latest("queue.state").value?.data?.optString("state") },
            warnings = warnings, scope = appScope, log = log,
        )

        val systemPort = SystemPortImpl(
            invoker = invoker, appVersion = BuildConfig.VERSION_NAME,
            perms = permissions::permsJson, notificationsEnabled = permissions::notificationsEnabled,
            batteryUnrestricted = permissions::batteryUnrestricted,
            thermal = thermal, storage = storage, exitInfo = exitInfo, warnings = warnings, opener = opener,
            scheduleSourceScan = { appScope.launch { imports.scanSources() } },
        )
        val router = CommandRouter(invoker, systemPort, permissions, imports, backups, services)
        coreApi = CoreApiImpl(router, eventHub, startupState, log, Dispatchers.Default)
        navigation = NavigationRelay(eventHub, appScope)
    }

    /** Loads the native library and calls `nInit` (03 §4). Failure → `startup = Failed` and the UI shows the error screen. */
    fun startCore() {
        host = HostImpl(app.contentResolver, eventHub::dispatch, log)
        val result: CoreStartup = try {
            val code = nativeInit(initConfig().toString(), host)
            if (code == 0) CoreStartup.Ready else CoreStartup.Failed("E_INTERNAL", "nInit returned $code")
        } catch (t: Throwable) {
            log.e("graph", "core start failed", t)
            CoreStartup.Failed("E_INTERNAL", "${t.javaClass.simpleName}: ${t.message}")
        }
        startupState.value = result
        exitInfo.capture()
        if (result is CoreStartup.Ready) appScope.launch { settings.refresh() }
    }

    fun anyServiceRunning(): Boolean =
        ListenService.instance?.isRunningOrPreparing == true || CompileService.isActive

    fun attachActivity(bridge: ActivityResultBridge) {
        pickers.attach(bridge)
        permissions.attach(bridge)
    }

    fun detachActivity(bridge: ActivityResultBridge) {
        pickers.detach(bridge)
        permissions.detach(bridge)
    }

    private fun initConfig(): JSONObject {
        val am = app.getSystemService(Context.ACTIVITY_SERVICE) as ActivityManager
        return JSONObject()
            .put("data_dir", app.filesDir.absolutePath)
            .put("app_version", BuildConfig.VERSION_NAME)
            .put("abi", Build.SUPPORTED_ABIS.firstOrNull() ?: "")
            .put("api_level", ApiCaps.sdk)
            .put("low_ram", am.isLowRamDevice)
            .put("total_ram_mb", ActivityManager.MemoryInfo().also { am.getMemoryInfo(it) }.totalMem / (1024L * 1024L))
            .put("log_level", if (BuildConfig.DEBUG) "debug" else "info")
            .put("debug", BuildConfig.DEBUG)
    }

    private fun mirrorToLogcat(level: Char, tag: String, msg: String, t: Throwable?) {
        val priority = when (level) {
            'E' -> Log.ERROR
            'W' -> Log.WARN
            'I' -> Log.INFO
            else -> Log.DEBUG
        }
        Log.println(priority, "AudioID/$tag", if (t == null) msg else msg + "\n" + Log.getStackTraceString(t))
    }
}
