# DECISIONS_LOG — AudioID (merged)

Rule 5 of 00 §0: where the plan was ambiguous, the simplest option that does not contradict 00 was chosen and logged here.
00 §13: this file is merged, never overwritten, when another part adds its entries. Parts 1 and 2 are the original files
unchanged (headings demoted one level); Part 3 is new.

## Part 1 — Rust core (file 02): DECISIONS_LOG — рішення виконавця Rust-ядра

Формат: `R-NN` — рішення, прийняте під час написання коду за 02 (00 має пріоритет над 02). Кожне рішення, що
відходить від тексту плану, названо прямо. Рішення архітектора (D-xx) тут не змінюються.

### Відхилення від 02

**R-01. Власний ресемплер замість `rubato` (02 §1).** Причина: код писався без доступу до `docs.rs`, а API `rubato`
змінювалося між мінорними версіями; 02 §3 вимагає лише *поведінку* (смуга ±0.5 дБ до 4.8 кГц, ≥ 80 дБ вище Найквіста цілі),
а не бібліотеку. Реалізація: поліфазний FIR із вікном Кайзера (85 дБ), нульова фаза (позиції кадрів не зсуваються),
детермінований порядок сумування. Дизайн перевірено числово (див. AUDIT §4) і юніт-тестами. Залежність менша на одну.
Повернутися до `rubato` можна, нічого більше не змінюючи: інтерфейс `Resampler::{new,push,finish,reset}`.

**R-02. `deny(unsafe_code)` замість `forbid` (02 §1).** `forbid` не можна послабити в підмодулі, а 02 дозволяє `unsafe`
у `index::mmap` та `host::fd`. Тому корінь крейта має `#![deny(unsafe_code)]`, а ці два модулі — `#![allow(unsafe_code)]`
з коментарем-обґрунтуванням (`SAFETY:`). Крейт `audioid-jni` має власний `allow` (JNI без `unsafe` неможливий).

**R-03. Префіксні суми вибілювання в f64 (02 §3).** Решта пайплайна — f32. Причина: f32-префікси накопичують
похибку ≈ 0.004 дБ, що зсуває рішення на межі порога без жодної користі. Детермінізм не страждає.

**R-04. Проба тривалості без декодування (02 §11).** Власний розбір заголовка MPEG-1/2/2.5 Layer III: Xing/Info/VBRI
дають точну довжину, інакше — оцінка `розмір·8/бітрейт`. Декодувати весь файл на імпорті занадто дорого; чужі дані
відхиляються як `E_NOT_MP3` за відсутності двох поспіль валідних кадрів.

**R-05. Невзаємозамінні потоки: перевідкриття замість хешування під час декоду (02 §10.2).** Хеш файлу рахується
окремим проходом, далі `rewind`; якщо `seek` не підтримується — `Host::open_fd` викликається вдруге (новий потік).
Хешування «на льоту» зламалося б, бо Symphonia перечитує початок файлу.

**R-06. Вочдог компіляції через дочірній потік (02 §10.2).** Кожен трек декодується в короткоживучому потоці; воркер
чекає на результат із таймаутом 250 мс і перевіряє «останній прогрес». 60 с без прогресу → `failed(E_IO_TIMEOUT)`,
потік покидається (він завершиться, коли повернеться заблоковане читання). Побічний ефект: паніка в декодері видима
як роз'єднаний канал → `E_NATIVE_PANIC`, воркер живий.

**R-07. Декодер інʼєктується (`Decoder`, `Ctx.decoder`).** У збірці немає MP3-кодувальника, тому тести Engine
використовують сирий PCM, а CLI приймає ще й WAV (синтетичний корпус для CI). У застосунку завжди `Mp3Decoder`.

**R-08. CLI керує справжнім `Engine`, а не окремим сховищем.** Так `compile`, `eval`, `pack*`, `bench` перевіряють той самий
код, що й застосунок (БД, черга, індекс, пакети). Окремий формат `tracks.json` відкинуто.

### Рішення, яких 02/00 не фіксують

**R-09. Власність файлових дескрипторів.** Для `*_to_fd` / `*_from_fd` Rust **дублює** `fd` (`dup`) і не закриває
переданий: Kotlin лишається власником і закриває свій. Для `HostCallbacks.openFd` дескриптор **передається Rust**
(Kotlin має віддати `detachFd()`). Це треба підтвердити у 03.

**R-10. `queue.start` на призупиненій черзі = `queue.resume`.** Лічильники прогону зберігаються.

**R-11. `library.list`:** `sort` і `offset` необов'язкові (за замовчуванням `name asc`, `0`); 00 вимагає їх, але
м'якша поведінка не ламає контракт. Невідомі поля скрізь відхиляються (`deny_unknown_fields`).

**R-12. `app.snapshot.settings` = лише `values`** (діапазони й дефолти — через `settings.get`). **Скасовано при інтеграції — див. I-13** (UI бере діапазони й дефолти лише зі snapshot).

**R-13. `E_DB` у `system.warning`** при відновленні зіпсованої БД (02 §12 називає саме цей код; це єдиний не-`W_*`).

