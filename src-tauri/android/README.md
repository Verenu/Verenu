# Verenu Android native sources

This directory holds Verenu's Android-specific code. Everything portable
(pipeline, providers, SQLite, sync, settings) stays in shared Rust and is
documented in `docs/ANDROID.md` — this directory is ONLY what the OS requires:

| Path | What |
| --- | --- |
| `kotlin/com/verenu/app/VerenuAccessibilityService.kt` | IME/focus detection, overlay lifecycle, insertion, Keystore sync |
| `kotlin/com/verenu/app/VerenuOverlayView.kt` | Native dictation pill (desktop pill visual parity, touch-sized) |
| `kotlin/com/verenu/app/VerenuPillPlacement.kt` | Pill position names, snap-on-drop rules (mirrors `ANDROID_PILL_POSITIONS`; unit-tested) |
| `kotlin/com/verenu/app/VerenuDictationService.kt` | Microphone-type foreground-service holder (Rust/cpal captures) |
| `kotlin/com/verenu/app/VerenuBridge.kt` | Authed loopback client for `src-tauri/src/android/bridge.rs` |
| `kotlin/com/verenu/app/VerenuDictateActivity.kt` | Exported sheet that dictates for another app: approval, recording, result |
| `kotlin/com/verenu/app/VerenuCaller.kt` | Which app asked, from Android, and the digest its grant is stored under |
| `kotlin/com/verenu/app/VerenuDictateContract.kt` | Actions, extras and result codes that other apps rely on |
| `kotlin/com/verenu/app/VerenuKeystore.kt` | `EncryptedSharedPreferences` (Android Keystore) credential store |
| `kotlin/com/verenu/app/VerenuUpdatePolicy.kt` | Package, signer, and version-code checks for update APKs |
| `kotlin/com/verenu/app/VerenuUpdateJob.kt` | Daily update check while the app is closed, its notification, and cleanup after an update |
| `kotlin/com/verenu/app/VerenuUpdaterPlugin.kt` | Tauri commands for install permission and Android installer handoff |
| `res/xml/accessibility_service_config.xml` | Accessibility-service declaration |
| `res/values/verenu_strings.xml` | Service, notification and dictation sheet strings |
| `res/layout/verenu_dictate.xml`, `res/values*/verenu_dictate.xml` | The dictation sheet and its light and dark colors |
| `AndroidManifest.snippet.xml` | Permissions, services and the dictation activity merged into the generated manifest |

## Deliberate constraints

- **Separate service and WebView integration.** Long-lived accessibility and
  microphone services use Android APIs and the token-authenticated loopback
  bridge (`VerenuBridge.kt` ↔ `bridge.rs`), so they keep working when the
  WebView is dead. Operations initiated from the WebView use Tauri's Android
  `Plugin`/`Invoke` APIs; `VerenuUpdaterPlugin.kt` uses this adapter for install
  permission and the package-installer handoff.
- **No audio capture in Kotlin.** `cpal` (AAudio backend) captures in Rust;
  the foreground service only holds mic priority and process liveness.
- **`src-tauri/gen/` stays gitignored.** Nothing here is edited into
  generated output by hand — `scripts/android-sync.mjs` installs it.

## Installing into a generated project

```powershell
# one-time per machine: Android SDK 34, JDK 17, Rust android targets
node scripts/android-sync.mjs
# then:
npx tauri android build   # or open gen/android in Android Studio
```

The script runs `tauri android init` when needed, copies these sources and
resources, merges the manifest snippet, and pins `minSdk 26` +
`security-crypto` in the app module. It is idempotent and fails loudly if a
generated anchor it patches is missing (pin the Tauri CLI in package.json).

## Insertion regression tests

`android:sync` also copies `tests/` into the generated app's unit-test sources.
After syncing, run these from `src-tauri/gen/android`:

```bash
./gradlew :app:testUniversalDebugUnitTest -x rustBuildUniversalDebug
```

The insertion tests cover delayed editor updates, five-second Android IPC
timeouts, failed refreshes, repeated text, and editor rewrites. A failed or
timed-out readback must stop further mutations, because the first edit may
already have succeeded.

Focus-package tests cover System UI privacy indicators, keyboard windows,
launcher search fields, and real app changes. Window-event package hints must
not override a currently focused editable app field.

Edit tests cover advertised field length limits, selection replacement, exact
boundaries, and UTF-16 lengths. Oversized edits must copy the full dictation
without partially changing the field.
Samsung launcher search needs a 100-unit fallback for its specific resource ID:
on the tested One UI device it reports no limit but silently truncates longer
edits. Other fields without advertised limits remain unrestricted.

## First-SDK-build verification checklist

The environment that authored this code has no Android SDK, so these
call-sites must be eyeballed against compiler errors on the first real build:

1. `softKeyboardController` + `addOnShowCallback`/`addOnHideCallback` (API 33+,
   `VerenuAccessibilityService.armImeCallbacks`) — callback interface names.
2. `EncryptedSharedPreferences.create` + `MasterKey.Builder` signatures
   against the pinned `security-crypto` version.
3. `startForeground(id, notification, FOREGROUND_SERVICE_TYPE_MICROPHONE)` and
   the `FOREGROUND_SERVICE_MICROPHONE` manifest permission (targetSdk 36).
4. `TYPE_ACCESSIBILITY_OVERLAY` layering over Gboard/Samsung Keyboard on a
   real device (emulator IME behavior differs).
5. `filesDir/android_bridge.json` path agreement with Tauri's app-data dir
   (the client already tries two candidates; add more if needed, never widen
   permissions).
