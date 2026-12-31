# Verenu on Android

Verenu Android is a first-class platform in the same Tauri 2 + Svelte 5 +
TypeScript + Rust codebase — not a separate clone. This document maps what is
shared, what is Android-specific, and how to build it.

## Architecture

```
┌─ Svelte frontend (shared, adaptive shell) ──────────────┐
│ App.svelte + width-class shell │ MobileNav │ Setup wizard │
│ Settings · Contexts · History · Insights (parity)        │
└────────────── Tauri commands / events ───────────────────┘
┌─ Rust backend (shared pipeline) ─────────────────────────┐
│ pipeline · api/providers · cleanup · dual transcription  │
│ snippets · vocabulary · contexts · SQLite · sync         │
│ android/ : overlay logic · bridge · Keystore cache       │
└─── loopback bridge (127.0.0.1, token-authed) ────────────┘
┌─ Kotlin (OS-required only) ──────────────────────────────┐
│ AccessibilityService · overlay pill · FGS mic holder     │
│ EncryptedSharedPreferences (Keystore) · bridge client   │
└──────────────────────────────────────────────────────────┘
```

### Reused unchanged

Dictation pipeline orchestration, cloud transcription + cleanup providers,
prompt assembly, dual-model transcription + reconciliation, fallbacks, cleanup
cache, snippets, personal dictionary, Contexts, history/SQLite, insights,
import/export, and LAN sync (`mdns-sd`, `rustls`) are the same code on all
platforms. Platform differences sit behind `#[cfg(target_os = "android")]`
branches and the `src-tauri/src/android/` module — Windows/macOS paths are
untouched.