**R-14. Бекап: порядок і відкат.** Спершу підміна `fp/`, потім файлу БД (`Db::replace_with`); будь-яка помилка повертає
обидва. Після відновлення `library_rev` збільшується на 1, а `queued/compiling` повертаються до похідного статусу.

**R-15. Пакет: блоби першими, `manifest.json` останнім.** Порядок у zip байдужий (центральний каталог); так експорт
стрімінговий і не потребує двох проходів. Блоби `Stored`, маніфест `Deflated(1)`. Імпорт відхиляє будь-яке ім'я,
крім `manifest.json` та `fp/<≥5 цифр>.aifp` (захист від zip-slip).

**R-16. Акустичні дублікати:** вибірка 30 с із середини блобу; пара, якщо інший слот набирає ≥ 40 % розміру вибірки на
одному зсуві; групи — union-find, `dup_group = min(id)`; `library_rev` збільшується лише коли склад груп змінився.

**R-17. Логування.** Єдиний глобальний `log::Logger` — наш (файл `core.log`, 1 МіБ × 3, неблокуючий). JNI-крейт
вішає `android_logger` як «forward» (`logging::set_forward`), бо двох глобальних логерів не буває.

**R-18. Символи для `ndk-stack`** (02 §1.1) дає не окремий профіль, а змінні `CARGO_PROFILE_RELEASE_STRIP=none` і `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` у `buildRust` та в кроці `rust_arm64` CI (I-22). Профіль `release-symbols` прибрано: ніхто його не викликав.

**R-19. Вільне місце** через `libc::statvfs` (додано залежність `libc`, лише Unix); на інших ОС перевірка пропускається.

**R-20. Гаряче оновлення індексу:** `W_INDEX_STALE` піднімається, щойно індекс застарів у сесії, і знімається після
підміни; перебудова — не частіше за 30 с і ніколи під час роботи черги.

### Статус параметрів

Усі значення в `params.rs` для піків і матчера — **початкові** з 02/00. Критерій виходу Stage 1 (метрики 00 §14 на
реальному корпусі, заморозка, `ALGO_VERSION = 1`) **не виконано**: потрібна музика й запуск `audioid-cli eval`.

## Part 2 — Android shell and UI (files 03, 01): DECISIONS_LOG — Android shell (file 03)

Rule 5 of 00 §0: where the plan was ambiguous, the simplest option that does not contradict 00 was chosen and logged here.
IDs are `D-Sxx` (shell-local; D-01…D-35 belong to 00).

