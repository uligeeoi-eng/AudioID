# AudioID — Android-застосунок + Rust-ядро (один проєкт)

Локальне розпізнавання MP3 з бібліотеки користувача через мікрофон. Це **злиття двох архівів**:

| Було | Тепер |
|------|-------|
| `audioid-merged.zip` — Kotlin-оболонка (03) + Compose-UI (01) | `android/` |
| `audioid-rust-core.zip` — Rust-ядро (02) | `rust/` |
| специфікації `00_COMMON.md`, `01…`, `02…`, `03…` | `docs/plan/` |

> **Стан на 2026-12-08.** Проєкт збирається в GitHub Actions: Rust-перевірки, unit-тести й Lint проходять,
> release APK (лише `arm64-v8a`) зібрано й перевірено. **На пристрої застосунок ще не запускався.** Перелік відкритого: `docs/BACKLOG.md`.

## Збірка в GitHub Actions

Workflow `.github/workflows/android.yml`. Push і pull request запускають варіант `checked`. Вручну:
Actions → **Android ARM64** → **Run workflow** → оберіть `variant` і, за потреби, `version`.

| `variant` | Що робить |
|---|---|
| `checked` | Rust-перевірки, тести Kotlin, Lint, збірка й перевірка APK (повна перевірка) |
| `build` | лише збірка й перевірка APK, без тестів |
| `tests` | Rust-перевірки й тести Kotlin; APK не збирається |

Код у `checked` і `build` однаковий, з тими самими оптимізаціями (Rust: LTO fat, `codegen-units=1`, `opt-level=3`; R8 і shrinkResources),
тому APK мають однаковий розмір. Різниця лише в тому, що `build` пропускає тести.

### Версія й оновлення

- **Версія** застосунку (`versionName`) — поле `version` у формі запуску, формат `x.y.z` (можна `0.3.0-rc.1`).
  Порожнє поле лишає версію з `appVersionName` у `android/app/build.gradle.kts`.
- **Попередню версію** видно в розділі **Releases** на головній сторінці репозиторію, у підсумку запуску
  («було … → стало …») і в списку запусків Actions, де в назві ручного запуску є варіант і введена версія.
- **Оновлення поверх старої збірки** працює, якщо APK має більший `versionCode` і той самий підпис. `versionCode` дорівнює
  номеру запуску й зростає сам. Збірка падає, якщо `versionCode` інший або сертифікат не збігається з `tools/release-cert.sha256`.
  Нижчу збірку поверх вищої Android не ставить: застосунок треба видалити (дані зникнуть).
- **Release** створюється лише для ручного запуску на `main` зі справжнім ключем (`checked` або `build`). Там версія, номер збірки,
  попередня збірка, SHA-256, посилання на запуск і сам підписаний APK (єдиний файл, доданий до Assets). Актуальний реліз завжди тут:
  `https://github.com/uligeeoi-eng/AudioID/releases/latest`, звідти й ставиться оновлення. Репозиторій публічний, тож APK бачить
  кожен, хто знає посилання: це свідомий вибір власника (вузьке коло отримувачів). Файл перед додаванням звіряється за SHA-256
  із зібраним у цьому запуску.

### Що на сторінці запуску

| Artifact | Що всередині |
|---|---|
| `AudioID.apk` | сам підписаний APK, без zip (так само називається файл у релізі) |
| `AudioID-Android-ARM64-Diagnostics` | звіт збірки, перевірка APK, SHA256SUMS (з версією в імені файлу), unstripped `.so`, R8 mapping, логи, звіти тестів і Lint |

Підпис — секрети Settings → Secrets and variables → Actions: `AUDIOID_KEYSTORE_BASE64` (файл ключа в base64),
`AUDIOID_KEYSTORE_PASSWORD`, `AUDIOID_KEY_ALIAS`, `AUDIOID_KEY_PASSWORD`. Без них CI підписує одноразовим ключем, а файл
називається `…-TEST-SIGNED-no-update.apk`: такий APK не оновлює попередній.
Локально: `AUDIOID_VERSION=0.2.0 GITHUB_RUN_NUMBER=100 ./gradlew :app:assembleRelease` у `android/` (без `GITHUB_RUN_NUMBER` `versionCode` = 1).

## Структура

