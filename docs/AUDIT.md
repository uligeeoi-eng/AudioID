# AUDIT — що перевірено і що ні

> **Оновлення 2026-12-07 (злиття з Android-частиною).** Нижче — стан на момент написання. Після цього ядро вперше скомпільовано
> (Rust 1.85.1, x86_64 Linux; JNI-крейт також `cargo check --target aarch64-linux-android`): виправлено 2 помилки компіляції
> і 3 помилки поведінки, усі тести проходять (ядро 205, JNI 3, CLI 6).
> Деталі — `docs/DECISIONS_LOG.md` (I-09, I-10). `clippy -D warnings` і `cargo fmt` чисті; `.so` через NDK не збирався.

Стан: **код написано повністю за 00 та 02, але жодного разу не компілювався і не запускався** (у середовищі,
де його писали, немає Rust-тулчейна й мережі). Нижче — що вдалося перевірити механічно, і чесний перелік того,
що лишається перевірити вам.

Обсяг: 61 файлів `.rs`, 13813 рядків, 213 `#[test]`, 1 property-тест (`proptest`).

## 1. Відповідність контракту 00 (скрипт `tools/audit/plan_audit.py`)

```
table separators at lines: [361, 408, 424, 447, 539, 552, 568, 588, 595, 637, 660, 705]
user-facing command rows: 41; internal (8.3a): 9; events: 17

== A. user-facing commands (owner column) vs Rust router
  Rust-implemented (R, K+R, K→R→K): 27
    OK      app.snapshot
    OK      settings.get
    OK      settings.set
    OK      library.import
    OK      library.list
    OK      library.get
    OK      library.stats
    OK      library.remove
    OK      library.scan_duplicates
    OK      collection.list
    OK      collection.create
    OK      collection.rename
    OK      collection.delete
    OK      collection.add_tracks
    OK      collection.remove_tracks
    OK      queue.add
    OK      queue.pause
    OK      queue.cancel
    OK      queue.remove
    OK      queue.retry_failed
    OK      queue.state
    OK      listen.state
    OK      index.rebuild
    OK      history.list
    OK      history.delete
    OK      history.clear
    OK      diag.info
  K→R (shell orchestrates; Rust side is either the same name or an 8.3a command): 11
    library.pick: handled by shell via internal commands (see below)
    library.scan_sources: handled by shell via internal commands (see below)
    same-name Rust handler present: queue.start
    same-name Rust handler present: queue.resume
    same-name Rust handler present: listen.start
    same-name Rust handler present: listen.stop
    backup.export: handled by shell via internal commands (see below)
    backup.import: handled by shell via internal commands (see below)
    pack.export: handled by shell via internal commands (see below)
    pack.import: handled by shell via internal commands (see below)
    diag.export_logs: handled by shell via internal commands (see below)
  shell-only (K): ['app.hello', 'app.open_system_settings', 'perm.request']

== B. internal commands 8.3a (Rust must implement ALL)
    OK      library.import
    OK      library.list_sources
    OK      library.apply_source_scan
    OK      backup.export_to_fd
    OK      backup.import_from_fd
    OK      pack.export_to_fd
    OK      pack.import_from_fd
    OK      logs.export_to_fd
    OK      listen.host_warning

== C. events 00 §8.4 emitted by Rust code
    OK      library.changed
    OK      import.progress
    OK      pack.progress
    OK      queue.state
    OK      queue.progress
    OK      queue.item
    OK      queue.finished
    OK      index.progress
    OK      listen.state
    OK      listen.level
    OK      listen.match
    OK      history.changed
    OK      collection.changed
    OK      settings.changed
    OK      system.warning
    shell    perm.changed
    shell    app.navigate

== D. SQLite DDL: 00 §7.2 vs 001_init.sql (whitespace/comments ignored)
    statements: 00=12 rs=12; identical sets: True

== E. settings (00 §7.4) vs registry
    00 keys 14 / registry 14; missing in registry: []; extra: []
    00> | `listen.window_s` | int | 10 | 8–60 | Довжина ковзного вікна доказів ("цикл слухання"). Ефективний інтервал доказів = `window_s` − ≈1.74 с (затримка дозрівання якорів, 02 §5.1), тому мінімум 8 |
    00> | `listen.pause_s` | int | 5 | 0–600 | Пауза після розпізнавання (мікрофон закрито) |
    00> | `listen.sensitivity` | enum | `balanced` | `strict`/`balanced`/`sensitive` | Пресет порогів матчера |
    00> | `listen.repeat_guard` | bool | true | | Не повторювати сповіщення, поки той самий трек звучить |
    00> | `listen.repeat_min_gap_s` | int | 15 | 5–120 | Мінімальний інтервал для нового спрацювання того самого треку (**без UI**, лише налаштування/тести) |
    00> | `listen.energy_gate` | bool | true | | Не обробляти кадри тиші |
    00> | `listen.auto_stop_min` | int | 0 | 0–1440 | 0 = слухати безкінечно; інакше авто-стоп |
    00> | `compile.concurrency` | int | 1 | 1–4 | Паралельні воркери |
    00> | `compile.only_charging` | bool | false | | Запускати чергу лише на зарядці |
    00> | `compile.auto_dup_scan` | bool | true | | Акустичний пошук дублікатів після черги |
    00> | `notify.on_recognition` | bool | true | | Сповіщення про розпізнавання |
    00> | `notify.on_compile_done` | bool | false | | Сповіщення про завершення черги |
    00> | `history.max_rows` | int | 5000 | 100–100000 | Автообрізання старих записів |
    00> | `ui.theme` | enum | `system` | `system`/`dark`/`light` | |
    00> Діапазони залежать від пристрою: на `low_ram`-пристроях (`ActivityManager.isLowRamDevice`) максимум `compile.concurrency` = 1 (`settings.get.ranges` це відображає).
    rs> listen.window_s: Int  def: 10, min: 8, max: 60 
    rs> listen.pause_s: Int  def: 5, min: 0, max: 600 
    rs> listen.sensitivity: Enum  def: "balanced", values: &["strict", "balanced", "sensitive"] 
    rs> listen.repeat_guard: Bool true
    rs> listen.repeat_min_gap_s: Int  def: 15, min: 5, max: 120 
    rs> listen.energy_gate: Bool true
    rs> listen.auto_stop_min: Int  def: 0, min: 0, max: 1440 
    rs> compile.concurrency: Int  def: 1, min: 1, max: 4 
    rs> compile.only_charging: Bool false
    rs> compile.auto_dup_scan: Bool true
    rs> notify.on_recognition: Bool true
    rs> notify.on_compile_done: Bool false
    rs> history.max_rows: Int  def: 5000, min: 100, max: 100_000 
    rs> ui.theme: Enum  def: "system", values: &["system", "dark", "light"]
```

