# AudioID — файл 02: RUST CORE (виконавець Rust)

Читати разом із `00_COMMON.md` (він має пріоритет). Тут — усе, що треба, щоб написати ядро без вигадування архітектури.
Rust відповідає за: декод MP3, ресемплінг, STFT, піки, хеші, блоби, індекс, пошук, матчер, repeat-guard, автомат слухання, чергу компіляції, SQLite, протокол команд/подій, бекап, JNI.
Rust **не знає** про Android API: усе платформне — через трейт `Host`.

---

## 1. Workspace, крейти, залежності

```
rust/
├─ Cargo.toml                  # [workspace], resolver = "2"; Cargo.lock комітиться
├─ rust-toolchain.toml         # зафіксована stable + targets android
├─ crates/audioid-core/        # lib: уся логіка. Збирається/тестується на десктопі
├─ crates/audioid-jni/         # cdylib "audioid_jni": тонкий шар JNI
└─ tools/audioid-cli/          # bin: харнес (compile/eval/bench/listen-sim)
```
Політика коду: `#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]` у не-тестовому коді; `#![forbid(unsafe_code)]` в `audioid-core` **крім** модулів `index::mmap` та `host::fd` (де `unsafe` дозволений з коментарем-обґрунтуванням). `compile_error!` на big-endian (формати файлів little-endian).

| Крейт | Навіщо | Нотатки |
|---|---|---|
| `symphonia` | декод MP3 | `default-features=false, features=["mp3"]` (ліцензія MPL-2.0) |
| `rubato` | ресемплінг | фіксований коефіцієнт, sinc; версію зафіксувати (golden-тести залежать від неї) |
| `realfft` (+`rustfft`) | STFT | залишити стандартні features, але **перевірити**, що `rustfft` зібрано з автодиспетчеризацією SIMD (`neon` на aarch64, `avx`/`sse` на x86_64): `cargo tree -e features -i rustfft`; результат записати в `DECISIONS_LOG.md` |
| `rusqlite` | SQLite | `features=["bundled"]` — **обов'язково**: системний SQLite на Android 9 старий (3.22), а `VACUUM INTO` (бекап) потребує ≥ 3.27 |
| `serde`, `serde_json` | протокол | `#[serde(deny_unknown_fields)]` на структурах аргументів |
| `thiserror` | помилки | |
| `crossbeam-channel`, `parking_lot` | потоки/м'ютекси | без tokio (D-27) |
| `memmap2` | mmap індексу | |
| `bytemuck` | безпечний cast `&[u8]`→`&[u64]` | `try_cast_slice` + перевірка вирівнювання |
| `xxhash-rust` (`xxh3`) | content_hash | 128 біт |
| `crc32fast` | CRC блобів/індексу | |
| `zip` | бекап | `default-features=false, features=["deflate"]` |
| `unicode-normalization` | NFC для `name_norm` | |
| `log` | логування | у `audioid-jni` ще `android_logger` |
| dev: `tempfile`, `proptest`, `criterion`, `hound`, `rand` | тести/бенчі | |
| `audioid-cli`: `clap`, `anyhow` | | |
| `audioid-jni`: `jni` | | |
Усі ліцензії — за D-23. Нових залежностей без запису в `DECISIONS_LOG.md` не додавати.
### 1.1 Політика залежностей і збірки (D-33, D-34, D-35)
- **Features:** кожна залежність підключається з `default-features = false` і лише потрібними features (приклади: `symphonia` → `mp3`; `zip` → `deflate`). Додавання залежності чи feature — запис у `DECISIONS_LOG.md`.
- **Без мережі:** `deny.toml` (`cargo deny check`): ліцензії за D-23 і **бан** `tokio`, `hyper`, `h2`, `reqwest`, `ureq`, `curl`, `openssl`, `openssl-sys`, `native-tls`, `rustls`. `clippy.toml`: `disallowed-types = ["std::net::TcpStream", "std::net::TcpListener", "std::net::UdpSocket"]`. Перевірка в CI блокує злиття.
- **Release-профіль:** `lto = "fat"`, `codegen-units = 1`, `opt-level = 3`, `strip = "symbols"`, **`panic = "unwind"`** (потрібно для `catch_unwind` на межі JNI; `abort` заборонено). `opt-level = "s"/"z"` не використовувати (швидкість DSP важливіша за розмір). Збірка зі стабільним компілятором; `build-std`/nightly не застосовувати. CI архівує **unstripped** `libaudioid_jni.so` для кожної збірки (для `ndk-stack`/символізації tombstone).
- **Цільова платформа:** Android API 28+ (`cargo ndk --platform 28`); Rust не викликає Android API (усе платформне — через `Host`), тому відмінностей за версіями Android в ядрі немає, окрім `EngineConfig.low_ram`/`api_level`.
- **CPU (D-35):** власної runtime-диспетчеризації NEON/dotprod/fp16 **немає**. arm64 — NEON обов'язковий; для `armv7-linux-androideabi` у `.cargo/config.toml`: `rustflags = ["-C", "target-feature=+neon"]` (на minSdk 28 усі пристрої мають NEON; перевірити запуск тестів на armeabi-v7a). SIMD-диспетчеризацію виконують лише самі бібліотеки (`rustfft`). Додаткові SIMD-оптимізації — **тільки** після профілювання, якщо бюджет класу B (00 §12) не досягнуто, із записом у `DECISIONS_LOG.md`.

---

## 2. Константи й типи (`params.rs` — єдине місце параметрів алгоритму)

```rust
pub const ALGO_VERSION: u16 = 1;          pub const FP_BLOB_FORMAT: u16 = 1;   pub const INDEX_FORMAT: u16 = 1;
pub const SR_FP: u32 = 11_025;            // частота відбитків
pub const MIC_RATE: u32 = 44_100;         // частота, яку дає Kotlin
pub const N_FFT: usize = 1024;            pub const HOP: usize = 256;          // кадр = 256/11025 c ≈ 23.22 мс
pub const BIN_LO: usize = 12;             pub const BIN_HI: usize = 480;       // ≈129 Гц … ≈5169 Гц; індекс бінів 0..511 (9 біт)
pub const WHITEN_HALF: usize = 20;        // вікно вибілення 41 бін
pub const PEAK_NB_F: usize = 15;          pub const PEAK_NB_T: usize = 12;     // окіл локального максимуму
pub const PEAK_FLOOR_DB: f32 = 8.0;       // мінімум над локальним середнім (дБ)
pub const ZONE_DT_MIN: u32 = 3;           pub const ZONE_DT_MAX: u32 = 63;     // кадрів (≈70 мс … 1.46 с)
pub const ZONE_DF: i32 = 100;             // |f_b − f_a| ≤ 100 бінів
pub const FAN_OUT_DB: usize = 3;          pub const FAN_OUT_QUERY: usize = 6;  // асиметрія: запит щільніший
pub const GATE_DBFS: f32 = -65.0;         // енергетичний гейт кадру
pub const MAX_FRAMES: u32 = (1 << 20) - 1;// 20 біт кадру в блобі/індексі (≈6.76 год)
pub const MAX_TRACK_S: f32 = 6.0 * 3600.0; pub const MIN_TRACK_S: f32 = 5.0;
pub const MAX_POSTINGS: usize = 512;      // хеші з більшою кількістю входжень ігноруються ("стоп-лист")
pub const MAX_SLOTS: usize = 65_535;
pub const ZONE_DT_EARLY: u32 = 24; pub const FAN_OUT_EARLY: usize = 3;   // лише Query, §5.1
pub const ROBUST_PEAK_NB_F: usize = 10;   pub const ROBUST_PEAK_NB_T: usize = 8;    // `listen.robust`: щільніші піки запиту
pub const ROBUST_PEAK_FLOOR_DB: f32 = 8.0; pub const ROBUST_FAN_OUT_QUERY: usize = 12; pub const ROBUST_FAN_OUT_EARLY: usize = 5;  // лише Query; бібліотеку не чіпають, `ALGO_VERSION` не змінюють (DECISIONS_LOG I-48)
pub const fn eval_interval_ms(s) -> u32;  // усі три пресети 500 (DECISIONS_LOG I-49); custom — з `Custom::eval_ms` (23…2000)
pub const EVAL_MS_MIN: u32 = 23; pub const EVAL_MS_MAX: u32 = 2000;   // один кадр відбитка; частіше оцінювати марно
pub const MIN_LISTEN_MS: u32 = 3000;
```
Початкові значення піків/порогів **калібруються у Stage 1** (§5.6, §8.4) і далі заморожуються; після заморожування зміна = bump `ALGO_VERSION`.

