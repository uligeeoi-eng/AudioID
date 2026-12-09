# Відповідність 00 / 01

✅ зроблено й перевірено на JVM (56 тестів) · 🟡 зроблено, але Compose-код не збирався (немає Android SDK) · ❌ не зроблено · ⚠ свідоме відхилення

| Вимога | Стан | Де |
|---|---|---|
| 00 §8.6 `CoreApi / CoreResult / CoreEvent / CoreStartup` | ✅ | `api/CoreApi.kt` |
| 00 §14 L2 контракт-фікстури (команди, події, типи) | ✅ | `docs/contract-fixtures` — складені зі специфікації; `ContractFixturesTest` перевіряє Fake **і** моделі UI |
| 00 §8.2 моделі з `fromJson` (толерантні до зайвого/відсутнього) | ✅ | `ui/model/*` |
| 00 §8.2 `Selection` (ids / all_matching + except_ids) | ✅ | `model/Selection.kt` |
| 00 §8.5 усі коди, `E_STATE.reason`, спільний текст для internal-групи | ✅ | `i18n/ErrorCodes.kt`, `strings.xml`, тести |
| 01 §2/§4 `AppStore`: події→стан, `seq`-розрив→resync, `ON_START`-resync, app-scope | ✅ | `store/AppStore.kt` |
| 01 §4 швидкі потоки поза `AppState` | ✅ | `latest()` у листових composable |
| 01 §7.1 `PageCache` (100/8/≤2/без дублів/відкидання застарілих/stale-revalidate) | ✅ | `store/PageCache.kt` |
| 01 §7.1 `PagedLazyList` (Long-ключі, скелетони, помилка з «Повторити») | 🟡 | `components/PagedLazyList.kt` |
| 01 §6 ViewModel-и, «Назад», вибір «усі за фільтром крім…» | ✅ | `screens/*/…ViewModel.kt` |
| 01 §6 екрани за поведінкою плану (тексти, команди, стани) | 🟡 | `screens/*` |
| 01 §6.5 Історія: лише назва і час; тап лише з `track_id` | 🟡 | `HistoryScreen.kt` |
| 01 §6.4 Слухання: `index.progress`, рівень −90…0 дБ, клієнтський відлік паузи, картка degraded | 🟡 | `ListenScreen.kt` |
| 01 §6.2 додавання: «Додати файли/папку» (+ підказки Android), без вибору призначення в «Усі пісні», без автозапуску черги | 🟡 | `LibraryScreen.kt` |
| 01 §5 глобальні банери за таблицею (`warnings.W_*` з діями) | 🟡 | `screens/Banners.kt` |
| 01 §5 екран помилки старту: код + «Експортувати журнал» + «Закрити» | 🟡 | `AudioIdRoot.kt` |
| 01 §7.2 снекбар: ≤3 у черзі, 4 с, liveRegion, «Повторити» лише для retryable | 🟡 | `AudioSnackbars.kt` |
| 01 §8 тексти (статуси, причини, помилки, плюральні форми не за локаллю) | ✅ | `i18n/*`, `strings.xml` (341) |
| 01 §8 жодних зашитих рядків в UI | ✅ | `ResourcesTest` |
| 01 §9 `Formatters` | ✅ | `format/Formatters.kt` |
| 01 §11 `FakeCoreApi` + сценарії + `mock/perm/latencyMs/seed` | ✅ | `src/debug` |
| 01 §12 JVM-тести, `ArchitectureTest` (заборонені імпорти) | ✅ | `src/test` |
| 01 §10 доступність (cd, 48dp, liveRegion, `collectionItemInfo`, `stateDescription`, sp) | 🟡 | закладено; на пристрої не перевірялось |
| ⚠ Нижня панель з 3 місць (Бібліотека · Слухання · Налаштування) замість 5 вкладок | 🟡 | за макетом: Компіляція — з Бібліотеки, Історія — зі Слухання, «Головна» — зведення в Слуханні |
| ⚠ Корінь Бібліотеки — список бібліотек (замість перемикача-шита зверху) | 🟡 | за макетом; лічильник «N пісень · M готово» збережено |
| ⚠ «Перевірити файли» і «Знайти дублікати» — у меню «+», не в окремому ⋯ | 🟡 | щоб не міняти шапку макета |
| 01 §3 палітра: графіт і бірюза, окремі `ok`/`warn`/`err` (2026-12-08, замість палітри макета) | 🟡 | `theme/Color.kt`, `res/values*/shell_colors.xml` |
| 01 §3 правила проти шаблонного вигляду (шкала радіусів, єдина висота 48 dp, без плиток-іконок у рядках, без декоративного ореолу, без «Порожньо») | 🟡 | `theme/Shape.kt`, `components/Basics.kt`, `LibraryScreen.kt`, `ListenScreen.kt` |
| ⚠ Шрифт Geologica (variable, OFL) з макета: усі стилі Material 3 через `AudioTypography` | 🟡 | `theme/Type.kt`, `res/font/geologica.ttf`, `assets/licenses/Geologica-OFL.txt` |
| 01 §6.2 таблиця для ширини ≥ 720 dp (планшет) | ❌ | лише телефонний макет |
| 01 §11 debug-панель «емулювати подію» | ❌ | є хук `FakeCoreApi.emit(...)` |
| 01 §12 Compose UI-тести, скріншот-тести | ❌ | потрібен Android SDK/емулятор |
| 01 §6.6 слайдер `memory.limit_mb` (0 = авто, 256…межа з `ranges`, крок 64 МБ, підпис і підказка) | 🟡 | `screens/settings/SettingsScreen.kt` (`MemoryRow`), `model/Settings.kt` |
| `CoreApiImpl`, JNI, SAF, сервіс, сповіщення | ❌ | це 02/03 |
