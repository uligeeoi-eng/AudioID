# AudioID — Rust-ядро (за 00_COMMON.md і 02_RUST_CORE.md)

> **Оновлення 2026-12-07 (злиття з Android-частиною).** Нижче — стан на момент написання. Після цього ядро вперше скомпільовано
> (Rust 1.85.1, x86_64 Linux; JNI-крейт також `cargo check --target aarch64-linux-android`): виправлено 2 помилки компіляції
> і 3 помилки поведінки, усі тести проходять (ядро 205, JNI 3, CLI 6).
> Деталі — `../docs/DECISIONS_LOG.md` (I-09, I-10). `clippy -D warnings` і `cargo fmt` чисті; `.so` через NDK не збирався.

> Схема нижче — з оригінального Rust-архіву (до злиття). Актуальна структура всього проєкту — у `../README.md`;
> специфікації тепер у `../docs/plan/`.

## Склад архіву

```
audioid/
├─ README.md                      цей файл
├─ docs/
│  ├─ AUDIT.md                    результати перевірок + простежуваність 02 → код
│  ├─ DECISIONS_LOG.md            R-01…R-20: рішення й відхилення від 02
│  ├─ BACKLOG.md                  що лишилось (BL-01…BL-08)
│  └─ plan/                       копії 00_COMMON.md і 02_RUST_CORE.md (для скриптів аудиту)
└─ rust/                          Cargo-workspace
   ├─ Cargo.toml  rust-toolchain.toml  clippy.toml  deny.toml  .cargo/config.toml
   ├─ crates/audioid-core/        уся логіка (бібліотека, збирається й тестується на десктопі)
   │  └─ src/
   │     dsp/ fp/ decode.rs       відбитки: ресемпл → STFT → піки → хеші → блоб, декод MP3
   │     index/ matcher/          індекс (пам'ять/файл/mmap), матчер, repeat-guard
   │     engine/                  Engine, двигун слухання, компіляція/черга, менеджер індексу
   │     db/ settings.rs          SQLite (схема 00 §7.2), налаштування, колекції, історія
   │     library.rs               імпорт, джерела, видалення, акустичні дублікати
   │     pack.rs backup.rs        .aipack та .aidb
   │     api/                     JSON-диспетчер: 39 команд (00 §8.3/8.3a)
   │     events.rs host/ ctx.rs logging.rs names.rs util.rs synth.rs params.rs error.rs
   ├─ crates/audioid-jni/         JNI-міст → libaudioid_jni.so (5 native-методів + HostCallbacks)
   └─ tools/
      ├─ audioid-cli/             калібрування й тести: synth-corpus, compile, eval, eval-fp, bench, pack…
      └─ audit/                   скрипти перевірки проти планів (без компілятора)
```

## Швидкий старт

```bash
cd rust
cargo build --workspace
cargo test  --workspace                   # ~210 тестів; профіль dev має opt-level 2 (DSP-тести важкі)
cargo clippy --workspace --all-targets -- -D warnings
cargo deny check                          # ліцензії + заборона мережевих крейтів

# Stage 1: калібрування на синтетиці (замініть на реальні MP3 — BL-01)
cargo run -p audioid-cli --release -- synth-corpus --out /tmp/corpus --tracks 30
cargo run -p audioid-cli --release -- compile      --lib /tmp/lib /tmp/corpus
cargo run -p audioid-cli --release -- eval         --lib /tmp/lib --report /tmp/eval.json
cargo run -p audioid-cli --release -- bench        --lib /tmp/lib

# Android (потрібен NDK і cargo-ndk)
cargo ndk --platform 28 -t arm64-v8a build --release -p audioid-jni
#   інший пакет Kotlin:  AUDIOID_NATIVE_CLASS=org/acme/app/nativebridge/NativeCore  cargo ndk ...
#   (HostCallbacks береться з того ж пакета, або AUDIOID_HOST_CLASS=…)
# символи для ndk-stack: Gradle (buildRust) лишає unstripped .so у target/aarch64-linux-android/release/ (I-22)
```

## Контракт для інших частин проєкту (що Kotlin має знати)

**Вхід у Rust — лише 5 native-методів** класу `NativeCore` (реєструються в `JNI_OnLoad`):

| Метод | Підпис | Примітка |
|-------|--------|----------|
| `nInit` | `(String configJson, HostCallbacks host): Int` | `0` = ok; `1` поганий JSON, `2` JNI, `3` помилка ініціалізації |
| `nCall` | `(String requestJson): String` | завжди повертає валідний конверт `{v,id,ok,data\|error}` |
| `nPush` | `(ShortArray pcm, Int len, Long monoMs): Int` | 44.1 кГц mono; повертає директиву 0 нічого · 1 вимкнути мік · 2 увімкнути · 3 зупинити |
| `nTick` | `(Long monoMs): Int` | щонайменше кожні 500 мс (також під час паузи мікрофона) |
| `nShutdown` | `()` | |

`configJson`: `{"data_dir","app_version","abi","api_level","low_ram","log_level","debug"}`.
`HostCallbacks`: `openFd(uri: String): Int` (≥0 fd; −1 нема файлу; −2 нема доступу; −3 I/O) та `onEvent(json: String)`.

**Власність fd (R-09, підтвердити у 03):** `openFd` віддає дескриптор Rust-у (`detachFd()`); команди
`*_to_fd` / `*_from_fd` Rust дублює, тож Kotlin закриває свій сам.

**Команди Rust** — рівно ті, що 00 позначає `R`, `K+R`, `K→R→K` і внутрішні з 8.3a (перелік: `api::COMMANDS`).
Решта (`app.hello`, `library.pick`, `library.scan_sources`, `backup.export/import`, `pack.export/import`, `perm.*`, …)
виконує Kotlin; Rust на них відповідає `E_UNKNOWN_CMD`. `library.remove` і `collection.delete` повертають
`released_uris`/`staged_paths` для оболонки, яка прибирає їх перед відповіддю UI.

**Події** йдуть через `onEvent` з монотонним `seq` (надійні) або `seq: 0` (останній стан). Ніщо не стартує саме після
перезапуску; `app.snapshot.flags.interrupted_queue/interrupted_listen` кажуть UI запропонувати «продовжити».

## Чого тут немає за задумом

Kotlin-частина (03), HTML/UI (01), реальна калібровка (потрібна музика), бінарні `.so`.