Ключові типи: `Hash { h: u32 /*24 біти*/, t: u32 /*кадр якоря*/ }`, `Peak { t: u32, f: u16, mag: f32 }`, `ErrorCode` (enum зі 00 §8.5, `as_str()`), `ApiError { code, message, retryable, details }`.

---

## 3. DSP frontend (ОДИН код для БД і запиту — інваріант №1)

`dsp::Frontend` приймає mono `f32` у частоті джерела і видає **кадри вибіленого лог-спектру**. Той самий код MUST використовуватись при компіляції MP3 і при обробці мікрофона; відрізняються лише `src_rate` і `FpMode`. Жодної "оптимізації тільки для запиту" всередині frontend.

Етапи (потокові; стан між `push`):
1. **Вхід:** `f32` у [−1,1]. Мікрофон: `i16 / 32768.0` @44100. MP3: декодований буфер → усереднення каналів у mono.
2. **Ресемплінг до 11025 Гц** (`rubato`, окремий екземпляр на `src_rate`; для 44100→11025 коефіцієнт 4). Вимоги до *поведінки*: смуга пропускання рівна до ≈4.8 кГц (±0.5 дБ), придушення вище Найквіста цілі ≥ 80 дБ (перевірити тестом зі sweep-синусом).
3. **DC-block** уже на 11025 Гц: `y[n] = x[n] − x[n−1] + 0.995·y[n−1]`.
4. **STFT:** вікно Hann (periodic) 1024, крок 256; кадр `k` покриває семпли `[k·256, k·256+1024)`; без падінгу на початку; хвіст — при `finish()` доповнюється нулями до повного кадру. `P = re² + im²`, `L = 10·log10(P + 1e-10)` для бінів `0..511`.
5. **Вибілення:** `W[k][f] = L[k][f] − mean(L[k][f−20 .. f+20])` (межі — з наявних бінів; середнє через префіксні суми). Прибирає нахил АЧХ мікрофона/кімнати й залежність від гучності (лог-область).
6. **Гейт:** RMS кадру в часовій області (після DC-block) `< GATE_DBFS` → кадр "тихий": `W = −∞` (піків не дає), `stats.silent_frames += 1`. У режимі `Db` гейт **завжди увімкнений**; у режимі `Query` — за `listen.energy_gate`, а в сесії з `listen.robust` вимкнений завжди.

API:
```rust
pub enum FpMode { Db, Query }
pub struct FpConfig { pub src_rate: u32, pub mode: FpMode, pub energy_gate: bool, pub robust: bool }  // robust — лише Query
pub struct Fingerprinter { /* frontend + peaks + pairing */ }
impl Fingerprinter {
    pub fn new(cfg: FpConfig) -> Result<Self, ApiError>;
    pub fn push(&mut self, mono: &[f32], out: &mut Vec<Hash>);     // додає хеші, чиї якорі вже "дозріли"
    pub fn finish(&mut self, out: &mut Vec<Hash>);                  // дотискає хвіст
    pub fn frames(&self) -> u64;                                    // глобальний лічильник кадрів
    pub fn stats(&self) -> FpStats;                                 // silent_frames, total_frames, peaks, clipped_samples
}
```
Детермінізм: `f32` усюди, без багатопоточності всередині, без fast-math. **Бітового збігу між різними CPU не гарантується** (SIMD-диспетчеризація в `rustfft`/`rubato`, FMA) і він не потрібен: розбіжності ≈ 1e-6 зачіпають лише межові піки. Тому golden-тест порівнює **множини хешів із допуском** (спільних ≥ 98 %), а точні SHA-256-вектори зберігаються окремо для кожної платформи (`testdata/golden/x86_64|aarch64|armv7`). Кросплатформний тест еквівалентності — 00 §14.

---

## 4. Піки (стабільні "орієнтири")

Кадр `t` — центральний у кільці з `2·NB_T+1 = 25` кадрів `W` (затримка потоку 12 кадрів ≈ 280 мс).
`(t,f)` є піком, якщо:
1. `BIN_LO ≤ f ≤ BIN_HI`;
2. `W[t][f] ≥ PEAK_FLOOR_DB`;
3. `W[t][f]` ≥ усіх значень у вікні `|t'−t| ≤ 12`, `|f'−f| ≤ 15`, причому на рівних значеннях виграє лексикографічно менше `(t', f')` (без дублів на плато).
Реалізація: роздільний max-фільтр (спочатку по частоті на кадр, потім по часу) — O(бінів × вікно), не O(вікно²). Результат — `Peak{t,f,mag=W}`.

Очікувана щільність: 15–25 піків/с на музиці (виміряти в `fp-dump`).

---

## 5. Хеші пар

### 5.1 Спарювання
Для якоря `a=(t_a,f_a)` цілі — піки `b` із зони: `t_b − t_a ∈ [ZONE_DT_MIN, ZONE_DT_MAX]`, `|f_b − f_a| ≤ ZONE_DF`. Відібрати `fan_out` найсильніших за `mag` (ранг при рівності: менший `dt`, потім менший `f_b`). `fan_out = FAN_OUT_DB` у `Db`, `FAN_OUT_QUERY` у `Query`. Якір обробляється, коли потік досяг `t_a + ZONE_DT_MAX + NB_T` (затримка ≈ 1.74 с; хвіст дотискається у `finish`). Лише в `Query` є ще **ранній прохід**: щойно досягнуто `t_a + ZONE_DT_EARLY + NB_T` (≈ 0.84 с), якір дає до `FAN_OUT_EARLY` пар із `dt ≤ ZONE_DT_EARLY`; повний прохід їх не повторює. Тому в `Query` хеші йдуть не за порядком `t`, і кільце голосів матчера впорядковує їх саме.

### 5.2 Пакування
```
dt = t_b − t_a  (3..63, 6 біт);   hash24 = (f_a << 15) | (f_b << 6) | dt      // f_a,f_b: 9 біт кожен
Hash { h: hash24, t: t_a }
```
### 5.3 Очікувана щільність/розмір
`Db`: ≈ 40–80 хешів/с аудіо (ціль ≈ 60). Якщо виміряно поза цим діапазоном — скоригувати за §5.6 до заморожування.

### 5.4 Результат компіляції
Із потоку `Hash` будуємо `Vec<u64>`, `entry = (h as u64) << 20 | (t as u64)` (t < 2²⁰, інакше `E_TOO_LONG`), `sort_unstable`, `dedup`.

### 5.5 Тести
Round-trip pack/unpack (proptest); сталість golden; приблизна щільність на синтетиці; інваріант "зсув аудіо на `Δ` кадрів → ті самі хеші зі зсунутим `t`" (з допуском ±2 % через краєві ефекти).