For device sync setup, see [the Tailscale and multi-device guide](lan-sync.md#setup).
Android uses the same paired TLS transport and merge engine. Keep the app open
while syncing; Android can suspend background apps. Nearby Wi-Fi discovery
holds a multicast lock while the activity is visible, and releases it on stop.

### Android-specific

| Area | Implementation |
| --- | --- |
| Keyboard detection + overlay | `VerenuAccessibilityService` (`src-tauri/android/kotlin/…`); `TYPE_ACCESSIBILITY_OVERLAY`, keyboard- or screen-anchored, `FLAG_NOT_FOCUSABLE` |
| Recording trigger/stop/retry | Loopback bridge `POST /v1/recording/*` → existing `commands::recording` entry points |
| Text insertion | `ACTION_SET_TEXT` + cursor restoration; clipboard + `ACTION_PASTE` fallback; ack drives pill/diagnostics |
| Credentials | Kotlin `VerenuKeystore` (durable) + Rust memory-only cache; `android_keystore_save` stages rotations |
| Audio capture | Rust `cpal` (AAudio); Kotlin foreground service (microphone type) holds priority/liveness |
| Dictation for other apps | `VerenuDictateActivity`, exported, started for a result; see [below](#dictation-for-other-apps) |
| Permissions onboarding | `AndroidPermissionsStep` + `android_*` commands; rationale matches Rust strings |
| Adaptive shell | Width classes (600/840dp) in `src/lib/android/viewport.ts` + `App.svelte`; phone layout in `src/lib/phone/`; safe-area edge-to-edge |
| Local AI | On-device speech and cleanup on Android 9+, with bundled inference runtimes and downloaded model weights |

## The overlay

- Appears while an IME keyboard is visible over an editable field. During an
  active dictation it stays available as a docked recorder when the keyboard
  closes, then returns to the keyboard when it reopens.
- Never steals focus (`FLAG_NOT_FOCUSABLE` + `FLAG_NOT_TOUCH_MODAL`) and never
  replaces the keyboard — it is not an IME.
- The pill is one capsule drawn with twelve strokes that change shape: a
  microphone at rest, voice bars, a busy mark, a check. Its only text
  is the name of a device that keeps the phone quiet. While you dictate it opens
  to show a cancel cross and a check. On the left and right edges it stands upright.
- Tap to start and tap the check to finish. Or hold it still, talk, and let go.
- Move it with a drag. If the thumb moves within 0.6 seconds of a hold, the drag
  wins and that short recording is dropped. Later than that, the pill comes along
  while you talk, letting go finishes the dictation, and the pill goes back.
- Drag it into the bottom quarter of the screen and a gray area says "Release to
  hide for 15 minutes". Letting go there during a dictation also cancels it. A
  pill that already sits that low has to be pulled further down first. Home then
  shows when the pill comes back, with a **Show pill** button.
- Cancelling goes straight back to the microphone. The recording can still be
  continued from Home.
- An error is a red mark on the pill, then a retry arrow, and a notification with
  the reason and **Try again**. Both leave after 6 seconds. Without notification
  permission the reason is a toast.
- While another device keeps the phone quiet, the pill shows a speaker with a cross.
  Without a keyboard it says "Muted by" and the name for two seconds at the dock
  position, or where a pill with a fixed position always is, and then folds to the mark. With a keyboard it sits beside the
  microphone, which still dictates. A tap turns the sound back on for the rest of
  that dictation (`POST /v1/unmute`). The name is `mutedBy` in the bridge state. It
  shows only while `VerenuAudioMute` really holds the media volume, and never on the
  lock screen.
- Settings -> General -> Pill position has these choices:
  - **On the keyboard's mic button** (`android_pill_cover_keyboard_mic`, the
    default) for keyboards that have one. Other keyboards use the saved position.
  - **Where I drop it**, saved as `free:<x>,<y>` with each value from 0 (left,
    top) to 1, so it fits any screen size. One of them is always an edge.
  - **Next to the text field** (`field`, the default position): above the field,
    or below it when there is no room, and never over the keyboard. It stays at
    the right side of the screen, or at the left for a field in the left half.
  - Above the keyboard on either side, eight places along the edges of the
    screen, or under the camera hole.
- The pill never rests in the middle of the screen, where it would look like it
  floats over the app. Letting go sends it to the nearest edge, and a throw sends
  it to the edge it was thrown at. That saves **Where I drop it**. A move shorter
  than 40 dp goes back, and dropping it on the keyboard's mic button puts it on
  that button again. It saves through
  `POST /v1/pill/position`, and Settings refreshes on the
  `verenu:android-pill-position-changed` event and whenever the app returns to
  the foreground.
- Settings -> General -> Pill position without a keyboard (`android_pill_dock_position`,
  default bottom center) is where a pill that follows the keyboard rests when a
  dictation outlives it.
- The pill moves with springs that start from its current speed, so a throw, a new
  text field, or a keyboard never makes it stop and start again. It comes in from
  its edge and leaves as soon as the keyboard starts to slide away.
- From Android 13 the pill's window keeps one size and only the capsule takes
  touches. Older versions resize the window, which can show one wrong frame.
- The service keeps the last reported placement in its own preferences, applies
  it before the first poll, and re-reads the backend whenever the keyboard
  opens, so a restart or a stale poll never places the pill with old settings.

## Permissions

| Permission | Why | Without it |
| --- | --- | --- |
| Microphone (`RECORD_AUDIO`) | Capture dictation audio | Cannot dictate (onboarding blocks) |
| Accessibility service | See keyboard state, show the pill, insert text, per-app Context labels | Cannot dictate (onboarding blocks) |
| Battery exemption | OEM killers cut background audio | Recordings may stop mid-sentence (warned, not blocked) |
| Notifications (`POST_NOTIFICATIONS`, 33+) | Recording indicator + shade Stop, update notice | Indicator hidden (warned, not blocked), and updates only show inside the app |
| Install unknown apps (`REQUEST_INSTALL_PACKAGES`) | Open Android's installer with a downloaded update | Verenu cannot update itself |

Revocation at runtime clears in-memory keys and re-opens onboarding recovery
(`android_on_permission_revoked` → `verenu:android-permission-revoked`).

## Credentials

API keys rest **only** in `EncryptedSharedPreferences` (AES256-GCM,
AndroidKeyStore). Rust holds them in memory, populated at unlock
(`POST /v1/credential`) and on save (`android_keystore_save` → staged
rotation → single-delivery `GET /v1/keystore/pending`). Rust never writes a
secret to disk on Android and never logs one (lengths only). Fail-closed: a
broken device Keystore surfaces recovery instead of downgrading to plaintext.

## Loopback bridge

`src-tauri/src/android/bridge.rs` is the protocol source of truth: per-boot
256-bit token, `0600` connection file, `127.0.0.1`-only ephemeral port, one
request per connection. Endpoints are listed in the module docs; behavior is
pinned by `bridge.rs` unit tests (real TCP, run on desktop CI). Kotlin never
imports Tauri — the bridge works with the main activity dead.

## Dictation for other apps

Another app can start `VerenuDictateActivity` for a result. Verenu shows a small
sheet over that app, records while the sheet is visible, and returns the text in
the result. The text goes only to that app. Verenu does not paste or copy it.

### Call it

Declare the action, or Android 11 and later hide Verenu from your app:

```xml
<queries>
  <intent>
    <action android:name="com.verenu.app.action.DICTATE" />
  </intent>
</queries>
```

Then use the Activity Result API:

```kotlin
class NoteActivity : ComponentActivity() {
    private val dictate = registerForActivityResult(StartActivityForResult()) { result ->
        val text = result.data?.getStringExtra("com.verenu.app.extra.TEXT")
        if (result.resultCode == RESULT_OK && text != null) {
            insert(text)
        } else {
            showError(result.data?.getStringExtra("com.verenu.app.extra.ERROR"))
        }
    }

    private fun startDictation() {
        val intent = Intent("com.verenu.app.action.DICTATE").setPackage("com.verenu.app")
        try {
            dictate.launch(intent)
        } catch (_: ActivityNotFoundException) {
            showError("not_installed")
        }
    }
}
```

Your app does not need the microphone permission. Start the activity for a
result and do not add `FLAG_ACTIVITY_NEW_TASK`. Otherwise Verenu cannot tell who
asked and refuses.

Verenu also answers `RecognizerIntent.ACTION_RECOGNIZE_SPEECH`, so an app that
already uses the system speech dialog works unchanged. If another app on the
device also answers that action, Android asks the user which one to use.

### What comes back

On success the result code is `RESULT_OK`. The text is in
`com.verenu.app.extra.TEXT` and, as a list with one item, in
`RecognizerIntent.EXTRA_RESULTS`.

Otherwise `com.verenu.app.extra.ERROR` holds a code:

| Code | Result code | Meaning |
| --- | --- | --- |
| `permission_required` | `RESULT_CANCELED` | The user chose Not now |
| `cancelled_by_user` | `RESULT_CANCELED` | The user cancelled, left the sheet while it recorded, or turned the screen off |
| `revoked` | `RESULT_CANCELED` | The user removed your app's access |
| `too_short`, `too_quiet`, `no_speech` | `RESULT_NO_MATCH` | Nothing to transcribe |
| `capture_failed` | `RESULT_AUDIO_ERROR` | The microphone stopped working. Before Android 12 also when the recording ended without a tap on Stop. |
| `transcription_failed`, `internal` | `RESULT_SERVER_ERROR` | Verenu could not produce text |
| `busy` | `RESULT_CLIENT_ERROR` | A dictation is already running |
| `not_ready` | `RESULT_CLIENT_ERROR` | `com.verenu.app.extra.REASON` is `consent_required`, `not_configured` or `mic_unavailable` |
| `unauthorized` | `RESULT_CLIENT_ERROR` | Android did not say which app asked |
| `invalid` | `RESULT_CLIENT_ERROR` | Unknown action, or an extra that Verenu refuses |

A `RESULT_CANCELED` without data means that Android closed the sheet. The result
constants other than `RESULT_OK` and `RESULT_CANCELED` belong to
`RecognizerIntent`.

### Extras

| Extra | What Verenu does |
| --- | --- |
| `RecognizerIntent.EXTRA_PROMPT` | Shows it as one line of plain text, up to 120 characters, as something your app says |
| `RecognizerIntent.EXTRA_RESULTS_PENDINGINTENT` | Refuses the request with `invalid`. It would send the text somewhere other than the app the user approved. |
| Any other extra | Ignores it. Language, model and cleanup come from the user's Verenu settings. |

### Who is asking

- Android names the caller through `getCallingPackage()`, which is the app that
  receives the result. Verenu never takes a name from an extra. On Android 14 and
  later, if Android also reports a different app as the launcher, Verenu refuses.
- The first request from an app shows an approval with its icon, name and package
  name. The grant is tied to the package name and the signing certificate
  (SHA-256). An app with the same package name and another certificate, or with a
  rotated signing key, has to ask again.
- If the label could mislead, for example because it imitates Verenu, the sheet and
  the list show the package name instead.
- The app that starts an activity can choose its opening animation, even a nearly
  transparent one. The sheet asks for no animation, but Android 17 still plays the
  caller's. The protection is that the sheet ignores touches and does not record
  until Android reports that the opening ended.
- The approval also ignores touches while another window covers it and for 0.6
  seconds after it appears.
- Android 12 and later hide other apps' overlays over the sheet. Earlier versions
  cannot. There, a covered touch while recording cancels, and a recording that ends
  without a tap on Stop returns `capture_failed` and no text.
- Grants are in the same store as desktop app access, with kind `android_app` and
  only the `dictation` scope. They are listed under Settings > Integrations.
  Removing one cancels a recording that is running for it.

### While it records

Recording starts only when the sheet has finished opening, is resumed and has
window focus. The sheet
shows the app's name, the time, a level meter, Stop and Cancel for the whole
recording. Leaving the sheet, turning the screen off or destroying the activity
cancels and closes the microphone. After Stop the microphone is already closed,
so leaving the sheet then does not discard the text.

The recording uses the shared pipeline and the session in
`src-tauri/src/app_dictation/`, through `POST /v1/app-dictation/*` on the loopback
bridge. It never enters the insertion outbox, so the accessibility service cannot
paste it. If Verenu is not running, the sheet starts `MainActivity` in the
background first, and hands the saved provider keys to Rust itself, because the
accessibility service may be off.

### Why there is no RecognitionService

Android also lets an app offer speech recognition as a bound service
(`android.speech.RecognitionService`). Verenu does not. A service has no screen of
its own: it can identify the calling app, but it cannot ask the user to approve
that app, and it cannot guarantee that anything on screen names the app and offers
Stop while the microphone is open. A notification can be blocked or missed, and an
overlay needs an extra permission or the accessibility service. The activity
always has both, so it is the only way in.

## Local AI

Android uses the shared speech engines, Silero voice detection, and cleanup
pipeline. `scripts/android-sync.mjs` bundles checksum-pinned ONNX Runtime
1.24.3 and an NDK-built llama.cpp server for ARM64 and x86_64. Runtime code
ships inside the APK; only model weights are downloaded into private app storage.
Cleanup executes the packaged runtime from Android's native library directory.
The bundled cleanup runtime cannot be removed separately from the app.

Local AI requires Android 9 (API 28) or newer. Android 8 can still use cloud
providers. The capability check also verifies that both runtimes are present;
Settings and Setup hide local options when the installed build lacks them.

Every phone gets the same single local preset: Moonshine Tiny (English speech, about
31 MB) with Qwen 2.5 0.5B cleanup (about 430 MB). Devices with little memory offer
speech without AI cleanup. Larger cleanup models, including 1.5B, remain available
in Advanced Models.
Downloads require a connection; inference works offline afterward. The existing
memory policy controls unloading both engines.

For emulator pipeline checks, a debug APK can opt into `android-local-testing`.
Its `android_test_local_audio` command accepts bounded 16 kHz mono PCM WAV
fixtures and runs the production pipeline without inserting text. It requires
local speech and cleanup selections and empty cloud fallback lists. This feature
is rejected by release builds and is absent from ordinary debug APKs.

## Adaptive UI

Width classes follow the *window*, not the device: phones, tall/narrow
foldables, landscape, outer displays, unfolded Fold/Pixel Fold, tablets,
split-screen, and freeform windows all reclassify live (no restart, no state
loss). Compact and medium → the phone layout; expanded → rail + comfortable
multi-column (`shouldUseMultiPane` is available for list-detail views).
Expanded windows keep the sidebar rail. Android styling that both layouts share
lives in `src/mobile.css`, scoped to `.app[data-android='true']` so desktop is
untouched.

The phone layout lives in `src/lib/phone/` and `src/phone.css`, scoped to
`:root[data-phone='true']`:

- `PhoneShell` keeps one pane per tab mounted, so each tab keeps its place.
  `PhoneStack` opens a page over its list, or beside it on medium windows.
  `Dock` is the floating bar, and a page can put its main action above the tabs.
- Every popup is a sheet from the bottom that a finger can pull down. Closing
  goes through Escape, so one that is saving can still refuse.
- `back.ts` runs one step per back gesture: popup, page, Home, then it leaves the
  app. Popups are found by `aria-modal`, so a new one needs no extra code.
- `VerenuShell.kt` is the page's bridge to Android for back, touch feedback,
  sharing, the status bar color, and where the dictation pill is. Touch feedback
  uses the system's own effects, so the phone's setting decides.
- `scripts/touch-hover.mjs` limits every `:hover` rule to other layouts at build
  time, because a finger leaves a hover behind on what it tapped.
Safe-area insets, cutouts, gesture nav, and hinge half-open postures are
handled; `android:configChanges` (set by the Tauri template) keeps rotation
and folding from recreating the activity.

## Updates

Android uses the desktop updater: the same GitHub releases, channel setting, version
comparison, and checksum check in `src-tauri/src/api/updater.rs`.

- **Checks.** The app checks when it opens, every six hours while it is open, and when
  the network returns. `VerenuUpdateJob` also runs that check about once a day while the
  app is closed. Android picks the time and waits for a network. The job works without
  the accessibility service.
- **Notification.** A new version is announced once. Tapping the notification opens Home,
  where **Update Verenu** is waiting. A version the user dismissed is not announced.
- **Install.** Verenu downloads the APK, checks its SHA-256, and compares its package,
  signing key, and version code with the installed app. A key that took over from the
  installed one through a signed handover counts as the same key. Then Android's installer
  asks the user to confirm. The first time, Android also asks to allow installs from Verenu. Verenu
  opens that settings page, and the user returns and taps **Update Verenu** again.
- **Channel.** There is no stable Android build yet, so Verenu stays on beta and the
  **Beta updates** switch is locked. It unlocks once a stable release includes an APK.

A debug build, or any APK signed with another key, cannot update to a published build.
Uninstall it first, which deletes its data. Publishing and signing are described in
[RELEASE.md](RELEASE.md#android-apks).

## Building

Prerequisites: JDK 17, Android SDK (platform 36, build-tools),
`ANDROID_HOME`/`ANDROID_SDK_ROOT`, Rust targets
`aarch64-linux-android` (+ `x86_64-linux-android` for the emulator), and the
NDK matching AGP.

```powershell
npm install
node scripts/android-sync.mjs   # tauri android init + sources + manifest + gradle
npx tauri android dev           # device or emulator
npx tauri android build         # signed/unsigned APK + AAB in gen/android
```

Native runtime preparation also requires CMake, Ninja, `curl`, and the JDK's
`jar` command. Pinned sources and build outputs are cached under this worktree's
`src-tauri/target/android-local-runtimes`; no host CPU tuning is used.

The repository-root `.cargo/config.toml` sets 16 KB ELF and RELRO linker
alignment for both Android Rust targets. Keep these target flags at the
repository root: Tauri launches Cargo from there while building the manifest in
`src-tauri/`. Oboe and llama.cpp use the NDK's static C++ runtime, so the APK
does not include `libc++_shared.so`. For release checks, inspect every packaged
`.so` LOAD alignment and GNU_RELRO end, then run `zipalign -c -P 16 -v 4 <apk>`;
the Android developer guide documents the 16 KB checks and linker requirements.

`scripts/android-sync.mjs` is idempotent — re-run it after CLI upgrades or a
fresh `tauri android init`. `src-tauri/gen/` stays gitignored; these sources
are the truth.

Minimum SDK is 26 (Android 8.0); target is 36. ARM64 (`arm64-v8a`) first;
x86_64 for emulators.

## Testing on an emulator

The audio-mute regression fixture uses a disposable emulator, a synthetic
440 Hz media tone, and the native WebView's production IPC. It rejects physical
devices. Build the app, run `android:sync`, then build and install the test APK:

```bash
cd src-tauri/gen/android
./gradlew :app:assembleUniversalDebugAndroidTest -x rustBuildUniversalDebug
adb -s <isolated-emulator> install app/build/outputs/apk/androidTest/universal/debug/app-universal-debug-androidTest.apk
adb -s <isolated-emulator> shell am instrument -w com.verenu.app.test/com.verenu.app.MuteLifecycleInstrumentation
```

Approve the standard microphone dialog on that emulator. The fixture requires
no provider credentials, accessibility grant, DND access, or keyboard change.
It covers preference off/on, cancellation, normal stop, the microphone
permission-loss callback, and a user volume override. JVM tests cover durable
recovery after process restart. Actual permission revocation and Samsung audio
routing still require separate platform checks.

Mute requests go directly from Rust's shared audio owners to the Application,
independent of accessibility polling. Only media volume changes; calls, alarms,
and ring volume remain untouched. The existing `MODIFY_AUDIO_SETTINGS` normal
permission is sufficient on supported routes. Android audio focus does not
guarantee silence from every player, so muting never relies on it.

When another device asks for quiet, `VerenuMediaPause` also borrows audio focus,
and players pause and resume by themselves. Since Android 15 an app in the
background gets focus only in a foreground state. The accessibility service has
that state while the screen is on. With the screen off Android refuses, and the
phone only mutes. `PauseMediaInstrumentation` checks the pausing with a second
player on the real audio focus. It is in the same test APK and needs no taps
once the microphone is granted:

```bash
adb -s <isolated-emulator> shell am instrument -w com.verenu.app.test/com.verenu.app.PauseMediaInstrumentation
```

See [AudioManager](https://developer.android.com/reference/android/media/AudioManager)
and [audio focus](https://developer.android.com/media/optimize/audio-focus).
The Application checks for volume overrides every 100 ms while muted and
discards its restore value when it observes one. A failed restore retries once
per second until it succeeds; successful idle state stops polling.
Android's public volume API
cannot distinguish choosing zero again from the zero Verenu already applied;
changes entirely between observations are also not observable. Abrupt process
death recovers the saved level on next launch if media remains at zero.

An x86_64 API 34+ AVD is enough for the full dictation path:

```bash
node scripts/android-sync.mjs            # after `npm run build`
npx tauri android build --debug --target x86_64 --apk
adb install -r src-tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk
adb shell pm grant com.verenu.app android.permission.RECORD_AUDIO
adb shell settings put secure enabled_accessibility_services \
  com.verenu.app/com.verenu.app.VerenuAccessibilityService
```

Enter a provider key under Settings → Models & providers (it goes straight into the
Android Keystore). To feed speech to the emulated microphone, start the
emulator with `-grpc 8554` and stream PCM to the emulator controller's
`injectAudio` RPC (16 kHz mono S16 works); host-audio passthrough is
unreliable. Open any text field (for example
`adb shell am start -a android.intent.action.INSERT -t vnd.android.cursor.dir/contact`),
tap the pill, inject audio, then tap Stop. `adb shell setprop log.tag.VerenuA11y DEBUG`
turns on the accessibility service's event log (event types only, never text).

## Testing

- Rust: `cargo test android` — overlay state machine, insertion strategy,
  permission gates, Context labels, width classes, credential cache, and the
  full bridge protocol over real TCP (auth, focus→overlay, handoff→ack,
  keystore rotation, malformed input).
- Frontend: `npx vitest run src/lib/android` — viewport classes, tracking,
  permission model, recovery copy.
- Desktop suites must stay green: `npm run check`, `npm run test:unit`,
  `cargo test`, `npm test` (fast profile).
- Device/manual (first build): Gboard + Samsung Keyboard show/hide cycles,
  rapid app switching, rotation, fold/unfold, split-screen, dark/light +
  custom accents, interrupted recordings, provider failures, permission
  revocation, process recreation. `docs/ANDROID.md` (this file) + the
  checklist in `src-tauri/android/README.md` track what automation cannot.

## Known limitations (v1)

- Context resolution uses the package Kotlin reports when recording starts, and in
  a browser the page's host read from its address bar (with the last site seen as a
  fallback while the omnibox is being edited). Apps without a readable address bar,
  or pages with the toolbar scrolled away for longer than ten minutes, resolve to
  Everywhere.
- Contextual caps/spacing probes use desktop focus reads; on Android the
  cleanup model + dictionary carry formatting. Kotlin can supply surrounding
  text later for full parity.
- Auto-learn monitors are inert without desktop focus APIs.
- `copy_paste_failure_to_clipboard` has no Android clipboard backend in Rust;
  the Kotlin fallback owns clipboard duty.
