# AudioID — файл 03: KOTLIN / ANDROID-ОБОЛОНКА (виконавець Android)

Читати разом із `00_COMMON.md` (він має пріоритет). Цей файл — **Android-оболонка (shell)** на Kotlin: Android-API, мікрофон як "труба" PCM, сервіси, сповіщення, SAF і реалізація `CoreApi` (00 §8.6), що з'єднує UI з Rust. **Візуал (Jetpack Compose) — у файлі `01_KOTLIN_UI.md`**; shell не містить екранного коду.

**Заборони (MUST NOT):**
- жодної обробки аудіо (ні декоду, ні FFT, ні ресемплінгу, ні VAD, ні нормалізації);
- жодного доступу до SQLite/Room; Kotlin не зберігає доменні дані (бібліотека, історія, налаштування — власність Rust). Дозволений лише крихітний платформний стан у `SharedPreferences` (наприклад, "дозвіл уже запитували");
- не інтерпретувати й не змінювати аргументи команд, що йдуть у Rust, окрім полів Android-частини (00 §8.3: `mode`, `collection_id` у `library.pick`; `target`, `name` у K-командах); конверт (`v`,`id`) shell лише додає;
- не містити Compose/екранного коду й не імпортувати пакет `ui` (стик з UI — лише `CoreApi`, 00 §8.6);
- не вимагати дозвіл INTERNET; не додавати аналітику/телеметрію;
- не стартувати mic-FGS із фону (00 §11).

---

## 1. Проєкт і збірка

| Параметр | Значення |
|---|---|
| Модулі Gradle | один модуль `app` (пакети — §2) |
| `minSdk` / `compileSdk` / `targetSdk` | **28** / 36 / 36 (Android 9+ за вимогою; тест на Android 17 при наявності; D-11) |
| Мова/інструменти | Kotlin (остання стабільна на старті), корутини, AGP/Gradle — версії зафіксувати в `libs.versions.toml` + wrapper |
| Залежності (повний список) | shell: `androidx.core:core-ktx`, `androidx.activity:activity-ktx`, `androidx.lifecycle:lifecycle-runtime-ktx`, `kotlinx-coroutines-android`; UI (01 §1): `androidx.compose:compose-bom` → `ui`, `foundation`, `material3`, `material-icons-core`; `androidx.activity:activity-compose`, `androidx.lifecycle:lifecycle-runtime-compose`, `lifecycle-viewmodel-compose`; debug: `ui-tooling`, `ui-test-manifest`; тестові: `junit`, `kotlinx-coroutines-test`, `androidx.test:*`, `androidx.compose.ui:ui-test-junit4` |
| Compose | плагін `org.jetbrains.kotlin.plugin.compose` (версія = версії Kotlin), `buildFeatures.compose = true`; Compose BOM фіксується в `libs.versions.toml`; release — R8 + Baseline Profile (Stage 6) |
| Не використовувати | WebView і `androidx.webkit`, Room, Retrofit/OkHttp, DI-фреймворки (достатньо `AppGraph`-сінглтона), `kotlinx.serialization` (JSON — вбудований `org.json`), `navigation-compose`, Paging 3, `material-icons-extended`, бібліотеки завантаження зображень |
| ABI | `abiFilters = arm64-v8a` (I-19) |
| Пакування | `packaging.jniLibs.useLegacyPackaging = false` |
| R8 (release) | `isMinifyEnabled = true`; keep: `-keep class com.audioid.app.nativebridge.** { *; }` та члени, що реалізують `HostCallbacks` |