### 5.6 Драбина покращень (ТІЛЬКИ в Stage 1, до заморожування; по одному кроку, перевіряючи метрики 00 §14)
1. `PEAK_FLOOR_DB` 8→6; `FAN_OUT_QUERY` 6→8.
2. Менший окіл піків (`NB_F` 15→12, `NB_T` 12→10) — щільніші піки (стежити за розміром БД).
3. Друга роздільність (FFT 512/hop 256), піки зливаються з міткою в зарезервованому бітi.
4. Нормалізація піків по 6 лог-смугах (сильніший пік у смузі на локальне вікно).
5. `FAN_OUT_DB` 3→4/5 (індекс +30–60 %).
6. Віднімання стаціонарного шуму (EMA по часу) перед піками.
Якщо після кроку 6 цілі не досягнуто — **ескалювати власнику**, пороги мовчки не послаблювати.

---

## 6. Формат блобу відбитків (`fp/<id>.aifp`, `FP_BLOB_FORMAT=1`)
```
0   4  magic "AIFP"
4   2  format_version (=1)          6  2  algo_version
8   4  entry_count                  12 4  total_frames
16  4  sample_rate (=11025)         20 4  payload_crc32 (IEEE, по payload)
24  8  reserved (0)
32  8·N  payload: u64 LE, відсортовано за зростанням, entry = (h<<20)|t
```
Запис: `fp/tmp → fsync → rename`. Читання `validate(path)`: magic/версії, `32 + 8·N == file_len`, CRC; будь-що інше → блоб недійсний.

---

## 7. Індекс пошуку (`index/index-<rev>.aiix`, `INDEX_FORMAT=1`)

### 7.1 Формат (little-endian, усі секції вирівняні на 8 байт)
```
HEADER (80 B)
 0 magic "AIIX" | 4 format u16 | 6 algo u16 | 8 library_rev u64 | 16 track_count u32 | 20 reserved u32
 24 entry_count u64 | 32 slots_off u64 | 40 buckets_off u64 | 48 entries_off u64 | 56 total_size u64
 64 header_crc32 u32 (байти 0..64) | 68 tables_crc32 u32 (slots+buckets) | 72 reserved u64
SLOTS: track_count × 24 B  { track_id i64, group_id i64 (канонічний id групи або 0), frames u32, pad u32 }
BUCKETS: 65537 × u64       // початки діапазонів за ключем bucket = h24 >> 8; останній = entry_count
ENTRIES: entry_count × u64 // (h24 << 36) | (slot16 << 20) | frame20 ; відсортовано
```
### 7.2 Пошук
`lookup(h)`: `b = h>>8`; діапазон `[buckets[b], buckets[b+1])`; бінарний пошук нижньої межі ключа `h<<36`; ітерація, доки `entry>>36 == h`. Якщо входжень `> MAX_POSTINGS` — повернути порожньо (стоп-лист). Повертає `(slot, frame)`.

### 7.3 Збірка (секційна, пам'ять ≈ індекс/16)
1. Під блокуванням БД зняти список придатних треків (предикат 00 §7.2) → `Vec<{track_id, group_id, blob_path, frames}>`, slot = позиція за зростанням `track_id`. `> MAX_SLOTS` → `E_INTERNAL`.
2. Кожен блоб: `validate`, `mmap` лише для читання (payload як `&[u64]` через `bytemuck`, зсув 32 ⇒ вирівняно).
3. Для `p in 0..16` (старші 4 біти `h24`): з кожного блобу взяти суцільний підрозділ `partition_point` (блоби відсортовані за `h`) → конвертувати в запис індексу → `sort_unstable` → дописати у tmp-файл; паралельно накопичувати лічильники бакетів.
4. Префіксні суми → таблиця бакетів, заповнити заголовок і CRC, `fsync`, `rename` у `index-<rev>.aiix`, видалити застарілі індекси. Прогрес `index.progress` за (партиція × блоб).
5. Блоб, що зник/пошкоджений під час збірки, — пропустити, позначити трек `failed(E_INDEX_CORRUPT)`, `library_rev++` (індекс буде перебудовано).

### 7.4 Завантаження і безпека
`mmap` (`Advice::Random`) або, для слухання, читання всього файлу в `Vec<u8>`, коли він ≤ `listen.index_ram_mb` (`open_index_with`; помилка читання → `mmap`), перевірка: magic/версії, `file_len == total_size`, обидва CRC. Невдача → видалити файл → `E_INDEX_CORRUPT` → перебудова. Файл після `rename` **ніколи не змінюється** (захист від SIGBUS). Підміна живого індексу: `RwLock<Arc<Index>>`; матчер бере `Arc` на початку оцінки.
Стан для `library.stats.index.state`: `none | stale (rev ≠ library_rev) | building | ready`.
**Прогрів:** після `queue.finished` (і після `library.remove`/`restore`) — фонова збірка (низький пріоритет потоку), щоб `listen.start` не чекав.

---

## 8. Матчер

### 8.1 Вхід
`Fingerprinter(Query, src_rate=MIC_RATE)` дає `Hash{h, t}` (глобальний кадр `t`). Для кожного: `index.lookup(h)` → для кожного `(slot, frame_db)`: `offset = frame_db as i64 − t as i64`; `votes[(slot, offset)] += 1`; у кільце `VecDeque<(t, key)>`.
Матчер працює через трейт `PostingSource { fn lookup(&self, h: u32, out: &mut Vec<(u16 /*slot*/, u32 /*frame*/)>); fn slot(&self, s: u16) -> SlotInfo }`. Реалізації: **`MemIndex`** (Stage 1: відсортований `Vec<u64>` у RAM; CLI `eval` і тести — калібрування не чекає на формат файла) та **`MmapIndex`** (Stage 3, §7). Поведінка однакова (property-тест §18).