```
audioid/
├─ README.md                  цей файл
├─ .gitignore
├─ android/                   Gradle-проєкт (пакет com.audioid.app): оболонка, сервіси, SAF, сповіщення + Compose-UI
│  ├─ app/                    build.gradle.kts запускає cargo-ndk (завдання buildRust → ../rust)
│  └─ README_SHELL.md         інтеграційні точки оболонки (JNI-таблиця, команди, стан за 03 §15)
├─ rust/                      Cargo-workspace: audioid-core (уся логіка), audioid-jni (→ libaudioid_jni.so), audioid-cli, tools/audit
│  ├─ Cargo.lock              зафіксовані версії залежностей (I-12)
│  └─ README.md               опис ядра, швидкий старт, JNI-контракт
├─ docs/
│  ├─ plan/                   00_COMMON, 01_KOTLIN_UI, 02_RUST_CORE, 03_KOTLIN_ANDROID (специфікації)
│  ├─ contract-fixtures/      44 спільні JSON-фікстури (підключені до unit-тестів Kotlin)
│  ├─ DECISIONS_LOG.md        Ч.1 Rust (R-xx) · Ч.2 Android/UI (D-Sxx, D-Mxx) · Ч.3 інтеграція (I-xx)
│  ├─ BACKLOG.md              що лишилось: Rust · Android · спільне
│  ├─ CHANGELOG_CONTRACTS.md  змін контракту немає
│  ├─ AUDIT.md                що перевірено в Rust-ядрі й що ні
│  └─ UI_*.md                 документація UI
└─ tools/check-elf-alignment.sh   перевірка 16 KB-вирівнювання .so (завдання checkElfAlignment)
```

Каталоги `android/`, `rust/`, `docs/`, `tools/` мають лишатися сусідами: Gradle шукає `../rust`, `tools/…` і
`docs/contract-fixtures` саме так (DECISIONS_LOG I-03).

## Що змінено під час злиття (деталі — `docs/DECISIONS_LOG.md`, Ч.3)

**Помилки на стику двох частин**
1. **Ім'я бібліотеки.** Rust збирав `libaudioid.so`, а застосунок вантажить `audioid_jni`. Тепер `libaudioid_jni.so` (I-01).
   Без цього застосунок не стартував би (`UnsatisfiedLinkError`).
2. **Власність файлових дескрипторів.** Rust для `backup/pack/logs *_to_fd / *_from_fd` робить `dup` і оригінал не закриває;
   Kotlin вважав, що закриє Rust, — дескриптор витікав (а для деяких провайдерів документ не завершувався до закриття).
   Тепер `BackupCoordinator` сам закриває fd після виклику, також при помилці (I-02). `HostCallbacks.openFd` лишився навпаки: fd віддається Rust.

**Помилки всередині частин, знайдені перевіркою**
3. Rust: 2 помилки компіляції (`log` без feature `std`; `Db::tx(history::clear)`) — I-09.
4. Rust: 3 помилки поведінки, знайдені тестами ядра (порожній файл в `mmap`; повний диск позначав трек `failed` замість повернення в чергу;
   подія `library.changed` після відновлення з бекапу застрягала в коалесері) — I-10.
5. Android: у `src/debug/AndroidManifest.xml` коментар містив `--es`, а `--` в XML-коментарі заборонене — **жодна debug-збірка не склалась би** (I-11).
6. Додано `rust/Cargo.lock`, `.gitignore`; документи `DECISIONS_LOG.md` і `BACKLOG.md` злито (оригінали збережено + розділ інтеграції).

**З'єднання з UI (перевірено окремо)**
7. `app.snapshot.settings` у Rust віддавав лише значення, а UI бере діапазони й дефолти налаштувань тільки зі snapshot — тепер там повний
   `{values, defaults, ranges}` (I-13). `settings.get.ranges` тепер лише `{min, max}` для цілих налаштувань, як у контракті (I-15).
8. Новий тест `api::fixtures_tests` звіряє форму 29 реальних відповідей ядра зі спільними фікстурами `docs/contract-fixtures` — усі збігаються (I-15).
9. Клавіатура й краї екрана в UI: під edge-to-edge вікно не зменшується для клавіатури, а `imePadding()` (вимога 01 §3) ніде не було —
   пошук і низ списку закривались клавіатурою. `MainScaffold` тепер піднімає вміст і ховає нижню панель, поки клавіатура відкрита; екран помилки
   старту враховує системні панелі й прокручується; колір вікна до першого кадру дорівнює токенам UI (I-17). **На пристрої не бачено.**

