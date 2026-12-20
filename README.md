# AudioID

Android-застосунок, що розпізнає через мікрофон пісні з власної MP3-бібліотеки користувача. Працює повністю офлайн:
дозволу на інтернет у нього немає. Ядро написане на Rust, оболонка та інтерфейс — на Kotlin і Jetpack Compose.

> **Остання стабільна версія — 1.0.4**, перевірена на телефонах. **1.0.5** — нова збірка зі швидшими режимами «Строго» і «Збалансовано»:
> її перевірено в CI і на синтетичних даних, на телефонах ще ні. Що змінилось: [docs/CHANGELOG.md](docs/CHANGELOG.md).

## Можливості

- Додавання MP3 файлами або папками, окремі бібліотеки (колекції), пошук дублікатів.
- Черга компіляції відбитків із лімітом пам'яті.
- Розпізнавання з мікрофона, історія, сповіщення з назвою файлу.
- Чутливість: «Строго», «Збалансовано», «Чутливо» або «Власний».
- Резервна копія та обмін бібліотеками пакетами.

## Встановлення

Потрібен Android 9 або новіший, процесор ARM64 (`arm64-v8a`).
Завантажте `AudioID.apk` з [останнього релізу](https://github.com/uligeeoi-eng/AudioID/releases/latest) і встановіть.
Нова збірка ставиться поверх попередньої, дані зберігаються.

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
├─ android/                   Gradle-проєкт (пакет com.audioid.app): оболонка, сервіси, SAF, сповіщення, Compose-UI
│  ├─ app/                    build.gradle.kts запускає cargo-ndk (завдання buildRust → ../rust)
│  └─ README_SHELL.md         інтеграційні точки оболонки
├─ rust/                      Cargo-workspace: audioid-core (логіка), audioid-jni (→ libaudioid_jni.so), audioid-cli, tools/audit
├─ docs/
│  ├─ plan/                   специфікації 00–03
│  ├─ contract-fixtures/      спільні JSON-фікстури контракту
│  ├─ DECISIONS_LOG.md        журнал рішень
│  ├─ BACKLOG.md              можливі наступні покращення
│  ├─ AUDIT.md                простежуваність 02 → код
│  └─ UI_*.md                 документація UI
└─ tools/                     скрипти CI (версія, перевірка APK і 16 KB-вирівнювання)
```

Каталоги `android/`, `rust/`, `docs/`, `tools/` мають лишатися сусідами: Gradle шукає `../rust`, `tools/…` і
`docs/contract-fixtures` саме так (DECISIONS_LOG I-03).

## Локальна збірка

Потрібно: Rust (версія в `rust/rust-toolchain.toml`), `cargo-ndk` 4.1.2, Android SDK 36, NDK 28.2.13676358, JDK 17.

```bash
cd rust && cargo test --workspace
cd ../android
./gradlew :app:testDebugUnitTest :app:testReleaseUnitTest -PskipRust   # release: тести без FakeCoreApi
./gradlew :app:assembleRelease        # buildRust викликається автоматично
```

Для діагностики на пристрої — logcat з тегом `AudioID`.