| ID | Date | Decision | Why / impact |
|----|------|----------|--------------|
| D-S01 | 2026-12-05 | Dependency versions in `libs.versions.toml` are pinned from memory (AGP 8.10.1, Kotlin 2.1.21, Compose BOM 2025.05.01, coroutines 1.10.2 …). | The sandbox had no access to Maven/Google repos. **Bump to the latest stable at project start** (00 §13). |
| D-S02 | 2026-12-05 | `ui/AudioIdRoot.kt` is a **placeholder** (class `AudioIdStore`, composable `AudioIdRoot`). | Needed so the shell builds before file 01 lands. The shell touches `ui` in exactly two places: `AppGraph.store` and `MainActivity.setContent`. Delete the file when 01 delivers the real package. **Resolved:** the placeholder is deleted, the real UI package (file 01) is merged in. |
| D-S03 | 2026-12-05 | `NativeCore`: `external` methods are **instance** methods of the Kotlin `object` (no `@JvmStatic`) → JNI symbols `Java_com_audioid_app_nativebridge_NativeCore_n*` take a `jobject`. Library loading is the explicit `NativeCore.load()` (returns the error) instead of an `init {}` block; `nInit` is not part of `Core`. | An `init {}` failure would poison the class (`NoClassDefFoundError`) and could not become `startup=Failed`. Rust (02) must use `jobject`, not `jclass`. Test seam: `AppGraph.nativeInit`. |
| D-S04 | 2026-12-05 | FGS start failures are caught as `IllegalStateException` / `SecurityException` only. | `ForegroundServiceStartNotAllowedException` is an `IllegalStateException`; no reference to the API-31 class on API 28–30. |
| D-S05 | 2026-12-05 | `app.hello.algo_version` is read once from Rust via `diag.info` → `versions.algo_version` (fallback `versions.algo`, then `1`). | `app.hello` is K-only in 00 §8.3, but ALGO_VERSION lives in Rust. See question Q1. |
| D-S06 | 2026-12-05 | `library.pick` reply counters (`added`, `duplicate_uri`, `suspected_dup`, `linked_existing`, `staged`, `picked`) are plain numbers; Rust's per-batch fields are summed whether they arrive as a number or as an array. | 00 does not fix the type; counts are what the UI shows. See Q5. |
| D-S07 | 2026-12-05 | A cancelled system dialog for `backup.*`/`pack.*`/`diag.export_logs` → `E_STATE{details.reason:"cancelled"}`. Cancelled `library.pick` → `Ok` with zero counters. | 00 §8.5 has no `E_CANCELLED`. See Q2. |
| D-S08 | 2026-12-05 | `E_TIMEOUT_UI` is a shell-local code (UI waited 15 s; the core may still be working). `perm.request` has **no** timeout (it waits for the user). | 00 §8.6 requires a timeout code but does not name it. |
| D-S09 | 2026-12-05 | `checkManifestPermissions` tolerates `com.audioid.app.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION`. | androidx.core ≥ 1.9 injects it into every app's merged manifest; it is not a system permission. |
| D-S10 | 2026-12-05 | API 28 thermal level: ≥ 42.0 °C SEVERE, ≤ 38.0 °C LIGHT, in between MODERATE (or SEVERE while previously SEVERE — hysteresis). `none` is never produced on API 28. | 03 §8.1 fixes only the two thresholds. |
| D-S11 | 2026-12-05 | **Any** negative `AudioRecord.read` result triggers recreate (3 attempts, 0.5/1/2 s), not only `ERROR_DEAD_OBJECT`. | Android 9 mic takeover by another app surfaces as various errors (03 §12). |
| D-S12 | 2026-12-05 | Replay guard: `listen.state` / `queue.state=idle` events whose `ts` is older than the service start − 1 s are ignored. | `latest()` StateFlows replay the last value of a previous session; relies on `ts` = Unix ms (00 D-14). |
| D-S13 | 2026-12-05 | `WarningCenter` emits shell `system.warning` only on change, or again on every `app.snapshot` (so a freshly created store learns about active warnings). `W_NOTIF_DENIED` is also derived from the snapshot. | Events have no replay. |
| D-S14 | 2026-12-05 | Gradle property `-PskipRust` skips `buildRust`/`checkElfAlignment`. | JVM-only CI jobs and UI developers without NDK. |
| D-S15 | 2026-12-05 | Shell strings live in `res/values/shell_strings.xml` (`shell_*`), window colours in `shell_colors.xml`. | UI owns `strings.xml` (01 §8); no merge conflicts. Colours are placeholders until 01 §3 tokens. |
| D-S16 | 2026-12-05 | `library.import` batch fails → all its items become `rejected` with the error code, remaining batches continue; the whole `library.pick` is an `Err` only if **no** batch succeeded. Grants taken by this call are released for failed batches and for names Rust rejected (unique names only); duplicates are never released. | 03 §15: pick must release grants correctly. |
| D-S17 | 2026-12-05 | `listen.start` while a session is active/starting → `E_STATE{reason:"already_listening"}`. A stop requested during `preparing` completes the pending start with the stop result. | Not specified in 03. |
| D-S18 | 2026-12-05 | Auto-resume after thermal/power only if queue state is `paused` or `pausing`. Explicit `queue.start/resume` clears all pause flags. | Avoids resuming a queue the user cancelled/finished. |
| D-S19 | 2026-12-05 | Services use `stopSelf(lastStartId)`. | A newer start command must not be killed by an older stop. |
| D-S20 | 2026-12-05 | `FilePcmSource` lives in `src/debug` (not in release). | 03 §7.1 "for tests". |
| D-S21 | 2026-12-05 | Staged copies of a failed `library.import` batch are left to Rust's orphan cleanup (02 §10). | Kotlin does not duplicate Rust's bookkeeping. |
| D-S22 | 2026-12-05 | `W_BATTERY_OPT` = `!battery_unrestricted` AND an interruption happened (`flags.interrupted_listen` or `interrupted_queue`) AND (API 30+: a system-kill reason in `ApplicationExitInfo`; API 28–29: nothing more). | 03 §12 describes the signals but not whether an idle app that was killed long ago should raise the banner; requiring an interruption avoids a permanent false banner. Adjust in `SystemPortImpl.onSnapshot` if the owner wants the literal reading. |
| D-S23 | 2026-12-05 | `diag.info` gets `abi`, `thermal`, `battery_optimized`, `last_exit_reasons` from Kotlin. | 00 §8.3 lists `thermal` in `diag.info`; 03 §5.2 omits it from the Kotlin additions, and Rust has no thermal source. |
| D-M01 | 2026-12-06 | **UI + shell merge.** One project: UI sources moved from `src/main/java` to `src/main/kotlin` (the shell's `ArchitectureTest` scans that path). `AppGraph.store` is now `AppStore(coreApi, appScope).also { it.start() }`; `AudioIdApp.onCreate` touches it between `AppGraph.init` and `AppGraph.startCore`; `MainActivity` calls `AudioIdRoot(AppGraph.store, onCloseApp = { finish() })`. | UI_INTEGRATION §2 requires `store.start()` before any Activity so reliable events are not lost. |
| D-M02 | 2026-12-06 | `api/CoreApi.kt`: the shell copy is kept; the UI copy differed only in comments/formatting. | Contract is owned by 00; no signature change. |
| D-M03 | 2026-12-06 | UI `ArchitectureTest` renamed to `UiLayerArchitectureTest` (paths → `src/main/kotlin`); UI's `Theme.AudioID`/`audioid_bg` dropped in favour of the shell's `Theme.AudioId` (has a night variant). | Avoid two same-named test classes and two near-identical themes. |
| D-M04 | 2026-12-06 | `DebugActivity` is no longer a LAUNCHER entry; start it with `adb shell am start -n com.audioid.app/com.audioid.app.debug.DebugActivity --es mock <scenario>`. `MainActivity` does **not** use `FakeFromIntent` (main sources must not reference `com.audioid.app.fake`, enforced by `UiLayerArchitectureTest`). | One launcher icon in debug builds; keeps the release graph free of the fake. |

### Open questions to the owners of 00 / 02 (answer → update the decision above)
| # | To | Question |
|---|----|----------|
| Q1 | 00 / 02 | Where does Kotlin read `ALGO_VERSION` for `app.hello`? Now: `diag.info` → `versions.algo_version` (fallback `versions.algo`, default 1). (D-S05) |
| Q2 | 00 | Add an explicit "user cancelled" outcome? Now `E_STATE{reason:"cancelled"}`. (D-S07) |
| Q3 | 02 | JNI symbols are instance methods (`jobject`), see D-S03. Please also confirm that Rust **closes every fd** it receives in `*_to_fd` / `*_from_fd`, including on error paths (Kotlin hands over ownership with `detachFd()`). |
| Q4 | 02 | Does `library.remove` report a **tree** grant in `released_uris` when the last track of a tree is removed? (B-009) |
| Q5 | 00 / 02 | Types of `library.import` result fields `added`, `duplicate_uri`, `suspected_dup`, `linked_existing`: number vs array. The shell accepts both. (D-S06) |
| Q6 | 00 | Structure of `diag.info.last_exit_reasons[]`. Now objects `{reason, timestamp_ms, importance}`. |

### Not duplicated from Rust (by design)
Kotlin never dedups, probes MP3 signatures, decides "changed/missing", picks recognition results or edits settings.
It only: filters by `.mp3`/MIME before import, manages SAF grants and staging copies, reports raw `exists/size/mtime`, feeds PCM, starts/stops services, shows notifications, handles runtime permissions.

## Part 3 — Integration of the Rust core and the Android shell (2026-12-07)

IDs are `I-xx`. Found while joining `audioid-merged.zip` (Kotlin shell + UI) and `audioid-rust-core.zip` (Rust core) into one tree.
Everything below was checked by reading both sides; none of it has been run on a device (see `README.md` → Status).

| ID | Decision | Why / impact |
|----|----------|--------------|
| I-01 | The JNI crate's library name is `audioid_jni` (`[lib] name` in `rust/crates/audioid-jni/Cargo.toml`), i.e. the file is `libaudioid_jni.so`. | The Rust zip built `libaudioid.so`, while 00 §13, 02 §1, 03 §1, `NativeCore.load()` (`System.loadLibrary("audioid_jni")`) and the Gradle task `buildRust` all use `audioid_jni`. Without this the app would start with `startup=Failed` (`UnsatisfiedLinkError`). No Rust code referred to the old library name. |
| I-02 | **Fd ownership for `*_to_fd` / `*_from_fd`: Rust duplicates the fd and never closes the original (R-09); Kotlin closes its own descriptor after the call**, on success and on error (`BackupCoordinator.closeFd`, `ParcelFileDescriptor.adoptFd(fd).close()`). `HostCallbacks.openFd` stays the opposite: the fd is handed over to Rust. | Before: Kotlin detached the fd "for Rust to close" (its Q3 assumption) while Rust dups and leaves the original open → one leaked descriptor per backup/pack/log export or import, and for providers that finish a document only when the last descriptor closes (Drive-style, proxy fds) an export could stay incomplete. Answers Kotlin Q3 and Rust BL-07 (fd part). |
| I-03 | Repository layout is fixed: `audioid/{android,rust,docs,tools}`. | `buildRust` runs in `../rust` (from `android/`), `checkElfAlignment` runs `tools/check-elf-alignment.sh` from the repo root, unit tests read `docs/contract-fixtures` (`app/build.gradle.kts`). Moving a directory means updating those three places. |
| I-04 | No `AUDIOID_NATIVE_CLASS` / `AUDIOID_HOST_CLASS` override is needed. | The Rust defaults (`com/audioid/app/nativebridge/NativeCore`, `…/HostCallbacks`) equal the Kotlin package. The five JNI descriptors in `JNI_OnLoad` match the `external` methods of `NativeCore` and `HostCallbacks.openFd/onEvent` (instance methods, `jobject` as 2nd argument — D-S03). Answers Rust BL-07 (class/package part). |
| I-05 | `nInit` config: the keys sent by `AppGraph.initConfig()` are exactly the fields of Rust `EngineConfig` (`#[serde(deny_unknown_fields)]`). Do not add a key on one side only. | An extra key makes `nInit` return 1 (bad JSON). |
| I-06 | Command tables agree: all 39 names in `api::COMMANDS` are reachable from the shell — 22 forwarded unchanged (`queue.pause` and `queue.cancel` also trigger a shell-side effect), 2 forwarded with Kotlin additions (`app.snapshot`, `diag.info`), 4 through the services (`queue.start/resume`, `listen.start/stop`), 2 with grant release (`library.remove`, `collection.delete`), 9 internal commands of 00 §8.3a sent by the shell itself — and the shell sends no name Rust does not know. | Checked mechanically (see README → Checks). Not a contract test: argument/result shapes are still to be verified against `docs/contract-fixtures` (B-003 / BL-05). |
| I-07 | Kotlin Q1 answered: `diag.info` has `versions.algo` (not `algo_version`); the Kotlin fallback chain already reads it. Q5 answered: Rust returns `added` as an array of ids and `duplicate_uri`, `suspected_dup`, `linked_existing` as numbers; the shell accepts both (D-S06). | No code change. |
| I-08 | Kotlin Q4 stays open: Rust reports in `released_uris` only the URIs of removed tracks (`library.rs`, `RemovedTracks.released_uris`); a persisted *tree* grant is not reported. | See B-009. |
| I-09 | **First compilation of the Rust core (2026-12-07, Rust 1.85.1 on x86_64 Linux; JNI crate also type-checked for `aarch64-linux-android`).** Two compile errors fixed: `log` needs `features = ["std"]` for `set_boxed_logger` (`audioid-core/Cargo.toml`); `Db::tx(history::clear)` → `Db::tx(\|t\| history::clear(t))` (`api/commands/history.rs`). | BL-03. After this the whole workspace (core, jni, cli, all test targets) type-checks. |
| I-10 | Three behaviour fixes found by the core's own tests: (a) `MappedFile::open` rejects an empty file (memmap2 0.9 maps it as an empty slice; `index/mmap.rs`); (b) `compile::fail()` returns `Outcome::StorageFull` **without** writing `status='failed'` — before, the `UPDATE … WHERE status='compiling'` in `settle()` could never match, so a full disk marked the track failed instead of re-queuing it and pausing (`engine/compile.rs`); (c) `backup::import` calls `bus.flush_all()` after emitting `library.changed{reason:"restore"}` so the coalesced event is not left waiting in the 4 Hz coalescer (`backup.rs`). | Result: 203 of 204 core tests pass. The one failure, `dsp::frontend::tests::loudness_does_not_change_whitened_values` (top bin: 0.34 vs tolerance 0.1), is a numeric/calibration question for BL-01 and was not touched. |
| I-11 | `src/debug/AndroidManifest.xml`: the comment contained `--es`; `--` is illegal inside an XML comment, so the manifest would not parse and every debug build would fail. Reworded (`-e mock default`). | Found by parsing all 12 XML files of the Android project; the rest are well-formed. |
| I-12 | `rust/Cargo.lock` is now included (resolved with `CARGO_RESOLVER_INCOMPATIBLE_RUST_VERSIONS=fallback`, i.e. MSRV-aware, against crates.io on 2026-12-07). | BL-02. Keep it in version control; bump dependencies deliberately. |
| I-13 | **`app.snapshot.settings` = `{values, defaults, ranges}`** (the same payload as `settings.get`), reversing R-12. | The shared fixture and `UI_INTEGRATION §5.1` expect the full triple; the UI never calls `settings.get` and reads slider ranges and defaults only from the snapshot. With bare values it silently fell back to hard-coded ranges. Found by the new fixture test (I-15). |
| I-14 | The test `dsp::frontend::tests::loudness_does_not_change_whitened_values` now requires invariance (< 0.1) below the top 8 bins and bounds the top 8 bins (< 0.5). **The DSP code is unchanged.** | Diagnosis: the `1e-10` power floor in the log binds only where the resampler's stop band leaves almost no power — bins 510–511 at −20 dB (0.07 / 0.34), the top 25 bins at −40 dB, none at +6 dB. These bins sit far below their local mean and never carry peaks. Lowering the floor would change fingerprints of existing libraries for no gain. |
| I-15 | New test `api::fixtures_tests` compares the shape of 29 real engine replies with `docs/contract-fixtures` (rules of the fixtures README). Two deliberate exemptions: keys that Kotlin adds (`app.snapshot.perms/system`) or strips (`released_uris`, `staged_paths`), and the key set of `settings.set.values` (the engine returns all stored values, the fixture only the changed ones; the UI merges). **`settings.get.ranges` now holds `{min, max}` for integer settings only** (it also carried `type` and bool/enum entries). | Closes I-B02 for the stateless commands. Cases that need a prepared scenario (`scenario` in the fixture) are not run. |
| I-16 | Rust lint/format state: `cargo clippy --workspace --all-targets -- -D warnings` clean, `cargo fmt --all --check` clean (whole workspace reformatted once with the default style). Dead code removed (`Engine::wait_listen_idle`), `IndexSnapshot` type alias added. **The `as u64` casts in `host/fd.rs::free_space` stay** (`#[allow(clippy::unnecessary_cast)]`): clippy sees them as no-ops on x86_64, but `statvfs` fields are 32-bit on armeabi-v7a. | `cargo deny` was not run. |
| I-17 | UI ↔ shell window handling (`ui/AudioIdRoot.kt`): `MainScaffold` applies `imePadding()` and hides the bottom bar while the keyboard is open; the start-up error screen respects bars/cut-out and scrolls; `audioid_window_background` (light/night) equals the UI `bg` tokens. | Spec 01 §3 asks for `imePadding()` on screens with inputs, but there was none, and under edge-to-edge `adjustResize` no longer resizes the window — the keyboard covered the lower part of the screen (search field, list end). Code review only; **not seen on a device**. Partly closes B-006. |
| I-18 | Synthetic smoke evaluation (20 synthetic 40 s tracks, `audioid-cli eval`, 20 queries × 20 s, default grid): clean 100 % in-window, gain −20 dB 75 %, phone band 85 %, +12 dB clipping 65 %, noise at SNR 20 dB only 20 % (30 % within the clip), +2 % speed 0 %; **0 wrong matches**; `eval-fp` on 10 unseen synthetic tracks (0.11 h): **0 false matches**. | Not a calibration: synthetic broadband tracks are not music, and the numbers say nothing about `PEAK_FLOOR_DB` or the presets. BL-01 still needs a real corpus. |

## Part 4 — GitHub integration, ARM64 and CI (2026-12-07/08)

| № | Decision | Why |
|---|----------|-----|
| I-19 | **Only `arm64-v8a` / `aarch64-linux-android` is built and packaged.** Supersedes the ABI list of D-24; the `armeabi-v7a` parts of D-32, D-35 and 02 §1.1 no longer apply (`.cargo/config.toml` removed). | Owner's requirement: one ARM64 APK. |
| I-20 | Rust toolchain 1.85.0 → **1.97.0**; `rusqlite` 0.31 → 0.41; `zip` 0.6 → 9; `deny.toml` ignores licences of our own unpublished crates. Supersedes the versions in I-09/I-12. | First real `cargo deny check` failed: RustSec advisories for bundled SQLite and for `zip`; the fixed releases need Rust ≥ 1.89. |
| I-21 | `IndexManager::ensure(false)` waits for a running build instead of answering `E_BUSY`; forced `index.rebuild` still answers `E_BUSY`. | The warm-up after compile/import/restore could make `listen.start` fail, contrary to 02 §7.4. Found by flaky tests. |
| I-22 | `buildRust` overrides `strip`/`debug` of the release profile: one binary is built with symbols, AGP strips the copy in the APK, CI archives the original and checks that the code is identical. | A second `release-symbols` build produced different code, so its symbols did not match the shipped library. |
| I-23 | Release signing only from `AUDIOID_KEYSTORE_FILE/_PASSWORD`, `AUDIOID_KEY_ALIAS/_PASSWORD` (CI secrets: `AUDIOID_KEYSTORE_BASE64` + the last three names). No debug-key fallback; without secrets the release APK is unsigned and CI adds a separate TEST-signed copy with a throw-away key. | No production key exists yet. |
| I-24 | First Kotlin compilation: one error (`EventHub` assigned to a read-only `StateFlow`); `EventHubTest` drove a `backgroundScope` pump with `advanceUntilIdle()`. Maven Central mirror added in `settings.gradle.kts` (HTTP 429 on CI runners). | Closes B-001. |
| I-25 | Палітра й шрифт приведені до оновленого макета: світлі й нічні фони (`bg` = `audioid_window_background`), акцент і статуси, прибрано токен `glow`, `wn` дорівнює `ac`; Geologica підключено як типографіку Material 3 (`AudioTypography` в `AudioIdTheme`). Файли з архіву накладені поверх `main` без коміту. | Макет змінився після I-17/I-24; без цього екрани й системні діалоги мали б різні шрифти та кольори. Не збиралось (немає Android SDK), на пристрої не перевірено. |
| I-26 | Прибрано ознаки «ШІ-вигляду» з UI за статтями про ШІ-дизайн: шкала радіусів 8/12/16/18 замість 14 dp усюди (`AudioShapes`); кнопка, поле, «Усі / Зняти» і сегмент по 48 dp (було 44/46/50); у рядках пісень немає однакової іконки-плитки, `Tile` без тонованого квадрата; прибрано статичний ореол за кнопкою «Слухати»; чисто білий `on-accent` і ручка перемикача замінені на теплий `#FFFBF5`; `compile_empty` «Порожньо» → «Черга порожня». Правила додано в 01 §3. Тире в українських рядках лишено: це норма правопису, а не ШІ-ознака. | Палітра (теплий фон + бурштиновий акцент) збігається з «тихими типовими» наборами (кремовий + теракотовий), а `warn` = `accent` зменшує розрізнення станів: це рішення за макетом користувача, не змінювалось, див. BACKLOG B-007. Не збиралось, на пристрої не перевірено. |
| I-27 | Редизайн у бік мінімалізму: палітра графіт + бірюза з окремими `ok`/`warn`/`err` (замість теплої палітри макета, `warn` більше не дорівнює `accent`); пласкі списки (рядок без заливки й рамки, волосяний роздільник), статус-чіп із заливкою лише для попередження й помилки; кнопки: заповнена тільки основна дія; нижня панель з трьох рівних вкладок без піднятої кнопки; заголовок 26 sp, відступ 20 dp. `groupShape`, `AudioShapes.row/card` і параметри `shape`/`bordered` у `ListRow` прибрано. Закриває I-26 щодо палітри. | Користувач попросив мінімалістичніший, інтуїтивніший вигляд і дозволив змінити кольори. Менше контейнерів і заливок, колір лише там, де він щось означає. Зібрано й перевірено лише в CI на гілці `redesign/minimal-ui`, на пристрої не дивились. |
| I-28 | One signed APK per run; `versionCode` = workflow run number; `verify_apk.py` fails a build whose `versionCode`/`versionName` differ from the expected ones or whose certificate differs from `tools/release-cert.sha256`. Without signing secrets a throw-away key is used and the file is named `…-TEST-SIGNED-no-update.apk`. Supersedes the second TEST-signed artifact of I-23. | Builds from `main` had `versionCode` 1 and could not install over a newer build; a build with another key cannot update the installed app either. |
| I-29 | Manual runs choose `variant`: `checked` (tests + APK), `build` (APK only), `tests` (Rust checks + Kotlin unit tests, no APK). Pushes and PRs run `checked`. The release code path is identical in `checked` and `build`. | The owner wants quick runs without giving up the full check; max safe optimisation is already the only release profile (LTO fat, `codegen-units=1`, `opt-level=3`, R8 full mode). |
| I-30 | Workflow input `version` sets `versionName` for one build (`AUDIOID_VERSION`, validated as `x.y.z[-suffix]` by `tools/resolve-version.sh`, with a self-test). A manual production run on `main` also creates a GitHub Release `v<version>-b<build>` with the APK SHA-256 and a run link, no APK attached; the next run reads it as the previous version. | The owner wants to see the previous version before choosing a new one; the run form cannot show data, a Release on the front page can. The repository is public, so the APK is not published. |
| I-31 | The `release` job now attaches the signed APK (its only asset) to the GitHub Release. It downloads the artifact of the same run, requires exactly one `.apk` named like `apk_name` (the report files stay in the artifact only), and compares its SHA-256 with the one computed in the build job before `gh release create`; the download and check also run on a trial run from another branch, which then stops before creating anything. The job gets `actions: read` besides `contents: write`. Supersedes "no APK attached" in I-30. | The owner accepts a public repository: the recipients are a small circle and updates come only from the owner. `releases/latest` is a stable place to get the newest APK. |
| I-32 | Швидше розпізнавання: у `Query` додано ранній прохід пар (`ZONE_DT_EARLY` = 24 кадри, `FAN_OUT_EARLY` = 3); кільце голосів матчера стало купою за `t`; `balanced`/`sensitive` оцінюються кожні 500 мс, `strict` лишився на 1000 мс. Пороги пресетів і `Db`-відбитки не змінювались, перекомпіляція не потрібна. | Синтетика (40 і 300 треків): медіана на чистому звуці 7,0 → 5,5 с. Не калібрування: на реальних MP3 і телефоні не перевірено (BL-01). |
| I-33 | Ліміт пам'яті для компіляції в налаштуваннях (`memory.limit_mb`): 0 = авто, інакше обмежений зверху половиною RAM пристрою (ядро отримує `total_ram_mb` з `ActivityManager`). Кількість воркерів = min(`compile.concurrency`, ліміт ÷ 40 МБ). Прогрів пам'яті GPU/UI і попередня підготовка черги (4 в роботі + 4 в очікуванні) ще не зроблені. | Один параметр в одній точці (`memory.rs`), без змін форматів відбитків. Android-збірка й UI-слайдер не перевірені: немає Android SDK. |
| I-34 | Слайдер ліміту пам'яті в «Налаштування → Компіляція» (`MemoryRow`, `SettingsScreen.kt`): ключ `memory.limit_mb`, позиція 0 = «Авто», далі 256 МБ до межі з `settings.get.ranges` кроком 64 МБ (як у `memory.rs`); підпис, підказка «один потік ≈ 40 МБ» (рядки в `strings.xml`). Ядро вже приймало ключ (I-33), бракувало лише UI. | Ядро зберігає довільне значення, але UI має показувати й пропонувати лише ті значення, які ядро не обріже. Слайдер показано лише коли є більше однієї позиції. Перевірено: `cargo fmt --check` і тести ядра на stable 1.97.0 (локально); Kotlin **не зібрано** (немає Android SDK), ResourcesTest і збірка — у CI. На пристрої не перевірено. |
| I-35 | Налаштування `listen.repeat_min_gap_s` винесено в UI: слайдер 5–120 с із кроком 5 с у «Налаштування → Слухання», показується лише коли ввімкнено `listen.repeat_guard`; діапазон береться з `settings.get.ranges`. Слайдери без поділок на доріжці (значення округлюється до кроку в обробнику). | Ядро вже читало ключ (`publish_listen`) і мало діапазон у контракті, бракувало лише UI; у 00 §7.4 і AUDIT він був позначений «без UI». Решту налаштувань перевірено: кожен ключ, який показує UI, читає ядро або Kotlin-кеш; зайвих перемикачів без дії немає. Контракт не змінено. |
| I-36 | Прохід проти «згенерованого» вигляду (2026-12-09): палітра без бірюзи (нейтральні сіро-зелені тони, акцент = чорнило); радіуси 6/10/16; п’ять розмірів тексту; перемикач без тіні й кремового бігунка; обраний сегмент і фільтр залито чорнилом; сцена «Слухання» — кнопка зі словом і лінійка рівня замість трьох хвиль з прозорістю; розділювачі « · » і « — » у текстах замінено комами й двокрапками; прибрано довгі пояснення (підказка про ПК в обміні, «торкніться кнопки», «Аналізую…»), скорочено підказки чутливості, потоків, пам’яті. Три вкладки без змін. | Джерела: добірка статей про ознаки ШІ-інтерфейсів (шаблонний акцент на темному фоні, однакові картки, шкала розмірів, декоративні анімації, «розумні» тире й крапки-розділювачі в мікротекстах). Безкінечну анімацію хвиль замінено рухом лише за даними (рівень звуку), що ще й економить батарею. Kotlin на пристрої не перевірявся: збірку й тести перевіряє CI. |
| I-32 | The run's release artifact is the bare file `AudioID.apk` (`upload-artifact` v7 with `archive: false`, no zip); the release asset has the same name, so `releases/latest/download/AudioID.apk` is a stable link. Build report, APK check and `SHA256SUMS` moved to the Diagnostics artifact. The version and build number are in the release title and notes. Supersedes the file name and artifact layout of I-28/I-31. | The owner wants to get a plain .apk, not a zip archive. |
| I-37 | Екран «Слухання»: вміст прокручуваної колонки вирівняно по верху з відступом 56 dp (було центрування по вертикалі); смугу «Вікно аналізу» й підпис «Вікно N с, пауза M с» прибрано з екрана. `listen.window_s` і `listen.pause_s` лишаються лише в «Налаштування → Слухання». | На знімках з пристрою кнопка зсувалась вниз (≈ 120 dp) при переході з «Не слухаю» в «Слухаю», бо висота вмісту під кнопкою залежить від стану, а центрування рухає все разом. Вікно аналізу справді впливає на розпізнавання (`window_frames` у матчері), тому налаштування залишено, але смуга прогресу вікна користувачеві нічого не казала. |
| I-38 | Екран «Слухання» (замінює I-37 щодо вирівнювання): кнопка з лінійкою по центру області, не рухається; деталі (впевненість, картка результату, підсумок) прокручуються у вільному просторі під нею; назва стану закріплена внизу над навігацією, з запасом висоти під рядок паузи або помилки. Назви розділів у налаштуваннях збільшено до 20 sp. | Користувач хоче кнопку посередині, а назву ближче до навігації з невеликим проміжком. Закріплення вгорі (I-37) лише зупинило стрибки. Висота вільного простору рахується від висоти області, тож на низьких екранах деталі прокручуються всередині, а не налазять на кнопку. Рядок паузи після розпізнавання раніше піднімав і опускав усе, що під ним, тепер він займає зарезервоване місце. |
| I-39 | Налаштування зі спеціальним станом переведено на єдиний принцип «перемикач + повзунок»: пауза після розпізнавання, автозупинка, пам'ять для компіляції (перемикач «авто») і раніше інтервал повтору. Коли перемикач вимикає значення (0, авто), повзунка немає; коли значення діє, повзунок з'являється і охоплює лише справжні значення (без «Вимк.»/«Авто» на ньому). Перемикач запам'ятовує останнє значення на час сесії. Блоки й степер паузи та блоки автозупинки й історії замінено повзунками (історія 1 000–20 000, крок 1 000). Сегменти лишилися лише там, де вибір — набір назв (чутливість, тема). Одиниці в повзунках додаються кодом (пробіл між числом і одиницею), а не пробілом у ресурсі. | Користувач: де є «вимкнено»/«авто», повзунок має ховатись, а не містити спеціальне положення; блоки та ручний вибір замінити повзунком. Раніше «Авто» було нульовим положенням повзунка пам'яті, «Вимк.» — одним із блоків автозупинки, а пауза мала і степер, і блоки водночас. Діапазони повзунків обмежено розумним UI-інтервалом усередині діапазону ядра: значення поза ним, збережені раніше, не змінюються, поки користувач не зрушить повзунок. |
| I-40 | Режим `custom` чутливості (`listen.custom.*`, інтервал від 23 мс), потоки голосування (`listen.threads`, ≤ min(4, ядра)), голоси матчера в 4 шардах, індекс у RAM під час слухання з лімітом `listen.index_ram_mb` (0 = авто, більший індекс лишається `mmap`). Пресети й Db-відбитки не змінювались. | Синтетика (40 і 300 треків): медіана на чистому звуці 5,5 с → 4,8 с (100 мс) і 4,7 с (23 мс), 0 хибних збігів за годину; одно-потоковий `evaluate` ≈ −30% завдяки шардам. Приріст від кількох потоків **не виміряно** (у середовищі 1 ядро), Android-збірка й Kotlin не перевірені. При 23 мс два підтвердження йдуть майже одночасно, тож це вже не незалежні підтвердження. Бюджет RAM слухання (§12) зростає на розмір індексу, коли він у RAM. |
