use super::*;
use crate::core::window_geometry::{capture_webview_center, WindowTarget};

fn lock_state<'a>(
    state: &'a tauri::State<'_, SharedState>,
) -> Result<std::sync::MutexGuard<'a, pipeline::AppState>, String> {
    state
        .lock()
        .map_err(|_| "Recording state lock was poisoned".to_string())
}

fn capture_in_app_target(app: &AppHandle) -> WindowTarget {
    let mut target = WindowTarget::capture_display_only();
    if let Some(window) = app.get_webview_window("main") {
        if let Some(display_point) = capture_webview_center(&window) {
            target.display_point = Some(display_point);
        }
    }
    target
}

#[tauri::command]
pub async fn get_microphones() -> Vec<String> {
    match tokio::task::spawn_blocking(audio::list_input_devices).await {
        Ok(devices) => devices,
        Err(e) => {
            log::error!("Task to get microphones panicked: {e}");
            Vec::new()
        }
    }
}

/// The microphones to choose from, with names people can read.
#[tauri::command]
pub async fn get_microphone_choices() -> Result<crate::media::input_devices::MicrophoneChoices, String> {
    run_blocking("list microphones", || Ok(crate::media::input_devices::list())).await
}

/// How long a microphone test listens before it stops by itself.
const MICROPHONE_TEST: std::time::Duration = std::time::Duration::from_secs(15);
static MICROPHONE_TEST_RUN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Listens to the chosen microphone and reports only how loud it is. The audio is thrown away.
/// It ends when it is stopped, when a newer test or a dictation starts, or after `MICROPHONE_TEST`.
#[tauri::command]
pub async fn start_microphone_test(app: AppHandle, state: tauri::State<'_, SharedState>) -> Result<(), String> {
    use std::sync::atomic::Ordering;

    if !lock_state(&state)?.lifecycle.is_idle() {
        return Err("Finish the current dictation first".to_owned());
    }
    let run = MICROPHONE_TEST_RUN.fetch_add(1, Ordering::SeqCst) + 1;
    let state = state.inner().clone();
    run_blocking("start microphone test", move || {
        let config = store::load_audio_config(&store::settings_snapshot(&app)?);
        let limit = MICROPHONE_TEST.as_secs() as usize * 16_000;
        let session = audio::RecordingSession::start(config.device, false, config.mic_gain, None, Some(limit), false, None)
            .map_err(|err| err.to_string())?;
        std::thread::spawn(move || {
            let started = std::time::Instant::now();
            let current = || MICROPHONE_TEST_RUN.load(Ordering::SeqCst) == run;
            let mut failed = false;
            while current() && started.elapsed() < MICROPHONE_TEST {
                if state.lock().map_or(true, |st| !st.lifecycle.is_idle()) {
                    break;
                }
                failed = session.stream_error.load(Ordering::Relaxed);
                if failed {
                    break;
                }
                let level = f32::from_bits(session.level.load(Ordering::Relaxed));
                let _ = app.emit("verenu:microphone-test-level", if level.is_finite() { level.clamp(0.0, 1.0) } else { 0.0 });
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            drop(session.stop());
            // Whoever stopped or replaced this test already knows it is over.
            if MICROPHONE_TEST_RUN.compare_exchange(run, run + 1, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                let _ = app.emit("verenu:microphone-test-ended", failed);
            }
        });
        Ok(())
    })
    .await
}

#[tauri::command]
pub fn stop_microphone_test() {
    MICROPHONE_TEST_RUN.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

/// Why echo cancellation is not working, for the Audio settings page.
#[tauri::command]
pub fn get_echo_cancellation_problem() -> Option<&'static str> {
    #[cfg(target_os = "linux")]
    return crate::media::pipewire_echo::current_problem().map(|problem| problem.message());
    #[cfg(not(target_os = "linux"))]
    None
}

#[tauri::command]
pub async fn start_input_recording(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<(), String> {
    pipeline::reserve_starting(state.inner())?;

    let target = capture_in_app_target(&app);
    {
        let mut st = match lock_state(&state) {
            Ok(st) => st,
            Err(err) => {
                pipeline::release_starting_reservation(state.inner());
                return Err(err);
            }
        };
        st.target = target;
        st.pill_placement_stale = true;
    }

    let state_clone = state.inner().clone();
    let app_clone = app.clone();
    let start_result = tokio::task::spawn_blocking(move || {
        pipeline::start_recording_session_ex(
            &app_clone,
            &state_clone,
            "recording",
            false,
            pipeline::RecordingStartOptions {
                show_recording_pill: true,
                emit_globally: false,
                start_cue_delay_ms: None,
                durable: false,
                // Android dictates through this command and has no caller waiting for the text.
                on_capture_end: if cfg!(target_os = "android") {
                    pipeline::CaptureEnd::Insert
                } else {
                    pipeline::CaptureEnd::LeaveToCaller
                },
                app_session: None,
            },
        )
    })
    .await;

    let start_result = match start_result {
        Ok(result) => result,
        Err(e) => {
            pipeline::release_starting_reservation(state.inner());
            return Err(format!("Recording task panicked: {e}"));
        }
    };

    match start_result {
        Ok(()) => Ok(()),
        Err(e) => {
            let msg = format!(
                "Failed to start recording: {}",
                crate::api::user_facing_message(&e)
            );
            crate::pipeline::hide_pill(&app);
            Err(msg)
        }
    }
}

#[tauri::command]
pub async fn start_setup_try_recording(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<u64, String> {
    let recording = pipeline::reserve_starting(state.inner())?;

    let target = capture_in_app_target(&app);
    {
        let mut st = match lock_state(&state) {
            Ok(st) => st,
            Err(err) => {
                pipeline::release_starting_reservation(state.inner());
                return Err(err);
            }
        };
        st.target = target;
        st.pill_placement_stale = true;
    }

    let state_clone = state.inner().clone();
    let app_clone = app.clone();
    let start_result = tokio::task::spawn_blocking(move || {
        pipeline::start_recording_session_ex(
            &app_clone,
            &state_clone,
            "recording",
            false,
            pipeline::RecordingStartOptions {
                show_recording_pill: true,
                // Setup draws the voice itself, also when there is no pill window to relay it.
                emit_globally: true,
                start_cue_delay_ms: if pipeline::start_stop_sounds_enabled(&app_clone) {
                    Some(0)
                } else {
                    None
                },
                durable: false,
                on_capture_end: pipeline::CaptureEnd::EventOnly,
                app_session: None,
            },
        )
    })
    .await;

    let start_result = match start_result {
        Ok(result) => result,
        Err(e) => {
            pipeline::release_starting_reservation(state.inner());
            return Err(format!("Recording task panicked: {e}"));
        }
    };

    match start_result {
        Ok(()) => Ok(recording),
        Err(e) => {
            let msg = format!(
                "Failed to start recording: {}",
                crate::api::user_facing_message(&e)
            );
            crate::pipeline::hide_pill(&app);
            Err(msg)
        }
    }
}

#[tauri::command]
pub async fn stop_setup_try_recording(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    recording: Option<u64>,
) -> Result<(), String> {
    if let Some(recording) = recording {
        if pipeline::cancel_reserved_start(state.inner(), recording) {
            pipeline::hide_pill(&app);
        } else if let Some(capture) = pipeline::reserved_capture(state.inner(), recording) {
            crate::core::hotkey::set_handless_active(false);
            // Matched again when the recording is taken, so a newer one is never stopped instead.
            tauri::async_runtime::spawn(pipeline::run_pipeline_for_ended_capture(app, state.inner().clone(), true, capture));
            return Ok(());
        }
        // Nothing is left to transcribe, for example because the recording was cancelled elsewhere.
        pipeline::announce_setup_try_ended(&app, state.inner());
        return Ok(());
    }
    if pipeline::cancel_starting_reservation(state.inner()) {
        pipeline::hide_pill(&app);
        return Ok(());
    }
    crate::core::hotkey::set_handless_active(false);
    tauri::async_runtime::spawn(pipeline::run_pipeline_event_only(
        app,
        state.inner().clone(),
    ));
    Ok(())
}

/// Throws away the setup recording that `start_setup_try_recording` named. A late call never
/// touches a recording that started after it. Without a number, it is one the native shortcut
/// started, which another app's recording never is.
#[tauri::command]
pub async fn discard_setup_try_recording(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    recording: Option<u64>,
) -> Result<(), String> {
    let taken = match recording {
        Some(recording) => pipeline::take_reserved_recording(state.inner(), recording)
            .map(|(session, mic, _, _)| pipeline::OwnTake::Recording(session, mic)),
        None => pipeline::take_own_recording_for_cancel(state.inner()),
    };
    match taken {
        Some(pipeline::OwnTake::Recording(session, exclusive_mic_session_id)) => {
            crate::core::hotkey::set_handless_active(false);
            pipeline::discard_recording(&app, state.inner(), session, exclusive_mic_session_id).await;
            // The native shortcut also keeps a copy for recovery after a crash.
            if recording.is_none() && lock_state(&state)?.lifecycle.is_idle() {
                pipeline::failover::abandon_live();
            }
        }
        // The microphone is still opening. It closes as soon as it finds its start cancelled.
        Some(pipeline::OwnTake::Starting) => {
            crate::core::hotkey::set_handless_active(false);
            pipeline::hide_pill(&app);
        }
        None => {}
    }
    Ok(())
}

#[tauri::command]
pub async fn stop_and_transcribe_input(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<String, String> {
    pipeline::transcribe_input_only(app, state.inner().clone())
        .await
        .map_err(|e| crate::api::user_facing_error(&e))
}

#[tauri::command]
pub async fn stop_recording(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<(), String> {
    crate::core::hotkey::set_handless_active(false);
    let taken = pipeline::take_recording_for_cancel(state.inner());
    if let Some(manager) = app.try_state::<crate::local_stt::LocalTranscriptionManager>() {
        manager.set_recording_active(false);
    }
    if let Some((session, exclusive_mic_session_id, prepend_audio, recording_context)) = taken {
        let app_for_cancel = app.clone();
        let state_for_cancel = state.inner().clone();
        let handle = tauri::async_runtime::spawn(async move {
            pipeline::cancel_recording_with_resume(
                &app_for_cancel,
                &state_for_cancel,
                session,
                exclusive_mic_session_id,
                prepend_audio,
                recording_context,
            )
            .await;
        });
        tauri::async_runtime::spawn(async move {
            if handle.await.is_err() {
                log::error!("cancel_recording_with_resume task panicked or was aborted");
            }
        });
    } else {
        pipeline::hide_pill(&app);
    }
    Ok(())
}

#[tauri::command]
pub async fn stop_handless_mode(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<(), String> {
    crate::core::hotkey::set_handless_active(false);
    crate::core::hotkey::reset_chord_state();
    let has_session = lock_state(&state)?.lifecycle.is_recording();
    if has_session {
        tauri::async_runtime::spawn(pipeline::run_pipeline(app, state.inner().clone()));
    } else {
        pipeline::cancel_starting_reservation(state.inner());
        pipeline::hide_pill(&app);
    }
    Ok(())
}

#[tauri::command]
pub async fn resume_cancelled_capture(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<(), String> {
    pipeline::reserve_next(state.inner())?;
    let Some(capture) = pipeline::peek_cancelled_capture_if_fresh(state.inner()) else {
        pipeline::cancel_starting_reservation(state.inner());
        return Err("Nothing to resume".to_string());
    };
    pipeline::set_starting_prepend_audio(state.inner(), capture.audio.clone());
    let target = if capture.target.id == 0 {
        WindowTarget::capture_foreground()
    } else {
        capture.target.refreshed()
    };
    {
        let mut st = match lock_state(&state) {
            Ok(st) => st,
            Err(err) => {
                pipeline::cancel_starting_reservation(state.inner());
                return Err(err);
            }
        };
        st.target = target;
        st.pill_placement_stale = true;
        st.failover_session_id = Some(capture.id.clone());
        st.failover_reuse_id = true;
        st.failover_started_at_unix = capture.started_at_unix;
    }
    let start_result = pipeline::start_recording_session_ex_with_context(
        &app,
        state.inner(),
        "handsfree",
        true,
        pipeline::RecordingStartOptions {
            show_recording_pill: true,
            emit_globally: false,
            start_cue_delay_ms: if pipeline::start_stop_sounds_enabled(&app) {
                Some(crate::media::sound::START_CUE_HANDSFREE_DELAY_MS)
            } else {
                None
            },
            durable: true,
            on_capture_end: pipeline::CaptureEnd::Insert,
            app_session: None,
        },
        Some(capture.context.clone()),
    );
    match start_result {
        Ok(()) => {
            crate::core::hotkey::set_handless_active(true);
            pipeline::failover::retire_committed();
            pipeline::clear_cancelled_capture(state.inner());
            pipeline::emit_cancelled_capture_cleared(&app);
            Ok(())
        }
        Err(err) => {
            pipeline::cancel_starting_reservation(state.inner());
            if let Ok(mut st) = lock_state(&state) {
                st.failover_session_id = None;
                st.failover_reuse_id = false;
                st.failover_started_at_unix = 0;
            }
            pipeline::failover::abandon_live_of(&capture.id);
            // The recording is kept. Without this, Undo on the pill would only make it vanish.
            if err != pipeline::START_CANCELLED {
                pipeline::show_clipboard_warning_pill(
                    &app,
                    &format!("Failed to start recording: {}", crate::api::user_facing_message(&err)),
                );
            }
            Err(err)
        }
    }
}

#[derive(serde::Serialize)]
pub struct CancelledCaptureStatus {
    pub created_at: String,
    pub kind: String,
}

#[tauri::command]
pub fn get_cancelled_capture(
    state: tauri::State<'_, SharedState>,
) -> Result<Option<CancelledCaptureStatus>, String> {
    Ok(
        pipeline::peek_cancelled_capture_if_fresh(state.inner()).map(|capture| {
            CancelledCaptureStatus {
                created_at: capture.created_at_rfc3339,
                kind: capture.origin.as_str().to_string(),
            }
        }),
    )
}

#[tauri::command]
pub async fn dismiss_cancelled_capture(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
) -> Result<(), String> {
    if pipeline::take_cancelled_capture_if_fresh(state.inner()).is_some() {
        pipeline::failover::discard_durable();
        pipeline::emit_cancelled_capture_cleared(&app);
    }
    Ok(())
}

#[tauri::command]
pub async fn copy_paste_failure_to_clipboard(
    state: tauri::State<'_, SharedState>,
) -> Result<(), String> {
    let Some(text) = pipeline::peek_paste_failure_if_fresh(state.inner()) else {
        return Err("Nothing to copy".to_string());
    };
    crate::core::injection::copy_to_clipboard(&text)
        .await
        .map_err(|e| e.to_string())?;
    pipeline::clear_paste_failure(state.inner());
    Ok(())
}

#[tauri::command]
pub fn set_pill_interactive(
    app: AppHandle,
    interactive: bool,
    expected_state: Option<String>,
) -> Result<(), String> {
    crate::pipeline::set_pill_interactive(&app, interactive, expected_state.as_deref());
    Ok(())
}

#[cfg(all(feature = "native-testing", debug_assertions, desktop))]
// Off the main thread, like every real caller: showing a window needs that
// thread, so waiting there for it to appear would never succeed.
#[tauri::command(async)]
pub fn native_test_pill(
    app: AppHandle,
    state: Option<String>,
    message: Option<String>,
    context: Option<String>,
    point: Option<[f64; 2]>,
) -> Result<serde_json::Value, String> {
    crate::pipeline::native_test_pill(
        &app,
        state.as_deref(),
        message.as_deref(),
        context.as_deref(),
        point,
    )
}

#[tauri::command]
pub fn hide_dictation_pill(app: AppHandle, expected_state: Option<String>) -> Result<(), String> {
    // A finished message can time out while an app records. That pill has to stay.
    if app.state::<SharedState>().lock().is_ok_and(|state| state.current_app().is_some()) {
        return Ok(());
    }
    crate::pipeline::dismiss_pill(&app, expected_state.as_deref());
    Ok(())
}

/// Ends the mute that other devices asked for, for the rest of their dictations.
#[tauri::command]
pub fn overrule_mutes(app: AppHandle) -> Result<(), String> {
    let sync = app.try_state::<crate::sync::SyncManager>().ok_or("Sync has not started")?.inner().clone();
    let clicked = sync.next_mute();
    // Reaches the sound system and the window, which can take a moment.
    tauri::async_runtime::spawn_blocking(move || sync.overrule_mutes(clicked));
    Ok(())
}

/// Whether this desktop lets Verenu choose the pill's screen edge.
#[tauri::command]
pub fn pill_placement_support() -> bool {
    #[cfg(target_os = "linux")]
    {
        crate::pipeline::placement_backend() != crate::pipeline::PlacementBackend::CompositorDecides
    }
    #[cfg(not(target_os = "linux"))]
    {
        cfg!(desktop)
    }
}

/// The pill's page has seen its new edge and is on its way there.
#[tauri::command]
pub async fn move_pill(app: AppHandle, animate: bool) -> Result<(), String> {
    crate::pipeline::move_pill(&app, animate);
    Ok(())
}

#[tauri::command]
pub fn set_pill_hit_rect(
    app: AppHandle,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<(), String> {
    crate::pipeline::set_pill_hit_rect(&app, x, y, width, height);
    Ok(())
}
