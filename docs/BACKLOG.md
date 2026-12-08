# BACKLOG — AudioID (merged)

Parts 1 and 2 are the original files (Rust core / Android shell) with the changes noted in the rows; Part 3 is new (joint items).

## Part 1 — Rust core (file 02)

Нічого з цього не прихований TODO у коді (у `.rs` немає `TODO/FIXME`). Кожен пункт має номер.

| № | Що | Хто / коли | Примітка |
|---|----|------------|----------|
| BL-01 | **Калібрування й заморозка параметрів** (Stage 1 exit): `eval` по сітці деградацій, `eval-fp` на негативах, підбір `PEAK_FLOOR_DB`, порогів пресетів, `FAN_OUT_*` | розробник з реальним корпусом | без цього цифри метрик 00 §14 невідомі; `ALGO_VERSION` не заморожено | Синтетичний прогін (не калібрування): I-18 — 0 хибних збігів, але шумові умови на синтетиці слабкі; на реальних MP3 цифри невідомі.
| BL-02 | **Оновлення 2026-12-08:** CI є (`.github/workflows/android.yml`), лише `arm64-v8a` (I-19). Не зроблено: бюджети розміру `.so`. Було: CI: `cargo fmt --check`, `clippy -D warnings`, `cargo deny`, `cargo test`, `cargo ndk` для 3 ABI, перевірка бюджетів розміру `.so`, архів `release-symbols` | DevOps | `Cargo.lock` є (I-12); **`fmt` і `clippy -D warnings` проходять** (I-16); `cargo deny` не запускався; `cargo ndk` потребує NDK |
| BL-03 | ~~Перша збірка~~ — **зроблено 2026-12-07** (хост x86_64 + type-check `aarch64-linux-android`; I-09, I-10). Усі тести проходять (core 205, JNI 3, CLI 6). Лишилось: збірка справжнього `.so` через `cargo ndk` (потрібен NDK) | — | див. DECISIONS_LOG I-09/I-10/I-14 |
| BL-04 | Golden-тести на реальних MP3 (≥ 98 % збігу хешів між ABI), мутаційні тести пошкодженого MP3, fuzz імпорту zip (`cargo-fuzz`) | після BL-03 | потрібен MP3-корпус; у збірці немає кодувальника |
| BL-05 | Спільні JSON-фікстури контракту (`docs/contract-fixtures`) для Kotlin і Rust | Stage 0 / 03 | фікстури (44 файли) тепер у цьому дереві; **Rust-тест, що віддає їх і порівнює з відповідями ядра, ще не написано**; у Rust є перевірки *форм* відповідей (`api::tests::response_shapes_match_the_types_of_00`) |
| BL-06 | Пристроєві вимірювання: p95 `push` ≤ 20 мс, RSS, 8-годинне слухання, термальна поведінка | пристрій | `audioid-cli bench` дає базові цифри на десктопі |
| BL-07 | ~~Підтвердити з 03: власність `fd` (R-09), клас `HostCallbacks` і пакет `NativeCore`, що `kind` URI в `openFd` не передається~~ — **закрито при інтеграції 2026-12-07** (I-01…I-04): Kotlin закриває власний fd для `*_to_fd`/`*_from_fd`; пакет і дескриптори збігаються; `kind` Kotlin відрізняє за префіксом `/` | Kotlin-виконавець | перевірено читанням коду, не запуском |
| BL-08 | `criterion`-бенчмарки (є простий `bench` у CLI) | опційно | |

## Part 2 — Android shell and UI (files 03, 01)