**Gradle-таски:** `buildRust` (Exec: `cargo ndk --platform 28 -t arm64-v8a -o app/src/main/jniLibs build --release -p audioid-jni`), `checkElfAlignment` (скрипт `tools/check-elf-alignment.sh`, обов'язково в CI: усі `.so` вирівняні під 16 KB). `preBuild` залежить від `buildRust`. NDK r28+. Спільні JSON-фікстури контрактів підключені до тестів: `sourceSets.test.resources.srcDir("../../docs/contract-fixtures")` (00 §14, L2). `FakeCoreApi` і його сценарії лежать у `src/debug` (01 §11) — у release їх немає.
**Перевірки ланцюга постачання (D-33):** Gradle-таск `checkManifestPermissions` падає, якщо **merged** manifest містить дозвіл поза білим списком §3 (залежності можуть непомітно додати, наприклад, `INTERNET`). `shrinkResources = true` у release. Нативні символи: AGP стрипає `.so` у APK, а CI окремо зберігає unstripped-копію з `rust/target/**/release/` (для `ndk-stack`).

---

## 2. Пакети (`com.audioid.app`)

```
app/            AudioIdApp (Application: ініціалізація ядра, crash-handler), AppGraph (сінглтон-залежності, composition root), MainActivity (хост Compose; launchers SAF/дозволів; intent-extras)
api/            CoreApi, CoreResult, CoreEvent, CoreStartup — контракт 00 §8.6 (єдина точка стику з UI; без Android-залежностей, окрім org.json)
nativebridge/   NativeCore (external fun), HostCallbacks (interface), HostImpl, NativeEvents
shell/          CoreApiImpl, CommandRouter, EventHub, Protocol (константи, конверт Kotlin↔Rust)
saf/            ImportCoordinator, DocumentScanner, GrantPolicy, SourceScanner, StagingCopier
audio/          PcmSource (interface), AudioRecordSource, MicController (потік захоплення)
service/        ListenService, CompileService, ServiceController
notify/         Channels, NotificationFactory, RecognitionNotifier
perm/           PermissionCoordinator
system/         ApiCaps (усі відмінності за версіями Android, D-31), AppVisibility, ThermalWatcher, PowerGuard (зарядка), ExitInfoReader, WakeLockHolder, StorageGuard
backup/         BackupCoordinator (SAF-діалоги + fd)
diag/           LogFile, CrashHandler
ui/             Compose-UI — ВЛАСНІСТЬ файлу 01 (theme, components, screens, viewmodels, model, format, AudioIdRoot); shell цей пакет не чіпає
```
Правило: клас — одна відповідальність; публічні функції мають unit-тест; жодних глобальних `GlobalScope`.
**Залежності між шарами:** `ui → api`; `shell → api, nativebridge, saf, audio, service, notify, perm, system, backup, diag`; лише `app` знає і `ui`, і `shell`. Це перевіряє `ArchitectureTest` (§14).

### 2.1 `ApiCaps` (D-31) — єдине місце відмінностей між версіями Android
```kotlin
object ApiCaps {
    val persistLimit        = if (SDK_INT >= 30) 512 else 128      // persisted URI permissions
    val persistSafe         = persistLimit - 32                    // 480 / 96
    val hasThermalApi       = SDK_INT >= 29                        // PowerManager thermal status
    val hasClientSilenced   = SDK_INT >= 29                        // AudioRecordingConfiguration.isClientSilenced
    val hasExitInfo         = SDK_INT >= 30                        // ApplicationExitInfo
    val needsNotifPermission= SDK_INT >= 33                        // POST_NOTIFICATIONS runtime
}
```
Решта коду **не** містить `if (SDK_INT …)`; лише читає `ApiCaps`. JVM-тест перевіряє значення для SDK 28/29/30/31/33/34/35/36.

---

## 3. Маніфест

**Дозволи (рівно ці):** `RECORD_AUDIO`, `FOREGROUND_SERVICE`, `FOREGROUND_SERVICE_MICROPHONE`, `FOREGROUND_SERVICE_DATA_SYNC`, `POST_NOTIFICATIONS`, `WAKE_LOCK`.
**Відсутні свідомо:** `INTERNET`, `READ/WRITE_EXTERNAL_STORAGE`, `RECEIVE_BOOT_COMPLETED`, `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`, `SCHEDULE_EXACT_ALARM`.
Перевіряється автоматично: `checkManifestPermissions` порівнює merged manifest зі списком вище (D-33).
`<uses-feature android:name="android.hardware.microphone" android:required="true"/>`.

`<application>`: `allowBackup="false"`, `dataExtractionRules` (виключити все), `fullBackupContent="false"`, `usesCleartextTraffic="false"`, `enableOnBackInvokedCallback="true"`, `name=.app.AudioIdApp`, `theme=@style/Theme.AudioId` (DayNight без ActionBar; `windowBackground` = токен фону теми, щоб не було спалаху, 01 §3). Activity — `.app.MainActivity`.

`MainActivity`: `exported="true"` (LAUNCHER), `launchMode="singleTask"`, `configChanges="orientation|screenSize|smallestScreenSize|screenLayout|keyboard|keyboardHidden|uiMode|density|fontScale|layoutDirection"` (Activity не перестворюється; Compose сам реагує на зміну конфігурації), `windowSoftInputMode="adjustResize"`.

```xml
<service android:name=".service.ListenService"  android:exported="false" android:foregroundServiceType="microphone"/>
<service android:name=".service.CompileService" android:exported="false" android:foregroundServiceType="dataSync"/>
```
Пояснення типів: `microphone` — обов'язковий для захоплення мікрофона з FGS (Android 11+ декларація, 14+ ще й окремий дозвіл). `dataSync` обрано для компіляції, бо доступний від API 29 і охоплює "локальну обробку файлів"; новіший тип `mediaProcessing` (API 35) недоступний на Android 9–14 (minSdk 28).
**Сумісність маніфесту з API 28:** атрибут `foregroundServiceType` на API 28 ігнорується (додати `tools:ignore="UnusedAttribute"`); `ServiceCompat.startForeground(…, type)` сам відкидає тип на API < 29 — викликати **лише** через `ServiceCompat`. Дозволи `FOREGROUND_SERVICE_MICROPHONE/DATA_SYNC` діють з API 34, `POST_NOTIFICATIONS` — з API 33; на старших системах їх декларація нешкідлива. `enableOnBackInvokedCallback` ігнорується до API 33 (`tools:targetApi="33"`). Канали сповіщень (API 26+) доступні на всіх підтримуваних версіях.

---

## 4. Ядро: `NativeCore`, `HostCallbacks`, ініціалізація

```kotlin
object NativeCore {
    init { System.loadLibrary("audioid_jni") }
    external fun nInit(configJson: String, host: HostCallbacks): Int   // 0 = ok
    external fun nCall(requestJson: String): String                    // блокуючий; завжди валідний JSON-конверт
    external fun nPush(pcm: ShortArray, len: Int, monoMs: Long): Int   // директива 0..3
    external fun nTick(monoMs: Long): Int
    external fun nShutdown()
}
interface HostCallbacks {
    fun openFd(uri: String): Int      // ≥0 fd (власність переходить до Rust) | -1 not found | -2 denied | -3 I/O
    fun onEvent(json: String)
}
```
- **Абстракція `Core`:** увесь Kotlin-код залежить від `interface Core { fun call(req: String): String; fun push(pcm: ShortArray, len: Int, monoMs: Long): Int; fun tick(monoMs: Long): Int; fun shutdown() }`; `NativeCore` — реалізація через JNI, `FakeCore` — для JVM-тестів (без `.so`). Єдина точка доступу — `AppGraph.core`.
- **Кеш налаштувань:** Kotlin читає `settings.get` на старті й оновлює кеш за подією `settings.changed`; потрібні лише `compile.only_charging` і `notify.on_compile_done`.
- **Ініціалізація:** у `AudioIdApp.onCreate` (до будь-якого сервісу/Activity): `nInit({"data_dir": filesDir, "app_version", "abi", "api_level": SDK_INT, "low_ram": ActivityManager.isLowRamDevice, "log_level", "debug"}, HostImpl)`. Помилка → `CoreApiImpl.startup = Failed(code, message)` → UI показує екран помилки (01 §5) з кодом і кнопкою експорту логів; `diag.export_logs` у цьому стані архівує лише `logs/app.log` (Kotlin; 00 §8.6).
- **`HostImpl.openFd(uri)`:** шлях, що починається з `/` → `ParcelFileDescriptor.open(File(uri), MODE_READ_ONLY)`; інакше `contentResolver.openFileDescriptor(Uri.parse(uri), "r")`; **завжди `detachFd()`**. Винятки → `FileNotFoundException`→−1, `SecurityException`→−2, решта→−3. Жодних винятків у Rust.
- **`HostImpl.onEvent(json)`:** викликається з довільних потоків Rust → `EventHub.dispatch(json)` (§5.3). Не блокувати.
- **Потоки команд:** `nCall` — **ніколи з main**. Два диспетчери, щоб тривала операція не блокувала UI-запити: `native-fast` (`Dispatchers.IO.limitedParallelism(3)`) — швидкі команди (`library.list/get/stats`, `settings.*`, `queue.*`, `history.*`, `collection.*` крім `delete`); `native-long` (`limitedParallelism(2)`) — тривалі: `listen.start` (може будувати індекс), `library.pick`, `library.scan_sources`, `library.scan_duplicates`, `library.remove`, `collection.delete`, `index.rebuild`, `backup.*`, `pack.*`, `diag.export_logs`. `nPush`/`nTick` — лише з потоку мікрофона (§7).
- **Директиви:** `0 NONE, 1 MIC_OFF, 2 MIC_ON, 3 STOP`.

---

## 5. `CoreApi`: UI ↔ shell ↔ Rust

Shell реалізує інтерфейс `CoreApi` (00 §8.6) класом `CoreApiImpl`; UI (файл 01) бачить лише його. `AppGraph.coreApi` — єдина точка доступу для UI.

### 5.1 `CoreApiImpl`
- **`call(cmd, args)`:** (1) `cmd` із 00 §8.3a → `Err("E_UNKNOWN_CMD")`; (2) маршрут за таблицею §5.2; (3) для R / K→R / R→K сформувати конверт `{"v":1,"id":<AtomicLong>,"cmd":cmd,"args":args}` і виконати `nCall` на `native-fast`/`native-long` (§4); відповідь розібрати в `CoreResult` (`ok:false` → `Err` із полями `code/retryable/details/message` без змін); (4) таймаут за 00 §8.6 (`withTimeoutOrNull` для швидких, без нього для тривалих) → `Err("E_TIMEOUT_UI")`. Виняток у хендлері → `Err("E_INTERNAL")`. **`call` ніколи не кидає** (крім `CancellationException`).
- **`startup: StateFlow<CoreStartup>`:** `Starting` до результату `nInit` в `AudioIdApp.onCreate`; далі `Ready` або `Failed(code, message)`. У `Failed` усі команди крім `app.hello`, `app.open_system_settings`, `perm.request`, `diag.export_logs` повертають `Err("E_INTERNAL")` (§4).
- Виклики з UI приходять із довільних корутин (зазвичай main); `CoreApiImpl` сам перемикає диспетчер, `nCall` **ніколи** не виконується на main.
- Дозволені залежності: `api`, `nativebridge`, `saf`, `service`, `perm`, `system`, `backup`, `diag`. **Без** Compose і `ui`.

### 5.2 `CommandRouter`
**Маршрути (повна таблиця = 00 §8.3, §8.3a):**
| Тип | Команди | Дія |
|---|---|---|
| **K** | `app.hello`, `app.open_system_settings`, `perm.request` | виконати локально |
| **R** | усі інші "R" зі 00 | переслати рядок у `nCall` без змін |
| **K+R** | `app.snapshot` | `nCall(app.snapshot)` → додати `perms`, `system{thermal,storage_free_bytes}` |
| | `diag.info` | `nCall` + додати `abi`, `last_exit_reasons`, `battery_optimized` |
| **K→R** | `queue.start`, `queue.resume` | §8.1 |
| | `listen.start`, `listen.stop` | §8.2 |
| | `library.pick`, `library.remove`, `collection.delete`, `library.scan_sources` | §6 |
| | `backup.export`, `backup.import`, `pack.export`, `pack.import`, `diag.export_logs` | §6.5 |
| **Внутрішні** (00 §8.3a) | `library.import`, `library.list_sources`, `library.apply_source_scan`, `backup.*_to_fd`, `pack.*_to_fd`, `logs.export_to_fd`, `listen.host_warning` | **відхиляти з UI** (`E_UNKNOWN_CMD`); викликаються лише з коду shell |
- Відповіді повертаються через `suspend`, порядок між командами не гарантується — це нормально. Неправильні аргументи перевіряє Rust (`E_BAD_REQUEST`); shell перевіряє лише власні поля (`mode`, `target`, `name`). Виняток у хендлері → `E_INTERNAL`.
- Контракт-тест: кожна `cmd` зі 00 має маршрут; невідомі → `E_UNKNOWN_CMD`.

### 5.3 `EventHub` (події Rust → внутрішні споживачі → UI)
`HostImpl.onEvent(json)` (довільний потік Rust) лише кладе рядок у `Channel<String>(UNLIMITED)` (`trySend`, не блокує) і повертає керування. Один pump-корутин (`limitedParallelism(1)`, порядок збережено) для кожного повідомлення:
1. Розібрати `event`, `seq`, `ts`, `data` у `CoreEvent`.
2. **Внутрішні споживачі** (працюють і без UI/Activity): `listen.match` → `RecognitionNotifier`; `queue.*` → оновлення сповіщення `CompileService`; `listen.state` → оновлення сповіщення `ListenService` (стан `error` → аварійне зупинення сервісу + alert-сповіщення); `system.warning` `W_STORAGE_LOW` → alert.
3. **Віддати UI:** *latest-wins* (`queue.state`, `queue.progress`, `listen.state`, `listen.level`, `index.progress`, `import.progress`, `pack.progress`; вони мають `seq:0`) → `MutableStateFlow<CoreEvent?>` за ім'ям (`latest(name)`; злиття природне). `listen.level` — лише коли `AppVisibility.visible`, інакше відкинути. *Reliable* (`seq>0`, 00 §8.4) → `events.emit(e)` у `MutableSharedFlow(extraBufferCapacity = 512, onBufferOverflow = SUSPEND)`: по порядку, **ніколи не зливати й не відкидати**; якщо підписник відстає, pump призупиняється, а події чекають у каналі (їх мало: ≤ кілька десятків/с).
4. Kotlin сам генерує для UI через `events` (з `seq:0`, зі `seq` Rust не змішувати): `perm.changed`, `app.navigate` (§11) і `system.warning` (`W_NOTIF_DENIED`, `W_BATTERY_OPT`, `W_THERMAL`, `W_STORAGE_LOW`). Insets, тема й видимість подіями **не є** (00 §8.6).

Підписник UI (стор, 01 §2) живе в app-scope, тож у фоні й при зупиненому Activity надійні події не губляться; якщо підписника раптом немає, `emit` відкидає подію, а стор відновлюється через `app.snapshot` (розрив `seq`).

---

## 6. Файли: SAF, імпорт, джерела, резервні копії

### 6.1 Вибір
- **Файли:** власний контракт на базі `OpenMultipleDocuments` з `EXTRA_LOCAL_ONLY=true` (Q4), MIME `audio/*`; відповідь фільтрувати за розширенням `.mp3` або MIME `audio/mpeg|audio/mp3`.
- **Папка:** `ACTION_OPEN_DOCUMENT_TREE` (+`EXTRA_LOCAL_ONLY`). **Основний шлях для великих бібліотек** (один grant на все дерево).
- Лаунчери реєструються в `MainActivity.onCreate`; `ImportCoordinator.pick(mode)` призупиняється до результату (`CompletableDeferred`). Скасування вибору → `{picked:0,…}`.

### 6.2 Політика grants (`GrantPolicy`; ліміт залежить від версії: **128 на Android 9–10, 512 на Android 11+**)
- Рахувати `contentResolver.persistedUriPermissions.size` один раз на сеанс імпорту, далі вести лічильник. Межі беруться з `ApiCaps`: `persistLimit` (128/512) і `persistSafe = persistLimit − 32` (**96** на Android 9–10, **480** на 11+).
- **Файли:** доки `persisted < persistSafe` → `takePersistableUriPermission(uri, FLAG_GRANT_READ_URI_PERMISSION)`, `kind="saf_doc"`. Решта (або виняток) → **staging** (§6.3), `kind="staged"`. На Android 9–10 це настає вже після ≈96 файлів, тому UI при `android_api < 30` одразу радить папку (01 §6.2).
- **Папка:** один `takePersistableUriPermission` на дерево (якщо такого ще немає). Файли-діти: `uri = DocumentsContract.buildDocumentUriUsingTree(tree, docId)`, `kind="saf_tree"`. На Android 11+ система не дозволяє вибрати корінь сховища та «Завантаження» (потрібна підпапка): відмову/порожній результат повідомити UI, а не вважати помилкою.
- Скільки файлів пішло в staging — у `library.pick.data.staged`; UI рекомендує папку.

### 6.3 Сканування папки та staging
- **Обхід папки:** BFS через `ContentResolver.query(buildChildDocumentsUriUsingTree(...), [DOCUMENT_ID, DISPLAY_NAME, MIME_TYPE, SIZE, LAST_MODIFIED])` (не `DocumentFile` — повільний). Ліміти: глибина ≤ 8, файлів ≤ 20000; переривається при скасуванні; `import.progress{phase:"scanning"}` (≤ 4 Гц).
- **Метадані файла:** `DISPLAY_NAME`, `SIZE`, `LAST_MODIFIED`, `MIME_TYPE` → `items[]` для `library.import` пакетами по 100 (`phase:"adding"`).
- **Бібліотека:** `collection_id` із аргументів `library.pick` Kotlin додає в кожен виклик `library.import` без змін (окрім `mode`, це єдиний аргумент `library.pick`, який Kotlin читає).
- **Staging:** копіювати потоком у `filesDir/staging/<uuid>.mp3.tmp` → `rename` у `<uuid>.mp3`; `uri` = абсолютний шлях, `kind="staged"`; `phase:"staging"`. **Бюджет staging:** сумарно не більше `min(вільне_місце/3, 3 ГБ)`; перевищення → файл пропускається й потрапляє в `rejected` із `E_STORAGE_FULL` (UI радить папку). Копіювати послідовно; недописані `.tmp` видаляти при перериванні. Видаленням staging-файлів після компіляції та сиріт займається **Rust** (02 §10); Kotlin лише видаляє шляхи з `staged_paths` після `library.remove`.

### 6.4 Скан джерел і видалення
- **`library.scan_sources`:** цикл `library.list_sources` (сторінки по 500) → для кожного елемента: `staged` → `File(path).exists()`; інакше `contentResolver.query(uri, [SIZE, LAST_MODIFIED])` (порожній курсор або `FileNotFound`/`SecurityException` → `exists=false`) → `library.apply_source_scan`; сумувати `{checked,missing,changed}`. Запускати **один раз на процес** після першого успішного `app.snapshot` від UI (низький пріоритет) і за запитом.
- **`library.remove`:** виклик Rust → у відповіді `released_uris`, `staged_paths`: для `saf_doc` → `releasePersistableUriPermission`; staged → видалити файл; потім **вилучити ці поля** й повернути UI `{removed}`.
- **`collection.delete`:** та сама Android-частина, що й у `library.remove`: у відповіді Rust є `released_uris`/`staged_paths` (для видалених пісень) — відпустити, видалити, **прибрати поля**, повернути UI `{deleted_tracks, kept_tracks}`. Режим (`collection_only`/`with_tracks`) Kotlin передає в Rust без змін.

### 6.5 Резервні копії і логи
- **`backup.export`:** `CreateDocument("application/zip")` з іменем `audioid-YYYYMMDD.aidb` → `openFileDescriptor(uri,"w").detachFd()` → `backup.export_to_fd`.
- **`backup.import`:** `OpenDocument` → fd `"r"` → `backup.import_from_fd` (Rust відмовить `E_STATE`, якщо йде компіляція/слухання; UI заздалегідь просить зупинити) → потім `library.scan_sources` → відповідь `{tracks, sources_missing}` (= `missing` зі скану).
- **`pack.export`:** ім'я файла = санітизований `suggested_name` з UI (назва бібліотеки; прибрати `/ \ : * ? " < > |` та керівні символи, ≤ 60 символів; порожнє → `audioid-library`) + `-YYYYMMDD.aipack`; `CreateDocument("application/octet-stream")` → `openFileDescriptor(uri,"w").detachFd()` → `pack.export_to_fd {fd, collection_id?, selection?}` (**`collection_id` і `selection` Kotlin бере з UI-запиту й передає без змін**; `suggested_name` у Rust не йде). **`pack.import`:** `OpenDocument` (`*/*`; не покладатися на MIME — файловий менеджер може не знати `.aipack`) → fd `"r"` → `pack.import_from_fd {fd, collection_id?, fallback_name}`, де `fallback_name` = `OpenableColumns.DISPLAY_NAME` без розширення (Rust використає його як назву нової бібліотеки, якщо в пакеті її немає). Обидві команди довгі (без таймауту); прогрес — подія `pack.progress` від Rust, `EventHub` лише пересилає її в UI. Kotlin **не читає вміст пакета**; відповідь Rust (`{collection, added, already_present, rejected}`) повертається UI без змін; `library.changed{reason:"pack"}` і `collection.changed` емітить Rust.
- **`diag.export_logs`:** `CreateDocument` → `logs.export_to_fd` (Rust архівує всю теку `logs/`, у т.ч. `app.log` Kotlin).

---

## 7. Мікрофон (лише "труба" PCM)

### 7.1 Абстракція
```kotlin
interface PcmSource { fun start(): Boolean; fun read(buf: ShortArray, n: Int): Int; fun stop(); fun release() }
```
`AudioRecordSource` — реальна реалізація; `FilePcmSource` (WAV 44.1 кГц mono) — для тестів (інструментальні тести підставляють її замість мікрофона).

### 7.2 `AudioRecordSource` (D-09)
- Формат: `PCM_16BIT`, **44100 Гц**, `CHANNEL_IN_MONO`. Буфер: `max(getMinBufferSize()*4, 44100*2)` байт.
- **Джерела за пріоритетом:** `UNPROCESSED` (лише якщо `AudioManager.getProperty(PROPERTY_SUPPORT_AUDIO_SOURCE_UNPROCESSED)=="true"`) → `VOICE_RECOGNITION` → `MIC`; брати перше, що ініціалізувалось (`state==STATE_INITIALIZED`).
- Для `VOICE_RECOGNITION`/`MIC`: вимкнути ефекти, де доступні (`AutomaticGainControl`, `NoiseSuppressor`, `AcousticEchoCanceler`: `isAvailable()` → `create(sessionId).enabled=false`), тримати посилання на об'єкти.
- **`setPreferredDevice`:** вбудований мікрофон (`TYPE_BUILTIN_MIC` серед `getDevices(GET_DEVICES_INPUTS)`), щоб Bluetooth-гарнітура не перехоплювала звук.
- **Детекція заглушення:** `registerAudioRecordingCallback` (API 24+); на **API 29+** `AudioRecordingConfiguration.isClientSilenced` для нашого `audioSessionId` → `listen.host_warning{W_MIC_SILENCED, active:true}` (зняття → `false`). На **API 28** цього прапора немає — покладаємося лише на детекцію нульових семплів у Rust (02 §9.2). На Android 9 інший застосунок може "перехопити" мікрофон: `read` поверне помилку/нулі — працюють `recover()` (§7.3) і `W_MIC_SILENCED`.
- Читання: блок `100 мс = 4410` семплів, `READ_BLOCKING`.

### 7.3 `MicController` (єдиний потік `audioid-mic`, пріоритет `THREAD_PRIORITY_URGENT_AUDIO`)
```
loop while running:
  if capturing: n = source.read(buf, 4410)
                 if n > 0: handle(core.push(buf, n, elapsedRealtime()))
                 if n < 0: recover()                     // ERROR_DEAD_OBJECT → перестворити (до 3 спроб: 0.5/1/2 с), інакше fatal
  else:         sleep(100 ms)                            // пауза: мікрофон закрито
  every ≥250 ms: handle(core.tick(elapsedRealtime()))   // і під час паузи
handle(d): MIC_OFF → source.stop()+release(), capturing=false
           MIC_ON  → створити/запустити source (невдача → retry; після 3 → fatal), capturing=true
           STOP    → завершити цикл і викликати той самий `stopSession()`, що й `ACTION_STOP` (`listen.stop` у Rust ідемпотентна)
```
Один потік → директиви серіалізовані, без гонок. `MicController.start()` повертає `false`, якщо джерело не вдалося відкрити (після 3 спроб) — сервіс тоді діє за §8.2. `fatal` → `core.call(listen.stop)`, alert-сповіщення "Мікрофон недоступний", `stopSelf()`.
**Не обробляти семпли** (жодних gain/DC/фільтрів). Не логувати аудіо; нічого не писати на диск.

---

## 8. Сервіси

### 8.1 `CompileService` (FGS `dataSync`)
- **Старт `queue.start`/`queue.resume` (Kotlin-частина):** (1) перевірити `compile.only_charging` (кеш налаштувань з `settings.*`): без зарядки → `E_STATE{details.reason:"not_charging"}`; (2) `StorageGuard`: вільно `< 50 МБ` → `E_STORAGE_FULL`; (3) `ContextCompat.startForegroundService(CompileService)`; (4) `nCall(queue.start|resume)`. Помилку старту FGS ловити як `IllegalStateException`/`SecurityException` (клас `ForegroundServiceStartNotAllowedException` існує лише з API 31 — перевіряти тип тільки при `SDK_INT ≥ 31`, щоб не посилатися на відсутній клас на API 28–30) → `E_STATE{reason:"fgs_not_allowed"}`.
- **`onStartCommand`:** негайно `ServiceCompat.startForeground(this, 1002, notification, FOREGROUND_SERVICE_TYPE_DATA_SYNC)`; повертає `START_NOT_STICKY`.
- **Сповіщення** (`compile_status`, LOW): "Компіляція N / M" + determinate-прогрес; дії "Пауза"/"Скасувати" (`PendingIntent.getService`). Оновлення ≤ 1/с.
- **Життя сервісу:** зупиняється на `queue.state=idle`; при `paused` — лишається (текст "Призупинено"), авто-зупинка через 30 хв паузи. На `queue.finished` при `notify.on_compile_done=true` — alert-сповіщення "Компіляцію завершено: {done} готово, {failed} помилок".
- **`onTimeout`** (API 34: `onTimeout(startId)`, API 35+: `onTimeout(startId, fgsType)`): `nCall(queue.pause)`, alert "Компіляцію призупинено системою (ліміт часу). Відкрийте застосунок і продовжіть", `stopSelf()` одразу (інакше ANR).
- **`ThermalWatcher`:** API 29+: `PowerManager.addThermalStatusListener`: статус ≥ `SEVERE` → `queue.pause` (+`pausedByThermal=true`, подія `system.warning W_THERMAL`); ≤ `LIGHT` і прапор → `queue.resume`. **API 28:** Thermal API немає — слухати `ACTION_BATTERY_CHANGED` (`EXTRA_TEMPERATURE`, десяті °C): ≥ 42.0 °C ≡ `SEVERE`, ≤ 38.0 °C ≡ `LIGHT`. Рівень для `app.snapshot.system.thermal` береться з того ж джерела.
- **`PowerGuard` і причини паузи:** Kotlin веде прапори `userPaused` (виставляється, коли UI виконав `queue.pause`; скидається `queue.resume`/`queue.start`/`queue.cancel`), `pausedByThermal`, `pausedByPower`. При `compile.only_charging` слухати `ACTION_POWER_DISCONNECTED/CONNECTED` (динамічний receiver у сервісі): відключення → пауза (`pausedByPower`), підключення → прапор знімається. **Автопродовження (`queue.resume`) лише якщо знято всі системні прапори й немає `userPaused`** — ручну паузу користувача автоматично не скасовувати.

### 8.2 `ListenService` (FGS `microphone`)
- **Передумови `listen.start` (Kotlin):** (1) `RECORD_AUDIO` є, інакше `E_PERMISSION`; (2) **UI видимий** (`AppVisibility`), інакше `E_STATE{reason:"not_visible"}` — mic-FGS з фону заборонений (00 §11); (3) `library.stats.indexable_count == 0` → `E_INDEX_EMPTY` (до старту сервісу, щоб не показувати FGS даремно); (4) `startForegroundService(ListenService)` (помилки старту FGS — як у §8.1).
- **`onStartCommand(ACTION_START)`:** одразу `ServiceCompat.startForeground(this, 1001, notification, FOREGROUND_SERVICE_TYPE_MICROPHONE)` (ліміт ~5–10 с на виклик; на API 28 `ServiceCompat` відкидає тип сам) → `WakeLockHolder.acquire()` → (фонова корутина) `nCall(listen.start)` (Rust готує індекс, шле `index.progress`/`listen.state`) → успіх: створити й запустити `MicController` (**невдалий перший старт мікрофона** → `nCall(listen.stop)`, UI отримує `E_MIC_UNAVAILABLE`, сервіс зупиняється); відповісти UI станом `listening` (команда `listen.start` у роутері чекає на `CompletableDeferred`, який завершує сервіс; таймаут 60 с); помилка (`E_INDEX_EMPTY`, `E_BUSY`…) → `stopForeground(REMOVE)`, `stopSelf()`, віддати помилку UI.
- **`ACTION_STOP`** (UI або дія сповіщення): (якщо надійшла під час `preparing`, коли `listen.start` ще виконується — виставити `cancelRequested` і виконати стоп одразу після повернення `listen.start`) зупинити `MicController` → `nCall(listen.stop)` → звільнити wake lock → `stopForeground(REMOVE)` → `stopSelf()`.
- **Режим рестарту:** `START_NOT_STICKY`. Після вбивства процесу сервіс **не** відроджується (W4). `onTaskRemoved` — нічого не робити (свайп із "нещодавніх" не зупиняє слухання).
- **Сповіщення** (`listen_status`, LOW, `ongoing`): "Слухання активне" / "Пауза" / "Підготовка…" (змінювати лише при зміні стану), дія "Зупинити". Користувач може змахнути його (Android 14+) — сервіс продовжує працювати; не покладатися на нього.
- **Wake lock:** `PARTIAL_WAKE_LOCK`, тег `audioid:listen`, `setReferenceCounted(false)`, `acquire(15 хв)` і **поновлення** кожні 10 хв з потоку мікрофона; відпускається в `onDestroy`/stop. Тримається впродовж усієї сесії (включно з паузою, щоб таймер паузи був точним).
- **Відновлення після зникнення слухання:** `listen_desired` зберігає Rust. При старті UI `app.snapshot.flags.interrupted_listen=true` → банер "Слухання було перервано — Відновити" (кнопка в UI → звичайний `listen.start`). Окремо: коли сервіс завершується **аварійно у живому процесі** (fatal мікрофона, `listen.state=error`), показати alert-сповіщення (§9) з тапом, що відкриває Activity з `resume_listen=true`; Activity (видима) сама викликає `listen.start`.

---

## 9. Сповіщення (`notify/`)

| Канал | id | Важливість | Примітка |
|---|---|---|---|
| `recognition` | "Розпізнавання" | HIGH | lockscreen `PUBLIC`; звук/вібрація за системним дефолтом каналу |
| `listen_status` | "Слухання" | LOW | FGS |
| `compile_status` | "Компіляція" | LOW | FGS |
| `alerts` | "Важливі події" | DEFAULT | |
Канали створюються в `AudioIdApp.onCreate` (ідемпотентно). ID сповіщень: FGS слухання `1001`, FGS компіляції `1002`, розпізнавання — кільце `1100..1109`, alerts `1200`.

**`RecognitionNotifier` (за подією `listen.match` із `notify=true`):**
```kotlin
NotificationCompat.Builder(ctx, "recognition")
  .setSmallIcon(R.drawable.ic_stat_audioid)
  .setContentTitle(getString(R.string.app_name))   // "AudioID"
  .setContentText(name)             // РІВНО display_name, напр. "Track_01.mp3"
  // жодного subText/bigText/ticker
  .setShowWhen(false)
  .setAutoCancel(true)
  .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
  .setContentIntent(openApp(extra "open"="history"))   // PendingIntent.FLAG_IMMUTABLE
```
Якщо сповіщення вимкнені (`NotificationManagerCompat.areNotificationsEnabled()==false`; на Android 13+ це також відсутність `POST_NOTIFICATIONS`) — не показувати; один раз емітити `system.warning W_NOTIF_DENIED`. Кільце з 10 id: нове розпізнавання займає наступний id (старше замінюється).

---

## 10. Дозволи (`PermissionCoordinator`)
- `RECORD_AUDIO` — runtime-дозвіл на всіх версіях. `POST_NOTIFICATIONS` — runtime-дозвіл **лише на Android 13+** (`ApiCaps.needsNotifPermission`); на 9–12 сповіщення дозволені за замовчуванням, і користувач може вимкнути їх у системних налаштуваннях. `perms.notifications` у `app.snapshot` = `NotificationManagerCompat.areNotificationsEnabled()`; `perm.request{notifications}` на SDK < 33 відкриває системні налаштування сповіщень застосунку замість діалогу (`granted` = поточний стан). Лаунчери реєструються в `onCreate` Activity.
- `perm.request{name}`: показати системний діалог → `{granted, permanently_denied}`. `permanently_denied` = відмова, `shouldShowRequestPermissionRationale=false` і дозвіл запитували раніше (прапор у `SharedPreferences`). Для такого випадку UI пропонує `app.open_system_settings{target:"app"}`.
- `perm.changed` — події при `ON_START` Activity і після кожного результату.
- Відкликання дозволу в налаштуваннях вбиває процес (поведінка Android) — це вкладається в сценарій "системне вбивство".
- `battery_unrestricted` = `PowerManager.isIgnoringBatteryOptimizations(packageName)`; `app.open_system_settings{target:"battery"}` відкриває `Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS` (список, **не** запит-діалог; D-29).

---

## 11. Activity, навігація, "назад"
- **`MainActivity`** (пакет `app`) лише **хостить** UI: `enableEdgeToEdge()` + `setContent { AudioIdRoot(AppGraph.store, AppGraph.coreApi) }`. Вигляд, теми, insets і екрани — файл 01; подій `system.insets/theme/visibility` немає (00 §8.6).
- **Старі версії (API 28–29):** `enableEdgeToEdge(statusBarStyle, navigationBarStyle)` (activity-ktx 1.8+) сам виставляє вигляд іконок системних панелей; стиль залежить від теми (`ui.theme` або системної), яку знає UI, тому повторний виклик робить `AudioIdRoot` через `SideEffect` (01 §3). `layoutInDisplayCutoutMode = SHORT_EDGES` — у `onCreate`. Не покладатися на примусовий edge-to-edge Android 15+.
- **`AppVisibility.visible`** — `true` між `ON_START` і `ON_STOP` Activity (внутрішній стан shell для `ListenService` і `EventHub`, не подія UI).
- **«Назад»:** UI сам обробляє `BackHandler` (закрити діалог/sheet, вийти з режиму вибору, повернутися з Налаштувань; 01 §5). Кореневий `OnBackPressedCallback` shell реєструється в `onCreate` **до** `setContent`, тому спрацьовує останнім — коли UI «назад» не поглинув: якщо сервіси працюють → `moveTaskToBack(true)`, інакше `finish()`. `enableOnBackInvokedCallback="true"` (predictive back).
- **Intent-extras** (`onCreate`/`onNewIntent`): `open=history|listen|compile` → подія `app.navigate{screen}` у `events` (shell тримає останній необроблений запит, доки UI не підпишеться); `resume_listen=true` → якщо Activity видима, виконати `listen.start` (як з UI) і `app.navigate{screen:"listen"}`.
- Нічого не обчислювати у фоні в UI-шарі: на `ON_STOP` колектори UI зупиняються самі (`collectAsStateWithLifecycle`); на `ON_START` UI викликає `app.snapshot` (00 §8.1).

---

## 12. Життєвий цикл: сценарії (обов'язково перевірити вручну, L4)

| Сценарій | Очікувана поведінка |
|---|---|
| Згортання застосунку під час слухання | FGS живе, мікрофон працює, розпізнавання → сповіщення |
| Екран вимкнено | Те саме; wake lock утримує CPU |
| Свайп із "нещодавніх" | Activity знищується, сервіс і Rust живі; при поверненні UI виконує `app.snapshot` і показує актуальний стан |
| Системне вбивство процесу | Слухання зупинене; при відкритті — банер "перервано — Відновити"; черга — `interrupted_queue`; жодної мовчазної видимості "працює" |
| Перезавантаження | Нічого не стартує саме (не-ціль); банери як вище |
| Інший застосунок захопив мікрофон / дзвінок | `W_MIC_SILENCED` → стан `degraded`, видимий банер; після звільнення — само відновлюється |
| Системний перемикач приватності мікрофона | Тиша → `W_MIC_SILENCED` |
| Підключена Bluetooth-гарнітура | Попередньо обраний вбудований мікрофон; якщо система все одно маршрутизує — симптом "тиша/тихо" покривається `W_MIC_SILENCED` |
| Doze / Battery Saver / OEM-вбивця | FGS+wake lock; банер `W_BATTERY_OPT`: на API 30+ за `ApplicationExitInfo` і `!battery_unrestricted`, на API 28–29 — евристика: `listen_desired` був `1`, сервіс не працює і `!battery_unrestricted` |
| Android 9–10: інший застосунок відкрив мікрофон | `AudioRecord.read` повертає помилку/нулі → `recover()` та `W_MIC_SILENCED` (прапора `isClientSilenced` немає) |
| Мало місця | `W_STORAGE_LOW` < 200 МБ; `queue.start` заблоковано < 50 МБ; `E_STORAGE_FULL` від Rust → пауза |
| Activity знищено/перестворено системою (пам'ять) | Стан UI — у `rememberSaveable`/ViewModel; стор і ядро живі; UI викликає `app.snapshot` і продовжує |
| Поворот екрана / зміна теми / розміру шрифту | Без перестворення Activity (`configChanges`); Compose перемальовує за новою конфігурацією |
| Відкликання `RECORD_AUDIO` | Процес завершується системою → "системне вбивство" |

**`ExitInfoReader`:** лише API 30+ (`ApiCaps.hasExitInfo`): при старті `ActivityManager.getHistoricalProcessExitReasons(null,0,5)` → зберегти причини для `diag.info.last_exit_reasons` та для вирішення про `W_BATTERY_OPT` (ознаки вбивства системою/ліміту ресурсів). На API 28–29 повертає порожній список; рішення про `W_BATTERY_OPT` — за евристикою з таблиці вище.

---

## 13. Логи і збої
- `LogFile`: `filesDir/logs/app.log` (ротація 1 МБ × 3, запис у фоновому потоці). Рівні: `E/W/I`; `D` лише у debug. Імена файлів — тільки `D`.
- `CrashHandler`: `Thread.setDefaultUncaughtExceptionHandler` → записати стек у `app.log` → делегувати попередньому обробнику.
- Нативні краші (SIGSEGV) → tombstone Android; наступний старт зчитує причину через `ExitInfoReader` (`REASON_CRASH_NATIVE`) і логує.
- Дозволити запуск із `-Xcheck:jni` у тестах (інструментальні, Stage 4–5).

---

## 14. Тести

**JVM unit (без пристрою):**
- `CoreApiImpl`/`CommandRouter`: повна таблиця маршрутів; внутрішні команди з UI → `E_UNKNOWN_CMD`; некоректна відповідь Rust → `E_INTERNAL`; виняток у хендлері; таймаути (швидкі — 15 с, тривалі — без); `startup=Failed` → `E_INTERNAL` (крім виняткових команд); `library.remove` прибирає `released_uris/staged_paths`.
- `GrantPolicy` (параметризований `ApiCaps.persistSafe`): API ≥ 30 — 479→persist, 480→staging; API 28–29 — 95→persist, 96→staging; виняток → staging; бюджет staging `min(вільне/3, 3 ГБ)`.
- `ApiCaps`: значення для SDK 28/29/30/31/33/34/35/36.
- `EventHub`: latest-wins зливаються в `StateFlow`; `listen.level` відкидається, коли UI невидимий; reliable-події доходять усі й по порядку навіть при повільному підписнику; внутрішні споживачі працюють без підписників.
- `ArchitectureTest`: `ui` не імпортує `nativebridge/service/saf/audio/notify/system/shell`; `shell` не імпортує `ui` і `androidx.compose`.
- `RecognitionNotifier`: `title == app_name`, `text == name`, відсутні `subText/bigText`, кільце з 10 id.
- `MicController` з `FakePcmSource` + `FakeCore`: директиви `MIC_OFF/ON/STOP`, паузa не читає джерело, тик під час паузи, відновлення після `ERROR_DEAD_OBJECT`, fatal після 3 спроб.
- Фільтр файлів (розширення/MIME), побудова пакетів імпорту по 100.
- Санітизація `suggested_name` (заборонені символи, довжина, порожнє → `audioid-library`).

**Інструментальні (`androidTest`):**
- `CoreApiImpl` на справжньому `NativeCore`: `app.hello`, `app.snapshot`, потік подій після `settings.set`; перестворення Activity не губить стан (стор у `AppGraph`). Compose-екрани тестує файл 01 §12.
- Сервіси: старт `ListenService` з видимої Activity → тип `microphone` активний; `ACTION_STOP`; старт `CompileService` + `onTimeout`-шлях (симуляція).
- SAF: тестовий `DocumentsProvider`, що віддає MP3-фікстури: імпорт 20 файлів, імпорт папки, ліміт (мок grants: 96 для API 28–29, 480 для API 30+) → staging; видалення → release.
- Пакет: `pack.export` → `pack.import` через SAF-fd на тому ж пристрої (merge без дублікатів, повторний імпорт нічого не змінює); перевірка, що Kotlin не торкається вмісту пакета й передає `selection`/`collection_id` без змін; ім'я файла з `suggested_name` санітизується; `fallback_name` береться з імені вибраного файла.
- Наскрізний: `FilePcmSource` подає WAV зі справжнім треком із бібліотеки → `listen.match` → сповіщення з рівним ім'ям файлу.
- Процес-смерть: `am kill` під час черги/слухання → повторний запуск → `interrupted_*` банери, коректне відновлення черги.
- Дозволи: `GrantPermissionRule`, відмова/«більше не питати».

**Ручна матриця (≥ 3 пристрої: Android 9–10, Android 12–14, Android 16; OEM Samsung/Pixel + Xiaomi):** усі рядки таблиці §12 + 8-годинний soak + замір батареї (екран вимкнено) + 1000-файлова черга ×3.

---

## 15. Критерії завершення для Android
- [ ] Маніфест рівно за §3; `INTERNET` відсутній; `allowBackup=false`.
- [ ] Працює на Android 9–16: збірка запускається на емуляторі API 28 і на реальному пристрої з Android 9–10; усі відмінності за версіями зосереджені в `ApiCaps`.
- [ ] `checkManifestPermissions` зелений (merged manifest = білий список §3); unstripped `.so` архівуються.
- [ ] `pack.export`/`pack.import` працюють через SAF (fd) без читання вмісту в Kotlin; `collection_id`/`selection` передаються без змін; `library.pick` і `collection.delete` коректно відпускають доступи.
- [ ] Mic-FGS стартує лише з видимого UI/дії користувача; усі сценарії §12 поводяться за таблицею.
- [ ] Router покриває всі команди 00; contract-тести на JSON-фікстурах зелені.
- [ ] `CoreApiImpl` реалізує 00 §8.6; `ui` і shell залежать лише через `api` (`ArchitectureTest` зелений); WebView/`androidx.webkit` відсутні в залежностях APK.
- [ ] Імпорт 50+ файлів і папки 1000+; перевірено ліміт grants (96/480 за версією) → staging; відновлення черги після `am kill`.
- [ ] Сповіщення про розпізнавання — `title == display_name`, без іншого тексту.
- [ ] `.so` проходять `checkElfAlignment`; R8-збірка працює (keep-правила JNI).
- [ ] Soak 8 год слухання без росту пам'яті; жодних ANR/необроблених винятків у `app.log`.