**DSP і якість коду Rust**
10. Падаючий DSP-тест розібрано: різниця лише у верхніх бінах, де працює поріг `1e-10` у логарифмі; алгоритм не змінювався, тест тепер вимагає
    інваріантності нижче верхніх 8 бінів і обмежує верхні (I-14). `clippy -D warnings` і `cargo fmt` — чисті (I-16); весь Rust відформатовано стандартним стилем.

Решта коду обох частин не змінювалась.

## Перевірки на момент злиття (2026-12-07, до CI)

Пункти про компіляцію Kotlin, `cargo ndk`, 16 KB, R8, APK і `cargo deny` з того часу закриті в CI; решта актуальна.

| Що | Результат |
|----|-----------|
| Rust: `cargo check --workspace --all-targets` (хост, 1.85.1) | ок, без попереджень |
| Rust: `cargo test --workspace` | ядро **205/205**, JNI 3/3, CLI 6/6 |
| Rust: `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check` | чисто |
| Rust: форма 29 відповідей ядра ↔ `docs/contract-fixtures` | збігається (тест `api::fixtures_tests`) |
| Rust: синтетична оцінка (`audioid-cli eval`, 20 синтетичних треків) | чисті записи 100 %, 0 хибних збігів на 0.11 год негативів; **це не калібрування** (I-18) |
| Rust: `cargo check --target aarch64-linux-android -p audioid-jni` (C-компілятор для sqlite підмінено заглушкою) | ок — перевірено й Android-специфічний код (`android_logger`) |
| Rust: дев-збірка `libaudioid_jni.so` | збирається, `JNI_OnLoad` експортується |
| Rust: скрипти аудиту (`rust/tools/audit`) на новому дереві | ок; SQL 106/106 |
| JNI-контракт: 5 native-методів, дескриптори, `HostCallbacks`, клас `com/audioid/app/nativebridge/NativeCore` | збігається з Kotlin (читанням) |
| Ключі `nInit` (Kotlin `initConfig`) ↔ `EngineConfig` Rust (`deny_unknown_fields`) | збігаються |
| 39 команд `api::COMMANDS` ↔ маршрутизація Kotlin | усі досяжні, зайвих імен немає |
| Kotlin: усі 12 XML-файлів well-formed | так, після виправлення debug-маніфесту |
| Kotlin: 360 різних посилань `R.*` і `@…/` у маніфестах ↔ ресурси | усі визначені |
| Kotlin: класи з `AndroidManifest.xml` (Activity, 2 сервіси, Application) | усі існують |
| Kotlin: 601 імпорт `com.audioid.app.*` ↔ оголошення в проєкті | усі розв'язуються (крім згенерованих `R`, `BuildConfig`) |
| Gradle: аліаси `libs.*` і плагінів ↔ `libs.versions.toml` | усі є |
| Шляхи Gradle (`../rust`, `tools/`, `docs/contract-fixtures`) у новому дереві | вірні |

**Не перевірено (потрібні інструменти, яких не було):**
- компіляція й unit-тести Kotlin (потрібні Android SDK + доступ до Maven) — структурні перевірки вище не замінюють компілятор;
- збірка `.so` під Android через `cargo ndk` (потрібен NDK), перевірка 16 KB-вирівнювання, R8 для release;
- APK, запуск на пристрої, сервіси, мікрофон, SAF;
- фікстури, яким потрібен підготовлений сценарій, а також події та `diag.info` — звірка форм зроблена лише для відповідей без сценарію (I-B02);
- реальне калібрування порогів (BL-01) — потрібен корпус справжніх MP3; синтетика цього не замінює;
- вигляд UI на пристрої (клавіатура, вирізи, великі шрифти) — виправлення з п. 9 зроблено за кодом;
- `cargo deny`.

## Локальна збірка

Потрібно: Rust (версія в `rust/rust-toolchain.toml`), `cargo-ndk` 4.1.2, Android SDK 36, NDK 28.2.13676358, JDK 17.

```bash
cd rust && cargo test --workspace
cd ../android
./gradlew :app:testDebugUnitTest -PskipRust
./gradlew :app:assembleRelease        # buildRust викликається автоматично
```

На пристрої спершу дивіться logcat з тегом `AudioID`: `UnsatisfiedLinkError` або результат `nInit` ≠ 0.
