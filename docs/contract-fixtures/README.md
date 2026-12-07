# Контракт-фікстури (00 §8, §14 L2)

Спільні для Rust (02), `CoreApiImpl` (03 §5/§14) і `FakeCoreApi` (01 §11). Складені **зі специфікації 00 §8.2–§8.4**, не з реалізації.

- `<cmd>.json` — `{cmd, cases:[{name, args, ok | err, scenario?}]}`.
  `ok` — `data` відповіді; `err` — `{code, retryable, details}`.
  `scenario` (необов'язково) — умови, за яких кейс відтворюється у `FakeCoreApi` (`perm`, `tracks`, `pack_error`…); реалізації Rust/Kotlin готують еквівалентний стан самі.
- `events.json` — `{event: {reliable, kotlin?, data}}`; `reliable=true` → `seq>0`, інакше `seq=0`.
- `types.json` — зразки спільних типів (`TrackRow`, `CollectionRow`, `QueueState`, `ListenState`, `HistoryRow`, `Selection`).

## Правила порівняння структури (тест `ContractFixturesTest`)
- Об'єкти: множина ключів збігається. Ключ з `?` наприкінці (`"message?"`) — необов'язковий.
- Типи: `string | number | boolean | object | array`. Значення `null` у фікстурі або у відповіді — «будь-який тип» (nullable-поле).
- Масиви: порівнюється форма першого елемента (порожній масив у відповіді допустимий).
- `err`: збігається `code`.

## Припущення, яких 00 прямо не фіксує (узгодити між 01/02/03)
1. `app.snapshot.settings` = та сама форма, що `settings.get` (`{values, defaults, ranges}`).
2. `settings.ranges[key]` = `{min, max}` лише для цілих налаштувань (UI також приймає `[min,max]`).
3. `listen.match.score` / `history.score` — **кількість голосів (діагностика)**, не відсотки; UI його не показує. Впевненість — лише `ListenState.confidence` 0..1.
4. `library.pick`/`pack.import` відповіді — рівно за таблицею 00 §8.3.