| ID | Item | Why open |
|----|------|----------|
| B-001 | **Оновлення 2026-12-08:** **зроблено** — проєкт компілюється, unit-тести й Lint проходять у CI (I-24). Було: **Compile & lint the project.** Written without Android SDK / Maven access; only a Kotlin syntax parse and a manual API review were possible. | Sandbox limitation. Run `./gradlew :app:testDebugUnitTest -PskipRust` first. |
| B-002 | **Оновлення 2026-12-08:** **зроблено** — wrapper у репозиторії. Було: Generate `gradle/wrapper/gradle-wrapper.jar` + `gradlew` scripts (`gradle wrapper --gradle-version 8.14.2`). | Binary, not produced here. |
| B-003 | Run the shell side of the contract tests on `docs/contract-fixtures/*.json` (00 §14, L2): feed the fixtures through `CoreApiImpl`/`CommandRouter` with a fake `CoreInvoker`. | Fixtures arrived with the UI module and are wired into test resources; the UI-side `ContractFixturesTest` exists, the shell-side one is not written yet. |
| B-004 | Instrumented tests of 03 §14: real `NativeCore` (`app.hello`, `app.snapshot`, events), services (`ListenService` type `microphone`, `ACTION_STOP`, `CompileService.onTimeout` simulation), SAF `DocumentsProvider` fixtures (20 files, folder, grant limits 96/480 → staging, removal → release), `pack.export → pack.import`, end-to-end `FilePcmSource → listen.match → notification`, process death, `GrantPermissionRule`. | Need the Rust `.so` and a device. Only `RecognitionNotificationInstrumentedTest` exists. |
| B-005 | Manual matrix 03 §12 (≥ 3 devices incl. Samsung/Pixel + Xiaomi), 8 h soak, battery measurement, 1000-file queue ×3, run with `-Xcheck:jni`. | L4, needs hardware. |
| B-007 | Палітра з макета (теплі фони, бурштиновий акцент, `warn` = `accent`) близька до «типових» наборів і не розрізняє попередження та основну дію. Вирішити з користувачем: окремий колір для `warn` або інший акцент. | Візуальна перевірка на пристрої. | Відкрито, I-26. |
| B-006 | ~~Replace the `ui/` placeholder~~ — done (D-S02, merged). Still open: align `shell_colors.xml` (`audioid_window_background`) with the UI background tokens in `ui/theme/Color.kt` so there is no colour flash before Compose draws. | Visual check on a device. | **Update 2026-12-07:** `audioid_window_background` now equals the UI tokens (I-17); keyboard/insets handling added to `AudioIdRoot` (I-17), unverified on a device. **Update 2026-12-08:** кольори фонів оновлені з макета (I-25), `audioid_window_background` перевірено на відповідність новим `bg`-токенам.
| B-007 | Validate the `W_BATTERY_OPT` heuristic (03 §12) on real OEM devices. | Cannot be judged without devices. |
| B-008 | **Оновлення 2026-12-08:** Конфігурація підпису, R8 keep-rules, 16 KB і архів символів перевіряються в CI. Лишилось: справжній release-ключ (I-23). Було: Release signing config and R8 verification of JNI keep rules on a real release build (`checkElfAlignment`, unstripped `.so` archiving). | Stage 7. |
| B-009 | Release a persisted tree grant when its last track is removed (only `released_uris` from Rust are handled today). | Needs a Rust answer on tree grants (see Q4). |

## Part 3 — Joint items

| ID | Item | Why open |
|----|------|----------|
| I-B01 | **Оновлення 2026-12-08:** **збірка зроблена** в CI; запуску на пристрої ще не було. Було: **First end-to-end build of the joined project**: `cd rust && cargo test --workspace` (works on a host), then `cd ../android && gradle wrapper --gradle-version 8.14.2 && ./gradlew :app:assembleDebug`. The Kotlin side has never been compiled (B-001) — expect compile errors there. | Needs NDK + cargo-ndk + Android SDK + Maven access, none available where the join was made. |
| I-B02 | ~~Contract test of the real Rust answers against `docs/contract-fixtures`~~ — **done for 29 stateless replies** (I-15). Open: the fixture cases that need a prepared scenario (`scenario`), `diag.info`, `app.hello`, events. | Partly done. |
| I-B03 | Instrumented smoke test of the joined app on a device: `app.hello` → `app.snapshot` → import 1 file → compile → listen (B-004). First thing to check after the build: logcat tag `AudioID` for `UnsatisfiedLinkError` / `nInit` result ≠ 0. | Needs hardware. |
| I-B04 | ~~`loudness_does_not_change_whitened_values`~~ — resolved without touching the DSP (I-14). | Closed. |
| I-B05 | **Оновлення 2026-12-08:** **зроблено** (I-20). Було: `cargo deny check` (licences, advisories); `clippy`/`fmt` are clean (I-16). | Not run. |
| I-B06 | UI-тести в `src/test` імпортують `FakeCoreApi` з `src/debug`, тому release-варіант unit-тестів (а отже й `./gradlew check`) не компілюється. CI запускає `testDebugUnitTest`. | Перенести ці тести в `src/testDebug`. |