### 8.2 Вікно
Перед кожною оцінкою видалити з кільця елементи з `t < t_now − window_frames` (`t_now = Fingerprinter::frames()` на момент оцінки) (`window_frames = window_s·SR/HOP`), зменшуючи лічильники (нульові видаляти). Це і є "ковзне вікно доказів". **Ефективний інтервал доказів = `window_s` − ≈1.74 с** (повний набір хешів з'являється із затримкою дозрівання якорів, §5.1), тому `listen.window_s ≥ 8`, і `min_span_ms` усіх пресетів (≤ 4000 мс) вміщується.

### 8.3 Оцінка (раз на `eval_interval_ms(sensitivity)` *аудіо-часу*, коли `listened ≥ MIN_LISTEN_MS`)
```
for each slot: score(slot,o) = votes[o-1] + votes[o] + votes[o+1]   (за наявними offset-ами)
best_per_slot = max_o score(slot,o)
T1 = slot з найбільшим best_per_slot (V1, o1)
V2 = найбільший best_per_slot серед слотів, чия group != group(T1)  (для group=0 — просто slot != T1)
span_ms, buckets = за елементами кільця з key ∈ {(T1, o1−1..o1+1)}: (max t − min t)·23.22 мс; к-сть різних секунд
accept_candidate = V1 ≥ min_votes && V1 ≥ ratio·max(V2,3) && span_ms ≥ min_span_ms && buckets ≥ min_buckets
```
**Підтвердження:** кандидат має пройти `confirmations` оцінок **поспіль** з тим самим `T1` (або тією ж групою) та `|o1 − o1_prev| ≤ 2` кадри. Інакше лічильник скидається.
`confidence` (лише для UI) = `clamp(V1 / (2·min_votes), 0, 1)`.

### 8.3a Кроки оцінки, шарди й потоки
`ListenEngine::push` ділить блок мікрофона (100 мс) на частини завдовжки в один інтервал оцінки (не менше кадру, 1024 семпли) і оцінює між частинами; після збігу решта блока відкидається. Голоси матчера розкладені на 4 шарди за `slot % 4` (кількість шардів фіксована, тому результат не залежить від числа потоків): часовий розмах переможця читається лише з його шарда, а підрахунок найкращого зсуву по слотах іде паралельно на `listen.threads` потоках (`std::thread::scope`, не більше 4), коли голосів ≥ 20 000; збій запуску потоку → один потік. `listen.sensitivity = custom` бере `Custom { eval_ms, preset }` з налаштувань `listen.custom.*`.

### 8.4 Пресети (калібровані на синтетиці, DECISIONS_LOG I-49 і I-50; на справжній музиці — BL-01; межі допустимих змін обов'язкові)
| preset | min_votes | ratio | min_span_ms | min_buckets | confirmations | інтервал оцінки |
|---|---|---|---|---|---|---|
| strict | 16 | 3.0 | 2000 | 3 | 3 | 500 мс |
| balanced | 14 | 2.5 | 2000 | 3 | 2 | 500 мс |
| sensitive | 10 | 2.0 | 2000 | 2 | 2 | 500 мс |
`min_votes` і `ratio` задають межу хибних збігів і не знижуються без нового виміру на чужому звуці (I-50: `strict` 20 → 16 виміряно, `balanced` нижче 14 дає хибний кандидат на бібліотеці з 939 треків); `min_span_ms`, `min_buckets`, `confirmations` та інтервал оцінки впливають лише на затримку.
Межі калібрування: `min_votes ∈ [8,40]`, `ratio ∈ [1.5,4.0]`, `min_span_ms ∈ [1500,6000]`, `confirmations ∈ {1,2,3}`; для `balanced` та `strict` `confirmations ≥ 2` **завжди**. Мета: `balanced` ≤ 1 хибне/24 год (00 §14).

### 8.5 Позиція й результат
`position_ms = (t_now + o1) · HOP · 1000 / SR_FP`, обмежити `[0, duration]`. Повертаємо `Match { track_id: канонічний (group_id або track_id), score: V1, position_ms }`.

### 8.6 Repeat-guard (`matcher::repeat_guard`) — чиста структура з інжектованим `mono_ms`
Реалізувати рівно за 00 §9.5. Параметри: `tolerance=4000 мс`, `grace=10000 мс`, `min_gap = listen.repeat_min_gap_s`, TTL запису 6 год. Таблична тест-матриця: (a) трек грає безперервно → одне спрацювання; (b) перезапуск з початку через >min_gap → нове; (c) перемотка в межах треку → придушено, якщо в допуску, інакше нове; (d) трек закінчився, через 20 с знову → нове; (e) дві дубльовані версії однієї групи → одне.

---

## 9. Двигун слухання (`engine::listen`)

### 9.0 Команди `listen.start`/`listen.stop` та налаштування
- **`listen.start`:** (1) стан ≠ `idle` → `E_BUSY`; (2) індекс: файл `index-<rev>.aiix` з `rev == library_rev` → mmap-завантаження, інакше збірка (§7.3) з `index.progress`; придатних треків 0 → `E_INDEX_EMPTY`; (3) створити `ListenEngine` зі знімком налаштувань, стан `listening`, `meta.listen_desired='1'`; повернути `ListenState`.
- **`listen.stop`:** **ідемпотентна** (у `idle` повертає `ListenState{idle}`); зупинити двигун, `meta.listen_desired='0'`, стан `idle`, відпустити `Arc` індексу. Директива `Stop` (авто-стоп) і фатальна помилка (`listen.state{error}` + `Stop`) теж скидають `listen_desired='0'`.
- **Годинник:** єдине джерело часу — `now_ms` від Kotlin (`elapsedRealtime`); `Instant::now()` у двигуні **не використовується**. Тому `start()` часу не приймає: початок сесії й `last_tick` фіксуються при першому `push`/`tick`.
- **Налаштування на льоту:** двигун читає живий знімок `Arc<Settings>`, який оновлює `settings.set`. З наступної оцінки/паузи діють `listen.window_s`, `listen.pause_s`, `listen.sensitivity`, `listen.repeat_guard`, `listen.repeat_min_gap_s`, `listen.auto_stop_min`; `listen.energy_gate` і `listen.robust` — з наступного старту сесії (двигун запам'ятовує `robust` при створенні; вікно сесії `max(window_s, 20)`).

### 9.1 Інтерфейс (детермінований, годинник інжектується)
```rust
pub enum Directive { None = 0, MicOff = 1, MicOn = 2, Stop = 3 }
impl ListenEngine {
  pub fn start(&mut self) -> Result<(), ApiError>;                             // preparing → listening; час фіксується при першому push/tick (§9.0)
  pub fn push(&mut self, pcm: &[i16], now_ms: i64) -> Directive;               // 44100 Hz mono, ~100 мс
  pub fn tick(&mut self, now_ms: i64) -> Directive;                            // ≥ раз на 500 мс, навіть при закритому мікрофоні
  pub fn stop(&mut self);
}
```
`now_ms` = `SystemClock.elapsedRealtime()`. `listened_ms` рахується за **кількістю семплів**, не за годинником. Обидва виклики `push`/`tick` MUST завершуватися < 20 мс і **не торкатися БД/диска**.

### 9.2 Логіка `push`
1. `i16→f32`; рівень (RMS дБFS) → `listen.level` (≤ 5 Гц, Rust емітить, Kotlin відкидає без UI).
2. Детекція тиші: ≥ 2 с підряд усі |семпл| ≤ 1 LSB → `degraded += W_MIC_SILENCED` (знімати, коли звук повернувся). Кліпінг: > 1 % семплів |x| ≥ 0.99 за секунду → `W_MIC_CLIPPING`.
3. `Fingerprinter.push` → хеші → матчер (§8.1).
4. Кожні `eval_interval_ms(sensitivity)` аудіо-часу (і `listened ≥ 3000`): оцінка (§8.3), емісія `listen.state` (оновлені `listened_ms`, `confidence`).
5. **Прийнятий збіг:** repeat-guard → *придушено*: лише оновити `now_playing`; *пропущено*: надіслати `MatchAccepted` у канал потоку подій → стан `cooldown` до `now + pause_s·1000`, скинути `Fingerprinter` і матчер; повернути `MicOff` (якщо `pause_s>0`), інакше `None`.

### 9.3 `tick`
`cooldown` і `now ≥ until` → `listening`, `MicOn`. `auto_stop_min>0` і сесія триває довше → `Stop`. **Вочдог:** у `listening`, якщо `push` не викликався > 3 с (джерело не віддає дані), `degraded += W_MIC_SILENCED`; знімається, коли дані повертаються. Інакше `None`.

### 9.4 Потік подій слухання
Приймає `MatchAccepted`: INSERT в `history` (з `name_norm`) (+обрізання до `history.max_rows`), емісія `listen.match{notify}` (`notify = settings.notify.on_recognition`) і `history.changed`. Помилка БД → логувати, **все одно** емітити `listen.match` (`history_id = 0`).

### 9.5 Гаряче оновлення індексу
Якщо `library_rev` змінився, черга неактивна, минуло ≥ 30 с з останньої збірки — фонова збірка → `Arc`-swap у `cooldown`/межі оцінки. Матчер скидається при підміні. Поки індекс застарілий (`rev ≠ library_rev`), у сесії активне `system.warning{W_INDEX_STALE, active:true}`; знімається після підміни.

### 9.6 Пом'якшення енерговитрат (застосовувати, лише якщо ціль 00 §12 не досягнута)
Оцінка раз на 2 с; `FAN_OUT_QUERY` 6→4 при `degraded`/термальному тиску; чанк PCM 200 мс; пропуск Fingerprinter на гейтованих кадрах (вже є).

---

## 10. Двигун компіляції (`engine::compile`)

### 10.1 Структура
`CompileEngine { state, queue_items (з БД), workers: Vec<JoinHandle>, cancel: Arc<AtomicBool>, pause: Arc<AtomicBool>, item_cancel: Mutex<HashSet<i64>> }`. Стан і лічильники — за 00 §8.2/§9.1. Воркери — `std::thread` (за замовч. 1; `compile.concurrency`), пріоритет потоку знижений (`setpriority` +10 на Android). Якщо `EngineConfig.low_ram=true` — максимум 1 воркер (`settings.ranges.compile.concurrency.max = 1`). `meta.queue_desired` оновлюється на кожну зміну стану.

### 10.2 Конвеєр одного треку (`compile_one(id)`), кожен крок перевіряє `cancel`
1. `host.open_fd(uri,kind)` → `File`. Помилки → `E_SOURCE_MISSING`/`E_SOURCE_DENIED`/`E_IO`. Звірити розмір із БД (оновити).
2. **Хеш-прохід:** `xxh3-128` по всьому файлу (потоково) → `content_hash`. Якщо є інший трек з таким хешем і `compiled` → `status='duplicate'`, `dup_of=<id>`, пропустити декод. `seek(0)`; якщо `seek` не підтримується (провайдер віддає потік) — хешувати **під час** декоду (обгортка-читач), а дублікат визначити після завершення (результат відкинути, `status='duplicate'`).
3. **Probe (Symphonia):** `MediaSourceStream` над `CountingReader<File>` (рахує прочитані байти для прогресу), `Hint` з розширенням `mp3`. Нема MP3-треку → `E_NOT_MP3`.
4. **Декод-цикл:** пакет → `decode` → mono → `Fingerprinter(Db, src_rate).push` (хеші накопичувати в `Vec<Hash>`). Прогрес = `bytes_read/size` (≤ 4 Гц `queue.progress`). Політика помилок декодера: `DecodeError` → пропустити пакет (лічильник `bad`); `ResetRequired` → скинути декодер; EOF/`UnexpectedEof` → кінець. `bad/total > 10 %` → `E_CORRUPT` (результат відкинути); `0 < bad ≤ 10 %` → `warn_flags |= PARTIAL_DECODE`.
5. `finish()`; тривалість точна = `decoded_samples / src_rate`. `< MIN_TRACK_S` → `E_TOO_SHORT`; `> MAX_TRACK_S` → `E_TOO_LONG`; `entries < 50` → `E_NO_FEATURES`.
6. Запис блобу (tmp→fsync→rename) → **одна транзакція БД**: `status='compiled'`, `duration_ms`, `duration_exact=1`, `content_hash`, `algo_version`, `fp_*`, `compiled_at_ms`, очистити `error_*` і `outdated_reason`, `queue_pos=NULL`, `source_ok=1`, `src_mtime_ms`, `library_rev+1`. Збій БД → видалити блоб. Якщо `uri_kind='staged'` — після успішного коміту видалити staging-файл і виставити `source_ok=0` (джерела більше немає; перекомпіляція можлива лише після повторного імпорту, див. перепривʼязку в §11).
7. Подія `queue.item`, `queue.progress=100`.
**Вочдог:** немає прогресу > 60 с → `E_IO_TIMEOUT` (хмарні/зависаючі провайдери). **Паніка** у воркері → `catch_unwind` → трек `failed(E_NATIVE_PANIC)`, черга триває.
Зустрічі з `E_STORAGE_FULL` → чергу **призупинити** (не провалювати всі файли) + `system.warning W_STORAGE_LOW`.

### 10.3 Завершення прогону
Останній елемент → `queue.finished`, `idle`; якщо `compile.auto_dup_scan` → `scan_duplicates`; далі прогрів індексу (§7.4). `compile.only_charging` реалізує Kotlin (не стартує чергу без зарядки) — Rust про живлення не знає.

### 10.4 Відновлення при старті процесу
`compiling → queued`; очистити `tmp/`; блоби-сироти (без рядка) і staging-файли, на які не посилається жоден рядок `tracks`, видалити; рядки `compiled` без дійсного блобу → `failed(E_INDEX_CORRUPT)`; `queue_desired` зберегти. **Автопродовження немає** (00 §11.1: після вбивства процесу нічого не стартує саме): `app.snapshot.flags.interrupted_queue` піднімає банер, користувач натискає "Продовжити" → `queue.start`. Попередній статус при `queue.cancel`/`queue.remove` виводиться за правилом 00 §9.1 (`outdated_reason` → `error_code` → `fp_bytes` → `new`).

---

## 11. Бібліотека: імпорт, дублікати, джерела

**`library.import` (внутрішня):** для кожного елемента: валідація (розширення `.mp3` без регістру **або** MIME `audio/mpeg`/`audio/mp3`; `size>0`) → інакше `rejected{name, code:E_NOT_MP3}`. Дедуп:
1. той самий `uri` → `duplicate_uri++`, пропуск;
2. існує трек із `source_ok=0` (зокрема імпортований із пакета, `uri_kind='none'`) та тим самим `(name_norm,size)` → **перепривʼязка**: оновити `uri`, `uri_kind`, `source_ok=1` (повертається в `added`, контракт не змінюється);
3. існує трек із тим самим `(name_norm,size)` і `source_ok=1` → додати з `warn_flags |= DUP_SUSPECT`, `suspected_dup++`.
Новий рядок: `status='new'`, `name_norm = NFC(name).to_lowercase()`, `name_sort` (нижній регістр, кожна група цифр доповнена нулями до 8). Вставка пакетами в одній транзакції; потім фонова **probe-задача**: `duration_ms` (оцінка: Xing/VBRI або `size·8/bitrate`), `duration_exact=0`; провал → `failed(E_NOT_MP3)`. Подія `import.progress`, `library.changed` (дебаунс ≤ 4 Гц).

**Скан джерел:** Kotlin ітерує `library.list_sources` (сторінки) і надсилає результат у `library.apply_source_scan`. Правила: `exists=false` → `source_ok=0`; `exists=true` і `size/mtime` відрізняються від збережених і `status='compiled'` → `outdated(file_changed)`; відновилося → `source_ok=1`. Треки з `uri_kind='none'` (із пакета) **не** повертаються в `library.list_sources` і пропускаються в `queue.add` (`skipped++`): перекомпілювати їх нема з чого, доки не додано справжній MP3 (перепривʼязка, §11 п. 2); `library.remove` для них не повертає `released_uris`.

**Акустичні дублікати (`library.scan_duplicates`):** для кожного придатного треку — вибірка 30 с хешів із середини блоба → пошук по індексу (без повного рахунку матчера: рахувати голоси `(slot, offset)`); якщо інший слот набрав `≥ 40 % × кількість запитів` → пара-дублікат. Згрупувати (union-find): `dup_group = min(id)` у групі; `warn_flags |= ACOUSTIC_DUP`; `library_rev++`. Запускається, лише коли індекс `ready`.

**Видалення (`library.remove`):** для `queued` — спершу зняти з черги, для `compiling` — виставити `item_cancel` і дочекатися завершення воркера (≤ секунди); далі транзакція (рядки), видалення блобів (після коміту), `library_rev++`; у відповідь **також** `released_uris` (для `saf_doc`) і `staged_paths` (Kotlin видаляє/відпускає і приховує ці поля від UI).

**Бібліотеки (колекції, 00 §7.6):**
- Назва: `trim`, 1–60 символів Unicode (`chars().count()`), без керівних символів (`char::is_control`); `name_norm = NFC(name).to_lowercase()`; унікальність за `name_norm` → `E_NAME_EXISTS`; ≤ 500 бібліотек (`E_STATE{reason:"collection_limit"}`).
- `collection.list`: один SQL із підрахунками: `track_count`, `compiled_count` (`status='compiled'`), `exclusive_count` (члени, яких немає в інших бібліотеках: `NOT EXISTS (SELECT 1 FROM collection_tracks o WHERE o.track_id = ct.track_id AND o.collection_id <> ct.collection_id)`); `all = {track_count, compiled_count}` по `tracks`. Сортування за `name_norm`.
- `collection.add_tracks` — `INSERT OR IGNORE` членства, `{added, already_members}`; `collection.remove_tracks` — `DELETE` членства. Обидві **не змінюють `library_rev`** (склад відбитків той самий).
- `collection.delete{mode}` — **одна транзакція**: `with_tracks` → видалити пісні, що є членами **лише** цієї бібліотеки (та сама внутрішня функція, що й `library.remove`: рядки + блоби + `library_rev++`; зібрати `released_uris`/`staged_paths`), потім `DELETE FROM collections` (каскад членства); `collection_only` → лише `DELETE FROM collections`. Файли блобів видаляються **після** коміту. Результат `{deleted_tracks, kept_tracks}` (+ внутрішні поля для Kotlin).
- Фільтр: `Selection.all_matching.collection_id`, `library.list`/`library.stats` додають `EXISTS (SELECT 1 FROM collection_tracks WHERE collection_id=? AND track_id=tracks.id)`.
- `library.import{collection_id?}`: перевірити існування бібліотеки (`E_NOT_FOUND`); для **нових**, **перепривʼязаних** і **вже наявних за `uri`** треків — `INSERT OR IGNORE` членства в тій самій транзакції; `linked_existing` = скільки наявних за `uri` щойно привʼязано.
- Події: зміна бібліотек/членства → `collection.changed` (дебаунс ≤ 4 Гц); зміна складу пісень → також `library.changed`.
- Індекс і матчер **не знають** про бібліотеки (D-37).

**Оновлення алгоритму:** при старті `UPDATE … SET status='outdated', outdated_reason='algo_updated' WHERE status='compiled' AND algo_version < ALGO_VERSION`; такі треки не потрапляють в індекс.

---

## 12. Шар БД

- Два з'єднання: `writer: Mutex<Connection>`, `reader: Mutex<Connection>`; `busy_timeout=5000`; PRAGMA зі 00 §7.2. Міграції: `migrations/001_init.sql` через `include_str!`, лічильник у `PRAGMA user_version`; запускаються транзакційно при `nInit`.
- Будь-яка зміна кількох рядків/файлів — у транзакції. Параметри лише прив'язкою (`?`); **сортування/колонки — тільки з allow-list** (мапа `key → SQL-вираз`), ніколи конкатенація користувацького рядка.
- `library.list`: `WHERE` будується з `q` (по `name_norm LIKE '%'||?||'%'`, `?` = нормалізований запит з екрануванням `% _ \`), `statuses`, `collection_id` (`EXISTS` у `collection_tracks`), `dup_only` (`dup_of IS NOT NULL OR dup_group IS NOT NULL OR warn_flags & 1`); `COUNT(*)` тим самим `WHERE`; `ORDER BY` + стабільний тай-брейк `id`.
- `history.list`: пошук по `history.name_norm` (нормалізований запит, ті ж правила екранування `% _ \`); сортування `ts_ms DESC, id DESC`.
- `Selection` → резолвиться в `Vec<i64>` (для `all_matching` — `SELECT id … WHERE …` мінус `except_ids`); при `IN (…)` — чанки по 500.
- Цілісність: при старті `PRAGMA quick_check`; провал → БД відкладається як `audioid.db.corrupt-<ts>`, створюється нова, `E_DB` у `system.warning`, UI пропонує `backup.import`.
- `library_rev` збільшується лише в транзакціях, що змінюють набір/якість відбитків.

---

## 13. Диспетчер API

```rust
pub trait Host: Send + Sync {
    fn open_fd(&self, uri: &str, kind: UriKind) -> Result<std::fs::File, HostError>; // Android: JNI; десктоп: файл за шляхом
    fn emit(&self, json: &str);
    fn log(&self, level: log::Level, msg: &str);
}
pub struct Engine { /* db, settings, compile, listen, index, bus */ }
impl Engine {
    pub fn new(cfg: EngineConfig, host: Arc<dyn Host>) -> Result<Self, ApiError>;
    pub fn call(&self, request_json: &str) -> String;         // завжди повертає валідний JSON-конверт
    pub fn push_audio(&self, pcm: &[i16], now_ms: i64) -> i32; // directive
    pub fn tick(&self, now_ms: i64) -> i32;
    pub fn shutdown(&self);
}
```
- `call`: розбір конверта → таблиця `cmd → handler` (`api/commands/{app,library,collection,queue,listen,history,settings,backup,pack,diag}.rs`) → `Result<serde_json::Value, ApiError>` → конверт. Обгортка `catch_unwind` → `E_NATIVE_PANIC`.
- `EventBus`: `seq` (атомарний) присвоюється **лише надійним подіям** (00 §8.4: `library.changed`, `collection.changed`, `queue.item`, `queue.finished`, `listen.match`, `history.changed`, `settings.changed`, `system.warning`); *latest-wins*-події (`queue.state`, `queue.progress`, `listen.state`, `listen.level`, `index.progress`, `import.progress`, `pack.progress`) мають `seq:0`; `ts`; тротлінг за ключем (`Throttle`), коалесинг `library.changed`; усі події йдуть через `host.emit`.
- Валідація аргументів: `serde` із `deny_unknown_fields` + явні перевірки діапазонів (`limit ≤ 200` тощо) → `E_BAD_REQUEST`.
- Внутрішні команди (лише від Kotlin, див. 00 §8.3a): `library.import`, `library.list_sources`, `library.apply_source_scan`, `backup.export_to_fd`, `backup.import_from_fd`, `pack.export_to_fd`, `pack.import_from_fd`, `logs.export_to_fd`, `listen.host_warning`.

### 13.1 Таблиця обробників (правила, не описані в інших розділах)
| cmd | правила |
|---|---|
| `app.snapshot` | `{settings:<як settings.get>, library:{stats}, collections, queue, listen, flags}`; `flags.interrupted_queue = (meta.queue_desired=='running' && queue.state=='idle')`, `flags.interrupted_listen = (meta.listen_desired=='1' && listen.state=='idle')`, `flags.outdated_count = COUNT(status='outdated')`. `perms` і `system` додає Kotlin |
| `settings.get` | `{values, defaults, ranges}`; `ranges` залежать від `low_ram` |
| `settings.set` | клампінг за 00 §7.4 → одна транзакція → оновити живий `Arc<Settings>` (§9.0) → `settings.changed{values}` → повернути `{values}` |
| `library.get` | рядок `tracks` + `dup_of`/група + `collections` (JOIN) + `content_hash_hex`; `E_NOT_FOUND` |
| `library.stats` | `GROUP BY status`, суми; `indexable_count` за предикатом 00 §7.2; `index.state` за §7.4; `collection_id` звужує підрахунок |
| `queue.add` | `Selection` → ids; пропуск (`skipped`) за правилами 00 §9.1; решта → `status='queued'`, `queue_pos` у порядку вибору; повертає `{queued, skipped}`; чергу сама не запускає |
| `queue.start`, `queue.resume` | `E_STATE`, якщо `remaining==0` або стан `running`; `queue_desired='running'`; запустити воркери |
| `queue.pause` | `pausing`→`paused` після завершення поточних; `queue_desired='paused'` |
| `queue.cancel` | токен на поточні; `queued`→попередній статус (00 §9.1); `queue_desired='idle'`; `cancelling`→`idle` |
| `queue.remove` | `Selection`: `queued` — зняти (попередній статус); `compiling` — `item_cancel` (§11); `{removed}` |
| `queue.retry_failed` | усі `failed` → `queued` (`attempts+1`), `{queued}`; чергу не запускає |
| `queue.state`, `listen.state` | поточні `QueueState` / `ListenState` |
| `history.list`, `history.delete`, `history.clear` | пошук по `history.name_norm`; після змін — `history.changed` |
| `index.rebuild` | форсована збірка (§7.3); `E_BUSY`, якщо вже йде; `index.progress` |
| `collection.create`, `collection.rename` | валідація й унікальність — §11 "Бібліотеки" |

---

## 14. JNI (`audioid-jni`)

Експорти (реєструються в `JNI_OnLoad` через `RegisterNatives` на клас із константи `AUDIOID_NATIVE_CLASS`, дефолт `com/audioid/app/nativebridge/NativeCore`, перевизначається змінною середовища при збірці — перейменування пакета не потребує зміни імен символів):
```
nInit(configJson: String, host: HostCallbacks): Int     // 0 = ok
nCall(requestJson: String): String
nPush(pcm: ShortArray, len: Int, monoMs: Long): Int     // директива 0..3
nTick(monoMs: Long): Int
nShutdown()
```
`configJson`: `{data_dir, app_version, abi, api_level, low_ram, log_level, debug}`.
`kind` джерела (`saf_*`/`staged`) у JNI **не передається**: `HostCallbacks.openFd(uri)` розрізняє за шляхом (починається з `/` → staged-файл) — 03 §4.
Правила: кешувати `JavaVM` (`OnceLock`) і `GlobalRef` на host та `jmethodID` (`openFd(Ljava/lang/String;)I`, `onEvent(Ljava/lang/String;)V`); потоки Rust перед викликом Kotlin — `attach_current_thread_permanently`; після кожного up-call перевіряти й **очищати** виняток Java; у циклах — `with_local_frame`; `nPush` копіює масив через `get_array_region` у буфер ≤ 16384 семплів (довші — шматками), без `GetPrimitiveArrayCritical`. Усі точки входу — у `catch_unwind`, при `Err` повертають безпечне значення (`nCall` → JSON-помилка, `nPush/nTick` → `3` лише при невідновній помилці, інакше `0`). `fd` з `openFd` обгортається в `File::from_raw_fd` (володіння; закриється при drop). Логи: `android_logger` (тег `AudioID`) + файловий синк (§16).

---

## 15. Резервна копія (формат `.aidb`, zip)
```
manifest.json  { "format":1, "app_version", "algo_version", "schema_version", "created_ms", "track_count", "library_rev" }
db.sqlite      (знімок через VACUUM INTO; включає tracks, collections, collection_tracks, history, settings, meta)
fp/<id>.aifp   (deflate рівня 1)
```
**Експорт** (`backup.export_to_fd`): знімок БД у `tmp/`, запис zip у переданий fd; `bytes`, `tracks`.
**Імпорт** (`backup.import_from_fd`): лише при `queue=idle` і `listen=idle` (`E_STATE`); розпакувати в `tmp/restore-<ts>/`; перевірити `manifest` (`format==1`, `schema ≤ поточної`), відкрити БД, звірити CRC кожного блобу; скинути `queued/compiling→new`, `queue_pos=NULL`; **атомарна підміна** (`audioid.db`, `fp/` → у `tmp/old-<ts>/`, новий вміст на місце), міграції, `library_rev++`, прогрів індексу; при будь-якій помилці — відкат. Повертає `{tracks}`; `sources_missing` обчислює Kotlin після `library.scan_sources`.

### 15.1 Пакет відбитків (`.aipack`, zip) — контракт у 00 §7.5
```
manifest.json  { "format":1, "kind":"pack", "algo_version":1, "created_ms", "track_count", "collection_name":"<назва бібліотеки або null>",
                 "tracks":[ {"name","size","duration_ms","content_hash":"<32 hex>","compiled_at_ms",
                             "fp_file":"fp/00001.aifp","fp_count","fp_crc32"} ] }
fp/00001.aifp  … (блоби формату §6, як є)
```
**Експорт** (`pack.export_to_fd {fd, collection_id?, selection?}`): `collection_id` і `selection` взаємовиключні (`E_BAD_REQUEST`); джерело вибору — пісні бібліотеки / вибрані / усі. Беруться лише `status='compiled'`, `algo_version == ALGO_VERSION`, `dup_of IS NULL`, блоб валідний (§6); решта вибраних рахується в `skipped_not_compiled`. У manifest записати `collection_name` (назва бібліотеки або `null`). Писати zip **потоково** (без завантаження всього в RAM); блоби нумерувати `00001…`; `pack.progress{phase:"export"}` ≤ 4 Гц; повернути `{bytes, tracks, skipped_not_compiled}`.

**Імпорт** (`pack.import_from_fd {fd}`) — **MERGE**, порядок строгий:
1. Прочитати `manifest.json` (≤ 64 МБ); `format==1 && kind=="pack"` інакше `E_PACK_CORRUPT`; `algo_version != ALGO_VERSION` → `E_PACK_INCOMPATIBLE` **до будь-яких змін**; `track_count ≤ 65 535` і сума з наявними ≤ `MAX_SLOTS` (інакше `E_STATE{reason:"slot_limit"}`); `Σ fp_bytes ≤ вільне_місце − 100 МБ`, інакше `E_STORAGE_FULL`. Далі визначити **цільову бібліотеку**: `collection_id` (перевірити існування, `E_NOT_FOUND`) або нова з назвою `manifest.collection_name ?? fallback_name ?? "Імпортована бібліотека"` (при збігу `name_norm` — суфікс ` (2)`, ` (3)`…; ліміт 500 → `E_STATE{reason:"collection_limit"}` **до** будь-яких змін). Нова бібліотека створюється **ліниво**, разом із першим успішним додаванням/привʼязкою; якщо не додано й не привʼязано жодного треку — не створюється.
2. Для кожного запису (послідовно): якщо `content_hash` уже є в БД — **не дублювати трек, але додати наявний у цільову бібліотеку** (`already_present++`, `INSERT OR IGNORE` членства); повтор у самому пакеті — пропустити; перевірити CRC і заголовок блоба (`algo_version`, `entry_count == fp_count`, розмір ≤ 64 МБ на блоб) — інакше `rejected{name, code:E_PACK_CORRUPT}` і далі.
3. Транзакція на пакет з ≤ 50 треків: `INSERT` рядка (`uri='pack:'||hash_hex`, `uri_kind='none'`, `source_ok=0`, `display_name=name`, `name_norm/name_sort`, `size_bytes=size`, `duration_ms`, `duration_exact=1`, `content_hash`, `status='compiled'`, `algo_version`, `fp_*`, `compiled_at_ms` з маніфеста, `added_at_ms=now`) → записати блоб `fp/<new_id>.aifp` (tmp→fsync→rename) → `INSERT` членства в цільову бібліотеку → `COMMIT`; збій запису блоба → відкат цього треку (`rejected`, `E_IO`). `UNIQUE(uri)` робить повторний імпорт ідемпотентним.
4. Наприкінці: `library_rev++`, `library.changed{reason:"pack"}`, прогрів індексу (§7.4), за `compile.auto_dup_scan` — `scan_duplicates`. `collection.changed`. Повернути `{collection:{id,name}, added, already_present, rejected}`.

**Безпека архіву:** приймати лише імена `^fp/\d{5,}\.aifp$` і `manifest.json` (захист від zip-slip), ліміти кількості записів і розпакованого розміру; нічого не виконувати з архіву. Дозволено під час компіляції; несумісне з `backup.import` (`E_BUSY`).

---

## 16. Логування і діагностика
`log` → `android_logger` + файл `logs/core.log` (ротація 1 МБ × 3, неблокуючий запис через канал). Рівні: `error/warn/info` у release, `debug/trace` — лише `debug=true`. Імена файлів у логах — тільки на рівні `debug`. `diag.info` збирає версії, вільне місце, кількість треків/хешів, стан індексу та `cpu: {abi, features:[…]}` (на aarch64 — через `std::arch::is_aarch64_feature_detected!` для `neon`, `fp16`, `dotprod` тощо; на armv7 — `["neon"]` зі статичних налаштувань збірки). Це **лише діагностика**: на вибір алгоритмів не впливає (D-35).

---

## 17. CLI-харнес (`audioid-cli`) — основний інструмент Stage 1–3
Хост `FsHost`: `uri` = шлях до файлу.
| Команда | Призначення |
|---|---|
| `compile --lib <dir> --mp3 <dir\|files> [--concurrency N]` | компіляція корпусу в бібліотеку-теку |
| `fp-dump <mp3> [--stats]` | щільність піків/хешів, тривалість, час |
| `degrade <in> --snr 10 --gain-db -20 --ir room.wav --band 300-4000 --clip --speed 1.01 --seed N -o out.wav` | створення деградованих запитів |
| `listen-sim --lib <dir> --wav <file> [--window 10] [--sensitivity balanced]` | прогін WAV як "мікрофона" (44.1 кГц), друк подій |
| `eval --lib <dir> --queries N --grid grid.json --report report.json` | recall/час розпізнавання за сіткою деградацій |
| `eval-fp --lib <dir> --negatives <dir> [--hours 48]` | хибні спрацювання на 24 год негативного аудіо |
| `bench --lib <dir>` | швидкість компіляції, збірка індексу, латентність оцінки, RSS |
| `index build\|stat --lib <dir>` | службове |
| `pack --lib <dir> -o lib.aipack [--ids …]` | створити пакет відбитків із бібліотеки-теки (компіляція на ПК → імпорт на телефоні) |
| `pack-info <file>` | показати manifest, перевірити CRC і сумісність |
| `pack-import --lib <dir> <file>` | імпортувати пакет у бібліотеку-теку (для тестів merge) |
| `synth-corpus --out <dir> --tracks N --seed S` | синтетичні "музичні" треки (гармонічні ноти, ритм, шум) для CI |
Формат `report.json` — стабільний (версіонований), копіюється в `docs/PERF.md`.

---

## 18. Тести (обов'язкові)
- **Unit:** ресемплер (sweep-синус: придушення дзеркал ≥ 80 дБ), STFT (синус → очікуваний бін), вибілення, піки (синтетична сітка, плато), pack/unpack хешів, golden-хеші, блоб/індекс round-trip, **псування байтів → виявлення**, секційна збірка ≡ наївна збірка (proptest), матчер (відомий зсув; випадковий негатив), repeat-guard (матриця §8.6), `name_norm` кирилиця ("Привіт"≡"привіт"), `name_sort` ("Track_2" < "Track_10"), селектори, міграції.
- **Індекс:** `MemIndex` ≡ `MmapIndex` (property-тест: однакові `lookup` на випадкових даних і після секційної збірки).
- **Автомат слухання з інжектованим годинником:** пауза/`MicOff`/`MicOn` у правильні моменти, `pause_s=0`, auto-stop, `degraded`, придушення повтору.
- **Черга:** скасування посеред файлу, пауза, помилка одного ≠ зупинка, паніка воркера ізольована, відновлення (drop engine → reopen → стан узгоджений), `E_STORAGE_FULL` → пауза.
- **Пакети:** round-trip (export → import у порожню бібліотеку → `eval` дає той самий recall); merge не дублює треки за `content_hash`, а додає наявні в цільову бібліотеку; імпорт без `collection_id` створює нову бібліотеку з правильною назвою (суфікси при збігу), а при повній невдачі — не створює; повторний імпорт ідемпотентний; `E_PACK_INCOMPATIBLE` не змінює даних; пошкоджений zip/CRC/заголовок блоба → `E_PACK_CORRUPT`; zip-slip (`../x`) ігнорується; перепривʼязка джерела після імпорту (додаємо MP3 з тим самим іменем/розміром); **кросплатформа:** пакет, зібраний на x86_64, коректно розпізнає на aarch64/armv7 (00 §14).
- **Бібліотеки:** CRUD і валідація назв (кирилиця, регістр, ліміти, `E_NAME_EXISTS`); `exclusive_count` для пісень у кількох бібліотеках; `collection.delete` обох режимів (у `with_tracks` пісні з інших бібліотек лишаються; блоби видаляються після коміту; відкат при збої); `add_tracks`/`remove_tracks` ідемпотентні й не міняють `library_rev`; `Selection.all_matching.collection_id`; імпорт у бібліотеку для нових/наявних за `uri`/перепривʼязаних; експорт бібліотеки містить **лише** її пісні та `skipped_not_compiled`; індекс не залежить від бібліотек (однаковий `eval` до/після видалення бібліотеки в режимі `collection_only`).
- **Стійкість декодера:** ≥ 1000 мутацій тестового MP3 (обрізання, випадкові байти, нулі, величезний ID3) — без паніки/зависання (таймаут на кожну).
- **Інтеграція (десктоп):** 1000 синтетичних треків → компіляція → індекс → `eval`; kill-тест посеред черги.
- **Продуктивність (criterion):** компіляція 4-хв треку, `push` 100 мс аудіо, `lookup`, оцінка на 1000 треків; пороги з 00 §12 — як попередження CI, жорстка відмова при > 2× перевищенні. Пороги — для класу A (00 §12); для класу B (Android 9–10 / `armeabi-v7a`) допускається ×2.
- Індексний рідер generic над `&[u8]` (тестується на `Vec<u8>` без mmap).

---

## 19. Критерії завершення для Rust
- [ ] `cargo test`, `clippy -D warnings`, `fmt --check` зелені; немає `unwrap/expect/panic` у не-тестовому коді.
- [ ] Метрики 00 §14 виконані в `eval`/`eval-fp`; параметри заморожені в `params.rs`, `ALGO_VERSION=1`.
- [ ] Бюджети 00 §12 виміряні, результат у `docs/PERF.md`.
- [ ] Усі команди й події 00 §8 реалізовані і пройшли contract-тести на спільних JSON-фікстурах.
- [ ] Відновлення після kill на кожному етапі конвеєра (файл/БД/індекс) перевірено.
- [ ] Пакети: експорт/імпорт (merge, ідемпотентність, сумісність, безпека архіву) і CLI `pack`/`pack-info`/`pack-import` реалізовані та протестовані; кросплатформна еквівалентність відбитків ≥ 98 % спільних хешів.
- [ ] Бібліотеки (колекції): команди `collection.*`, `collection_id` у `library.list/stats/import`, `Selection`, пакети з `collection_id`/створенням бібліотеки — реалізовані й протестовані; індекс і матчер від бібліотек не залежать.
- [ ] `cargo deny check` і `clippy` (`disallowed-types`) зелені; release-профіль за §1.1; unstripped `.so` архівується.
- [ ] `.so` проходить перевірку 16 KB і працює на `arm64-v8a` (I-19; інші ABI не збираються).
