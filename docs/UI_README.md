# AudioID — UI (Jetpack Compose), готовий до підключення до 02 і 03

HTML у цьому пакеті немає: HTML-файл був лише макетом вигляду; увесь UI — Kotlin/Compose.

- `INTEGRATION.md` — що реалізувати в 02/03 і як підключити (Gradle, `CoreApiImpl`, debug-підміна ядра).
- `CONFORMANCE.md` — що з 00/01 зроблено, що ні, і свідомі відхилення.
- `docs/contract-fixtures/` — спільні JSON-фікстури протоколу (команди, події, типи) зі специфікації 00; їх мають проходити Rust і `CoreApiImpl`.
- `android/app/src/main` — `api/` (контракт), `ui/` (UI), `res/`.
- `android/app/src/debug` — `FakeCoreApi`, сценарії, `DebugActivity`, `FakeFromIntent`.
- `android/app/src/test` — 56 JVM-тестів.
