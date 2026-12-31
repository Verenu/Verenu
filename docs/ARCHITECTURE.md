# Verenu architecture

Verenu is a Tauri desktop app. The Svelte frontend owns the interface and local state, while the Rust backend owns audio capture, provider calls, local models, persistence, and text injection.

## Main components

| Area | Implementation | Responsibility |
| --- | --- | --- |
| Desktop shell | Tauri 2 | Windows, macOS, and Linux windows, commands, events, and packaging |
| Frontend | Svelte 5, TypeScript, shared CSS | Setup, settings, contexts, history, insights, and the dictation pill |
| Backend | Rust, Tokio | Pipeline orchestration, platform integration, provider requests, and background work |
| Audio | `cpal`, `hound`, `flacenc`, `nnnoiseless`, `rustfft` | Microphone capture, WAV and FLAC encoding, gain, noise reduction, and Linux echo cancellation |
| Cloud AI | `reqwest` provider clients | Cloud transcription and cleanup through the configured providers |
| Local transcription | `transcribe-rs` and downloaded model files | On-device speech-to-text |
| Local cleanup | Managed local LLM runtime and downloaded model files | On-device text cleanup |
| Storage | SQLite plus an app-data JSON settings file | History, contexts, vocabulary, snippets, insights, cache, and non-secret settings |
| Credentials | Windows Credential Manager, macOS Keychain, or Linux Secret Service | API keys, kept outside SQLite and the settings file |

## Dictation flow

1. The user holds the platform hotkey. The audio layer captures microphone PCM and sends levels to the floating pill.
2. Releasing the hotkey stops capture and hands the recording to the pipeline.
3. The pipeline rejects recordings below its duration or volume thresholds before making an AI request.
4. It captures the foreground window, reads a browser domain when the target is a supported browser, and resolves the matching Context. The built-in Everywhere context is the fallback.
5. Style resolution combines the matching Context with legacy App Mapping settings and the global tone setting.
6. The transcription chain runs the selected cloud or local model. Dual transcription can run the primary model and the first fallback concurrently, then reconcile two successful candidates.
7. The pipeline checks the cleanup cache and the pure-snippet fast path. If cleanup is needed, it assembles the shared prompt and calls the selected cloud or local cleanup model.
8. Cleanup guards can retry unusable output once, then fall back to the pre-cleanup text. Remaining snippets and context-scoped vocabulary are applied afterward.
9. The final text and metadata are written to local SQLite history.
10. The injection layer restores focus to the captured window, pastes through the clipboard, restores the previous clipboard contents, and emits the completed-dictation event.
11. Auto-learn can monitor the focused field for a limited period to detect user corrections.

## Contexts and style

Contexts are the primary way to configure app- and website-specific behavior. A Context contains:

- executable and website targets
- optional tone, cleanup intensity, and custom instructions
- vocabulary and snippets scoped to that Context

Verenu resolves a foreground executable and, when available, a browser domain to one Context. If nothing matches, it uses Everywhere. App Mappings, Dictionary, and Snippets remain available as legacy pages, hidden by default.

## Persistence and data boundaries

- API keys live only in the operating system credential store.
- Settings live in the Tauri app-data directory as JSON.
- History, Contexts, vocabulary, snippets, insights, and cleanup-cache records live in local SQLite.
- Downloaded transcription models are stored below the app-data `models/stt` directory.
- Downloaded cleanup models and the local cleanup runtime are stored below the app-data `models` directory.
- Cloud transcription sends audio to the selected transcription provider. `src-tauri/src/api/upload.rs` packs it as FLAC where the service documents it, and gives up only when an upload stops moving.
- Cloud cleanup sends raw transcript text, selected vocabulary, and saved cleanup instructions to the selected cleanup provider. App, website, window-title, and Context-name hints are not included.
- Local transcription and local cleanup keep the processing data on the device after the required model files have been downloaded.

## Platform integration