Як читати: «shell» = подія/команда, яку генерує або виконує Kotlin (Rust її не випромінює); «K→R … handled by shell»
= Kotlin складає її з внутрішніх команд 8.3a, і всі вони реалізовані.

## 2. Гігієна коду (скрипт `tools/audit/hygiene.py`)

```
(a) bracket balance: 61 files, unbalanced: none
(b) mod declarations without a file: none
    .rs files not reachable through any `mod`: none
(c) unwrap/expect/panic!/todo! in non-test code of the libraries: none
(d) crate-path items checked: 435; unresolved: 12
    crates/audioid-core/src/api/commands/collection.rs: module crate:: not found (for library)
    crates/audioid-core/src/api/mod.rs: module crate::engine::test_support not found (for TestEngine)
    crates/audioid-core/src/api/mod.rs: module crate::engine::test_support not found (for TestFile)
    crates/audioid-core/src/backup.rs: module crate::engine::test_support not found (for TestEngine)
    crates/audioid-core/src/backup.rs: module crate::engine::test_support not found (for TestFile)
    crates/audioid-core/src/engine/compile.rs: module crate:: not found (for library)
    crates/audioid-core/src/engine/compile.rs: module crate::engine::test_support not found (for TestEngine)
    crates/audioid-core/src/engine/compile.rs: module crate::engine::test_support not found (for TestFile)
    crates/audioid-core/src/library.rs: module crate::engine::test_support not found (for TestEngine)
    crates/audioid-core/src/pack.rs: module crate::engine::test_support not found (for TestEngine)
    crates/audioid-core/src/pack.rs: module crate::engine::test_support not found (for TestFile)
```

10 «unresolved» у п. (d) — хибні спрацювання скрипта: `crate::engine::test_support` — вбудований `mod` у
`engine/mod.rs` (скрипт шукає лише файли), а `use crate::library;` — імпорт самого модуля.

## 3. SQL проти реальної схеми (скрипт `tools/audit/sqlcheck.py`, SQLite 3.45)

```
schema executes in SQLite 3.45.1
toml ok    Cargo.toml
toml ok    crates/audioid-core/Cargo.toml
toml ok    crates/audioid-jni/Cargo.toml
toml ok    tools/audioid-cli/Cargo.toml
toml ok    deny.toml
toml ok    rust-toolchain.toml
toml ok    clippy.toml
toml ok    .cargo/config.toml
SQL statements checked: 106, failed: 0, skipped: 0
```

