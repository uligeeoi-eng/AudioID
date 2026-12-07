# AudioID — Android shell (file 03)

Scope: everything that touches Android on behalf of the Rust core — JNI bridge, command routing, SAF import/export,
microphone pipe, foreground services, notifications, permissions, logs. No domain logic (see `docs/DECISIONS_LOG.md`).

```
./gradlew :app:testDebugUnitTest -PskipRust     # JVM tests, no NDK needed
./gradlew :app:assembleDebug                    # runs cargo-ndk (needs ../rust); add -PskipRust to skip
./gradlew checkManifestPermissions checkElfAlignment
./gradlew :app:connectedDebugAndroidTest        # device/emulator
```
First run: `gradle wrapper --gradle-version 8.14.2` (the wrapper jar is not in the archive). Open items: `docs/BACKLOG.md`.

## Integration points (what the other parts must know)

**UI (file 01)** — talks to the shell only through `com.audioid.app.api.CoreApi` (`AppGraph.coreApi`).
- The real UI (file 01, package `ui/`) is merged in. The shell touches `ui` in exactly two places: `AppGraph.store` (`AppStore(coreApi, appScope)`, started in `AudioIdApp` before the core) and `MainActivity.setContent { AudioIdRoot(AppGraph.store, onCloseApp = { finish() }) }`. UI docs: `docs/UI_README.md`, `docs/UI_INTEGRATION.md`, `docs/UI_CONFORMANCE.md`.
- The shell owns: `app.navigate`, `perm.changed`, shell `system.warning`, `import.progress` (scanning/staging/adding) — all delivered through `CoreApi.events` / `latest()`.
- `ArchitectureTest` fails if `ui` imports anything but `api`.

**Rust (file 02)** — JNI contract, class `com.audioid.app.nativebridge.NativeCore` (a Kotlin `object`, methods are *instance* methods → `jobject` as 2nd argument), library `libaudioid_jni.so`:

| Kotlin | JNI symbol suffix | JVM descriptor |
|---|---|---|
| `nInit(configJson, host)` | `_nInit` | `(Ljava/lang/String;Lcom/audioid/app/nativebridge/HostCallbacks;)I` |
| `nCall(requestJson)` | `_nCall` | `(Ljava/lang/String;)Ljava/lang/String;` |
| `nPush(pcm, len, monoMs)` | `_nPush` | `([SIJ)I` |
| `nTick(monoMs)` | `_nTick` | `(J)I` |
| `nShutdown()` | `_nShutdown` | `()V` |
| callback `openFd(uri)` | — | `(Ljava/lang/String;)I` on `HostCallbacks` |
| callback `onEvent(json)` | — | `(Ljava/lang/String;)V` on `HostCallbacks` |

`nInit` config keys: `data_dir, app_version, abi, api_level, low_ram, log_level, debug`. Directives: 0 NONE, 1 MIC_OFF, 2 MIC_ON, 3 STOP.
Build: `cargo ndk … -o android/app/src/main/jniLibs build --release -p audioid-jni` is run by the Gradle task `buildRust` (working dir `../rust`).

**Shared repo files** — `docs/contract-fixtures/*.json` is wired into the unit-test classpath (B-003); `docs/{DECISIONS_LOG,BACKLOG,CHANGELOG_CONTRACTS}.md` follow 00 §13 (merge, do not overwrite, when other parts add theirs).

## Status against 03 §15 (Definition of done)
| Item | State |
|---|---|
| Manifest exactly per §3, no INTERNET, `allowBackup=false` | done; enforced by `checkManifestPermissions` + `ArchitectureTest` |
| All version differences in `ApiCaps` | done; enforced by `ArchitectureTest` (no `SDK_INT` elsewhere) |
| Router covers every 00 command; internal ones refused | done; JVM-tested against the 00 table |
| `CoreApiImpl` per 00 §8.6; ui↔shell only via `api`; no WebView | done; `ArchitectureTest` |
| pack/backup through SAF fd, `collection_id`/`selection` untouched | done in code; device test pending (B-004) |
| Grants released on remove/delete/failed import | done in code; device test pending (B-004) |
| Recognition notification = title only | done; JVM + instrumented test |
| `.so` 16 KB alignment, R8 keep rules | tasks/rules in place; need the real `.so` (B-008) |
| Contract tests on JSON fixtures | fixtures present (`docs/contract-fixtures`, 44 files) and used by the UI-side `ContractFixturesTest`; shell-side test pending (B-003) |
| Compiles/lints on a real toolchain | **not verified here** (B-001) |
| Device tests, manual matrix §12, 8 h soak | pending (B-004, B-005) |