- Windows uses a low-level keyboard hook for hold/release state, UI Automation for focused-text reads and Auto-learn, native clipboard paste, and Credential Manager.
- macOS uses Carbon `RegisterEventHotKey`, Accessibility APIs for focused-text reads and paste, NSPasteboard for clipboard work, and Keychain for credentials.
- Linux (primary target: Omarchy Quattro / Hyprland) uses XDG Desktop Portal GlobalShortcuts for hold/release, Hyprland IPC for the captured window target and focused paste, Wayland data-control clipboard support, PipeWire through CPAL, and Freedesktop Secret Service. Portal/AT-SPI failures are capability failures, never a reason to discard recorded audio.
- The recording pill is created at runtime as an always-on-top, transparent window. It is a plain window of the system (GTK on Linux, an `NSPanel` that never becomes active on macOS, and a layered window with a thread of its own on Windows) that Verenu paints itself, so no web renderer runs while Verenu is in the tray. **Web pill** in Settings > Developer brings the earlier one back, a Tauri window with a page. `pipeline/pill_window.rs` hides the difference. The pill stays available while idle and takes clicks only in states with a button.
- The pill window is one fixed 400 by 200 canvas against the chosen screen edge (`pipeline/pill_position.rs`). It never resizes, so no animation waits for the window manager. The backend publishes one `pill-snapshot` event. In `src/lib/pill/`, `controller.ts` turns it into a state and timers, `layout.ts` decides where things rest, and `engine.ts` draws. The pill reports the capsule's rectangle, and only that rectangle takes clicks: through the GTK input region on Linux, and by following the pointer (`pipeline/pill_pointer.rs`) on Hyprland, Windows, and macOS. `pipeline/steps.rs` records what the dictation is doing, with names, times, and reasons but never dictated text, and sends it with the snapshot. On a new position, `pipeline/pill_flight.rs` flies the window there with a spring that can change course.
- On Linux, WebKit is not linked. `system/lazy_webkit.rs` has a small stand-in for every WebKit function Verenu calls, and the first call loads the library. A new WebKit function, for example after an update of `wry`, belongs in its list. If one is missing, the linker takes WebKit back in and the log of a start in the tray says so.
- Nothing can unload WebKit again, and on macOS its GPU and network processes stay too. On Linux and macOS, after the page of a closed window is gone and Verenu has been idle for 12 seconds, `lean_tray.rs` turns the process into a fresh copy of itself with `exec`. The process ID, the single-instance lock and socket, and the address and secret for other apps stay the same. State that lives only in memory travels in an unnamed memory file. `lean_tray/linux.rs` and `lean_tray/macos.rs` hold the system calls, and `LEAN_TRAY` in `build.rs` lists the systems. New state of that kind has to join `Luggage`, or `nothing_would_be_lost` has to wait for it.
- The same happens after dictations. The speech detector's engine leaves thousands of small blocks all over the heap, so its memory does not go back to the system. Verenu then waits for two idle minutes and for a full minute without keyboard or mouse use, because the shortcuts pause for about half a second.
- On Linux, the copy in the tray starts GTK with an empty theme (`system/plain_theme.rs`), as nothing there uses it. The real theme loads before a window opens. `app_tray.rs` opens its second display connection, which follows the GTK theme, only when the desktop portal does not say light or dark.
- A sync connection puts its two compressor models away after 5 idle seconds. `Coder::rest` keeps only what differs from the shared start, and the next message wakes it up.
- `pipeline/native_pill/` is the same pill in Rust. `controller.rs`, `layout.rs`, `engine.rs`, `notices.rs`, and `voice.rs` are ports of the files with those names in `src/lib/pill/`, `scene.rs`, `raster.rs`, and `text.rs` paint, and `speech.rs` holds the names for screen readers. `host/mod.rs` is the life of the pill and the same everywhere. Next to it, one file per system owns the window and nothing else, and is the only place with system calls. `NATIVE_PILL` in `build.rs` and `hasNativePill` in `src/lib/platform.ts` list the systems that have one. If the system refuses the window, the page takes over until the next start. A change to one pill has to be made in the other. `src/lib/pill/nativeParity.test.ts` and `nativeTheme.test.ts` write down what the page does, and the Rust tests in `golden.rs` and `theme.rs` compare. `node scripts/compare-pills.mjs --out DIR` makes pictures of both.

## Code map

The frontend IPC entry point is `src/lib/tauri.ts`. It routes commands and events
to native Tauri, the authenticated Rust dev-session bridge, or browser mocks.
Mock commands and state live in `tauri.dev.ts`, sample model catalogs in
`tauri.dev.models.ts`, and synthetic Insights data in `tauri.dev.insights.ts`.
Only mock mode loads those modules. Shared IPC types live in `tauri.types.ts`
and remain re-exported by `tauri.ts` for existing callers. A real dev session
never falls back to mocks when authentication or backend calls fail.

- `src/` contains the Svelte application, settings registry, stores, setup wizard, views, and shared components.
- `src-tauri/src/pipeline/` contains pipeline orchestration and its transcription, cleanup, style, injection, persistence, and repair stages.
- `src-tauri/src/api/` contains cloud provider clients, prompt assembly, status checks, and update logic.
- `src-tauri/src/update_restart.rs` decides when an installed update may restart Verenu and restores the window. `src-tauri/src/relaunch.rs` starts the new version.
- `src-tauri/src/data/db_upgrade.rs` copies the database before a format change and can put the copy back. `src-tauri/src/update_status.rs` runs that change in its own small window (`update.html`), before the main window or its data exist. A new schema step must be safe to run again after a crash.
- `src-tauri/src/local_stt/` and `src-tauri/src/local_llm/` manage local model manifests, downloads, verification, runtimes, and inference.
- `src-tauri/src/core/` contains hotkeys, injection, Context resolution, browser probing, and contextual formatting.
- `src-tauri/src/data/` contains SQLite access, the settings store, credentials, vocabulary, and snippets.
- `tests/` contains the unified test runner, smoke tests, integration tests, and manual platform checks.

## Resource and reliability constraints

Keep history paginated, caches bounded, and background requests coalesced.
Suspend view-specific polling while the view is hidden; retain background
checks that deliver status or update notifications. Audio retained for retry
must expire without disrupting a pipeline that still owns it. Model unloading
must respect active inference and the configured memory policy.

Measure process-tree memory with the same build profile, model state, and
window sizes before claiming a RAM improvement. See [Testing](TESTING.md) for
the Linux memory-policy check and [Agent verification](AGENT_VERIFICATION.md)
for pipeline and native evidence requirements. Keep quality gates before
provider calls, hotkey callbacks short, and private text out of diagnostics.
New runtime dependencies should justify their bundle size, idle work, and
access to private data.