Додатково вручну виконано на реальних рядках: виведення «попереднього статусу» (`failed/outdated/compiled/new`),
біт-маски `warn_flags`, обрізання історії `LIMIT -1 OFFSET ?`, `VACUUM INTO ?`.

## 4. Числова перевірка DSP (Python/numpy)

Ресемплер (Kaiser-ФНЧ, 85 дБ) змодельовано для 44.1/48/22.05/8 кГц → 11.025 кГц: смуга пропускання до 4.8 кГц
в межах ±0.001 дБ, придушення ≈ 86 дБ одразу над Найквістом цілі й краще далі (вимога 02 §3: ±0.5 дБ / ≥ 80 дБ).
Те саме закладено юніт-тестами в `dsp/resample.rs`.

## 5. Що НЕ перевірено (і чому це важливо)

| # | Що | Чому не перевірено | Що робити |
|---|----|--------------------|-----------|
| 1 | Збірка (`cargo build`) | немає rustc/мережі | `cargo build --workspace`; очікуйте кілька помилок типів/запозичень — код нескомпільований |
| 2 | Юніт-/інтеграційні тести | те саме | `cargo test --workspace` (профіль dev має opt-level 2) |
| 3 | Версії API крейтів (`symphonia 0.5`, `realfft 3`, `rusqlite 0.31`, `zip 0.6`, `jni 0.21`, `memmap2 0.9`, `android_logger 0.13`) | писалося з пам'яті, без `docs.rs` | при розбіжності правки локальні (виклики на межах крейтів) |
| 4 | Калібрування параметрів піків/матчера (02 §5.6, §8.4) | немає реального корпусу музики | Stage 1: `audioid-cli eval` / `eval-fp`, потім заморозка і `ALGO_VERSION` |
| 5 | MP3-шлях | у збірці немає MP3-кодувальника: тести фіктивного MP3 — рукописна «тиша» | прогнати `compile` на реальних MP3, додати golden-тести |
| 6 | Android-збірка, JNI на пристрої | немає NDK/JVM | `cargo ndk`; інтеграційний тест у 03 |
| 7 | Продуктивність (бюджети 00 §14) | немає пристрою | `audioid-cli bench` на ARM-пристрої |
| 8 | `cargo clippy -D warnings`, `rustfmt`, `cargo deny` | немає тулчейна | CI (BACKLOG BL-02) |

## 6. Простежуваність 02 → код

| 02 | Зміст | Де | Статус |
|----|-------|----|--------|
| §1 | workspace, залежності, профілі, заборони | `Cargo.toml`, `.cargo/`, `clippy.toml`, `deny.toml`, `rust-toolchain.toml` | реалізовано; `rubato` замінено власним ресемплером (R-01) |
| §2 | параметри | `core/src/params.rs` | реалізовано; значення піків/матчера **початкові** |
| §3 | фронтенд | `dsp/resample.rs`, `dsp/frontend.rs`, `fp/mod.rs` | реалізовано |
| §4 | піки | `dsp/peaks.rs` | реалізовано (роздільний max-фільтр, лексикографічний tie-break) |
| §5 | хеші | `dsp/pairing.rs` | реалізовано (24 біти, fan-out 3/6) |
| §6 | блоб | `fp/blob.rs` | реалізовано |
| §7 | індекс | `index/{mod,mem,format,build,mmap}.rs`, `engine/index_mgr.rs` | реалізовано; property-тест файл ≡ пам'ять |
| §8 | матчер, repeat-guard | `matcher/{mod,repeat_guard}.rs` | реалізовано |
| §9 | двигун слухання | `engine/listen.rs`, `engine/mod.rs` (сесія, гаряче оновлення індексу) | реалізовано |
| §10 | компіляція, черга, відновлення | `decode.rs`, `engine/compile.rs` | реалізовано |
| §11 | бібліотека, колекції, дублікати | `library.rs`, `db/collections.rs`, `names.rs` | реалізовано |
| §12 | БД | `db/`, `migrations/001_init.sql`, `settings.rs`, `db/history.rs` | реалізовано |
| §13 | API | `api/`, `events.rs`, `host/`, `ctx.rs` | реалізовано (39 команд) |
| §14 | JNI | `crates/audioid-jni` | реалізовано, не запускалось |
| §15 | бекап/пакети | `backup.rs`, `pack.rs` | реалізовано |
| §16 | логування | `logging.rs` | реалізовано |
| §17 | CLI | `tools/audioid-cli` | реалізовано (13 підкоманд + `index build/stat`) |
| §18 | тести | у кожному модулі + `engine/mod.rs::test_support` | написано, не запущено |
| §19 | метрики | `audioid-cli eval/eval-fp/bench` | інструменти є, цифр немає (BL-01) |
