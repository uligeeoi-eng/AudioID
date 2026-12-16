# Підключення UI до ядра (02) і до Kotlin-shell (03)

**Важливо про джерело правди.** Мені передано лише 00 і 01; файлів 02 (Rust-ядро) та 03 (Kotlin-shell) я не бачив. Тому стик звірено **з 00 §8** (там описано протокол, який реалізують обидві сторони). Практичний наслідок: UI-модуль перевірено проти **спільних фікстур** `docs/contract-fixtures/*.json`, складених зі специфікації 00, а не проти коду 02/03. Ці самі файли мають проходити Rust (02) і `CoreApiImpl` (03). Якщо 02/03 розходяться з 00, виграє 00 (так сказано в плані), а фікстури покажуть розбіжність.

UI залежить **лише** від `com.audioid.app.api.CoreApi` (00 §8.6) — ні від Rust, ні від JNI, ні від SAF, ні від сервісу. Це перевіряє `ArchitectureTest`.

## 1. Для 02 (Rust-ядро)
1. Відповіді на команди — рівно за `docs/contract-fixtures/<cmd>.json` (`cases[].ok` / `cases[].err`).
2. Події — за `docs/contract-fixtures/events.json` (`reliable=true` ⇒ `seq>0`, послідовний; інакше `seq=0`).
3. Правила порівняння структури — `docs/contract-fixtures/README.md` (ключі з `?` необов'язкові, `null` = будь-який тип, `by_status` — вільна мапа).
4. Не змінюйте форми без зміни 00 і фікстур; UI толерантний до зайвих полів у `fromJson`, але `ContractFixturesTest` (на боці Fake) суворий.

## 2. Для 03 (Kotlin-shell)
1. **`CoreApiImpl : CoreApi`** — обгортка над JNI:
   - `call(cmd, args)` → `CoreResult.Ok/Err` (не кидає, окрім `CancellationException`); `E_TIMEOUT_UI` створює сам shell (00 §8.6).
   - `events: SharedFlow<CoreEvent>` — надійні події (`seq>0`) по порядку, без злиття, + Kotlin-події з `seq=0` (`perm.changed`, `app.navigate`, `system.warning` від Kotlin).
   - `latest(name): StateFlow<CoreEvent?>` — `queue.state`, `queue.progress`, `listen.state`, `listen.level`, `index.progress`, `import.progress`, `pack.progress`.
   - `startup: StateFlow<CoreStartup>` — `Starting → Ready | Failed(code, message)`.
2. **Application**: `AppStore(api, appScope)` + `store.start()` як найраніше (до Activity), щоб надійні події не губились.
3. **Activity**: `setContent { AudioIdRoot(store, onCloseApp = { finish() }) }`. `ON_START → store.onActivityStart()` робиться всередині `AudioIdRoot`.
4. Тап по сповіщенню → `events.emit(CoreEvent("app.navigate", 0, now, {"screen":"history"}))`; `"home"` відображається на екран «Слухання».
5. `perm.request`, `app.open_system_settings`, `library.pick`, `pack.*`, `backup.*` виконує Kotlin-сторона (SAF, runtime-дозволи); UI лише викликає команди й показує результат.
6. Debug-підміна ядра (01 §11, 03 §11): у debug `MainActivity` викликати `FakeFromIntent.create(intent, assets, scope)`; якщо повернув не `null` — використати його замість `CoreApiImpl`. Параметри: `--es mock <сценарій>` `--es perm granted|denied|blocked` `--ei latencyMs N` `--el seed N`. Без shell: `DebugActivity` (приймає ті самі).

## 3. Gradle (версії — з `libs.versions.toml`, 03 §1)
```kotlin
android { sourceSets { getByName("debug") { assets.srcDir("src/debug/assets") } } }
dependencies {
    implementation(platform("androidx.compose:compose-bom:<bom>"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.activity:activity-compose:<v>")
    implementation("androidx.core:core-ktx:<v>")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:<2.7+>")     // LifecycleEventEffect, collectAsStateWithLifecycle
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:<2.7+>")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:<v>")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")   // справжній org.json для JVM-тестів (в android.jar він «не замокований»)
}
```
Тести: `./gradlew :app:testDebugUnitTest :app:testReleaseUnitTest`. Тести, що потребують `FakeCoreApi` (`src/debug`), лежать у `src/testDebug`, решта в `src/test` і працюють в обох варіантах. Контракт-тест читає `../../docs/contract-fixtures` відносно модуля `android/app`.

## 4. Команди та події, які використовує UI
Команди: `app.hello, app.snapshot, app.open_system_settings, perm.request, settings.set, library.pick, library.list, library.get, library.stats, library.remove, library.scan_sources, library.scan_duplicates, collection.list/create/rename/delete/add_tracks/remove_tracks, queue.add/start/pause/resume/cancel/remove/retry_failed, listen.start/stop, index.rebuild, history.list/delete/clear, backup.export/import, pack.export/import, diag.info, diag.export_logs`. `settings.get` UI не викликає (значення, межі й дефолти приходять у `app.snapshot` і `settings.changed`), але фікстура й Fake її мають. Внутрішні команди §8.3a (`library.import`, `pack.export_to_fd`…) UI не викликає, Fake відповідає на них `E_UNKNOWN_CMD`.
Події: `library.changed, collection.changed, history.changed, settings.changed, system.warning, perm.changed, listen.match, queue.item, queue.finished, app.navigate` (у `AppStore`); latest: `queue.state, listen.state` (у `AppStore`), `queue.progress, listen.level, index.progress, import.progress, pack.progress` (лише в листових composable).

## 5. Що у 00 не зафіксовано — узгодити між 01/02/03
1. `app.snapshot.settings` — форма не задана; у фікстурі це `{values, defaults, ranges}` як у `settings.get` (UI приймає і голу мапу значень).
2. `settings.ranges[key]` — `{min,max}` (UI приймає й `[min,max]`).
3. `history.score` / `listen.match.score` — за 00 це **голоси для діагностики**, не відсотки: UI їх не показує (історія — лише назва і час). Впевненість — тільки `ListenState.confidence` 0..1.
4. `library.pick` не повертає id доданих, тому «Скомпілювати додані» використовує `queue.add{all_matching:{statuses:["new"]}}`. Автозапуск черги після додавання **не** робиться (за 01 §6.2 користувач сам тисне «Компілювати»).
5. `E_STATE.details.reason` ∈ `not_charging | not_visible | fgs_not_allowed | collection_limit | slot_limit` — для кожного є текст; інше значення → «Зараз ця дія недоступна».
