use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use tauri::{AppHandle, Emitter, Manager};

use crate::api::{auto_learn, cleanup, prompts, transcription};
use crate::core::{injection, window_context};
use crate::data::{db, dictionary, snippets, store};
use crate::media::audio;
use crate::system::apps::AppMapping;
use crate::system::diagnostics::{self, OperationOutcome, SpanFinish, TraceHandle};
use crate::system::text::is_number_word_token;
use crate::DbHandle;
use chrono::{DateTime, Duration, NaiveDateTime, SecondsFormat, Utc};

pub(crate) mod cache;
mod chains;
mod clipboard_phrase;
mod send_phrase;
mod text_rules;
pub(crate) mod failover;
mod finalize;
#[cfg(any(test, debug_assertions))]
mod fixture;
mod gates;
#[cfg(not(target_os = "android"))]
mod pill;
#[cfg(target_os = "android")]
mod pill {
    use tauri::{AppHandle, Emitter};

    pub(crate) fn queue_pill_context(_context: &str) {}

    pub(crate) fn current_pill_state() -> String {
        "idle".to_string()
    }

    pub(crate) fn replay_pill_state(_app: &AppHandle) {}

    pub(crate) fn show_pill(_app: &AppHandle, _state: &str) {}

    pub(crate) fn update_pill_state(_app: &AppHandle, _state: &str) {}

    /// The accessibility service asks the bridge who silences this device.
    pub(crate) fn show_muted_pill(_app: &AppHandle, _who: impl FnOnce() -> Option<String>) {}
    pub(crate) fn show_unmuted_pill(_app: &AppHandle) {}

    pub(crate) fn hide_pill(_app: &AppHandle) {}

    /// The sheet in `VerenuDictateActivity` names the app on Android.
    pub(crate) fn keep_app_pill(_app: &AppHandle) {}

    pub(crate) fn set_pill_interactive(
        _app: &AppHandle,
        _interactive: bool,
        _expected_state: Option<&str>,
    ) {
    }

    pub(crate) fn set_pill_hit_rect(_app: &AppHandle, _x: f64, _y: f64, _w: f64, _h: f64) {}

    pub(crate) fn show_copied_pill(_app: &AppHandle, _msg: &str) {}

    pub(crate) fn emit_pill_stage(_app: &AppHandle, stage: &str) {
        crate::android::bridge::note_pill_stage(stage);
    }

    pub(crate) fn pill_model_loading(_app: &AppHandle) {}
    pub(crate) fn pill_model_ready(_app: &AppHandle) {}
    pub(crate) fn emit_pill_context(_app: &AppHandle, _context: &str) {}
    pub(crate) fn emit_pill_cleanup(_app: &AppHandle, _cleanup: &str) {}
    pub(crate) fn dismiss_pill(_app: &AppHandle, _expected_state: Option<&str>) {}
    pub(crate) fn preview_pill_edge(_app: &AppHandle) {}
    pub(crate) fn move_pill(_app: &AppHandle, _animate: bool) {}
    pub(crate) fn show_done_pill(_app: &AppHandle) {}
    pub(crate) fn settle_pill(_app: &AppHandle) {}
    pub(crate) fn is_overtaken(_app: &AppHandle) -> bool {
        false
    }

    pub(crate) async fn show_error_pill(app: &AppHandle, msg: &str) {
        if !super::is_for_app(app) {
            crate::android::bridge::note_bridge_error(msg);
        }
        super::emit_error(app, msg);
    }

    pub(crate) fn show_clipboard_warning_pill(_app: &AppHandle, _msg: &str) {}

    pub(crate) fn show_hint_pill(_app: &AppHandle, _msg: &str) {}

    pub(crate) fn reject_with_pill(app: &AppHandle, msg: &str) {
        if !super::is_for_app(app) {
            crate::android::bridge::note_bridge_error(msg);
        }
        super::emit_error(app, msg);
    }

    pub(crate) fn show_start_failure(app: &AppHandle, msg: &str) {
        app.emit("verenu:error", msg).ok();
    }

    pub(crate) fn show_cancelled_pill(_app: &AppHandle) {}

    pub(crate) fn show_interrupted_pill(_app: &AppHandle) {}

    pub(crate) fn show_paste_failed_pill(_app: &AppHandle) {}
    pub(crate) fn show_partial_paste_pill(_app: &AppHandle) {}
}
#[cfg(native_pill)]
pub(crate) mod native_pill;
#[cfg(not(target_os = "android"))]
mod pill_flight;
#[cfg(not(target_os = "android"))]
mod pill_pointer;
#[cfg(not(target_os = "android"))]
mod pill_position;
#[cfg(not(target_os = "android"))]
mod pill_window;
mod queue;
mod session;
mod stages_cleanup;
mod stages_style;
mod stages_transcription;
mod state;
#[cfg(not(target_os = "android"))]
mod steps;
/// Android shows its own dictation sheet.
#[cfg(target_os = "android")]
mod steps {
    use crate::analytics::{FailureCategory, Stage};

    pub(super) struct StepFeed;

    impl StepFeed {
        pub(super) fn start(_app: &tauri::AppHandle) -> Self {
            Self
        }
        pub(super) fn know_services(&self, _customs: &[crate::api::custom::CustomProvider]) {}
        pub(super) fn aim_at(&self, _process: &str) {}
        pub(super) fn hand_to(&self, _label: String) {}
        pub(super) fn recorded(&self, _ms: u64) {}
        pub(super) fn attempt(&self, _stage: Stage, _provider: &str) {}
        pub(super) fn started(&self, _stage: Stage) {}
        pub(super) fn answered(&self, _stage: Stage, _provider: &str) {}
        pub(super) fn completed(&self, _stage: Stage, _used: Option<&str>, _took: Option<std::time::Duration>) {}
        pub(super) fn failed(&self, _stage: Stage, _provider: &str, _category: FailureCategory) {}
        pub(super) fn skipped(&self, _stage: Stage, _provider: &str, _category: FailureCategory) {}
        pub(super) fn turned_down(&self, _stage: Stage, _reason: &'static str) {}
        pub(super) fn reused(&self, _stage: Stage) {}
    }
}
mod tap_hint;
mod telemetry;
use crate::analytics::{FailureCategory, Stage};
use cache::*;
pub(crate) use chains::transcription_readiness;
use chains::*;
use finalize::{finalize_pipeline_completion, PipelineCompletionContext};
#[cfg(any(test, debug_assertions))]
#[allow(unused_imports)]
pub use fixture::{
    run_pipeline_fixture, PipelineTestDictionaryEntry, PipelineTestRequest, PipelineTestResult,
    PipelineTestSnippet,
};
pub(crate) use gates::diagnostic_recording_gate_rms;
use gates::{
    effective_recording_rms, has_deliverable_cleanup, has_spoken_content, is_transcription_hallucination,
    normalize_transcription_math_artifacts, recording_gate_rms,
    recording_gate_rms_for_sensitivity, silence_floor_gate_rms_for_sensitivity,
    strip_hallucinated_suffix, strip_trailing_hallucination, MIN_RECORDING_MS, MIN_RECORDING_RMS,
};
#[cfg(desktop)]
pub(crate) use pill::initialize_pill;
#[cfg(lean_tray)]
pub(crate) use pill::pill_is_page;
#[cfg(native_pill)]
pub(crate) use pill::replace_pill;
#[cfg(all(feature = "native-testing", debug_assertions, desktop))]
pub(crate) use pill::native_test_pill;
#[cfg(desktop)]
pub(crate) use pill::has_pill;
pub(crate) use pill::{
    current_pill_state, dismiss_pill, emit_pill_cleanup, emit_pill_context, emit_pill_stage,
    hide_pill, keep_app_pill, move_pill, pill_model_loading, pill_model_ready, preview_pill_edge, replay_pill_state,
    set_pill_hit_rect, set_pill_interactive, settle_pill, show_clipboard_warning_pill, show_copied_pill,
    show_muted_pill, show_pill, show_unmuted_pill, update_pill_state,
};
use pill::{
    reject_with_pill, show_cancelled_pill, show_error_pill, show_hint_pill, show_interrupted_pill,
    show_done_pill, show_partial_paste_pill, show_paste_failed_pill,
};
#[cfg(target_os = "linux")]
pub(crate) use pill_position::{placement_backend, PlacementBackend};
#[cfg_attr(not(desktop), allow(unused_imports))]
pub(crate) use queue::{cancel_earlier, reserve_next};
pub(crate) use session::*;
use stages_cleanup::*;
#[cfg(test)]
pub(crate) use stages_cleanup::cleanup_output_is_unusable_against_candidates;
use stages_style::*;
use stages_transcription::*;
pub use state::*;

#[cfg(test)]
pub(crate) fn state_fixture() -> SharedState { state::tests::fresh_state() }

/// A dictation in progress that opened no microphone.
#[cfg(test)]
pub(crate) fn recording_fixture() -> DictationLifecycle {
    DictationLifecycle::Recording {
        session: crate::media::audio::RecordingSession::lifecycle_fixture(),
        mute_claim: None,
        exclusive_mic_session_id: None,
        handless: false,
        handless_from_hold: false,
        prepend_audio: None,
    }
}
pub(crate) use tap_hint::{expect_tap, forget_tap, note_quick_tap};
use telemetry::PipelineTelemetry;

pub(crate) const MAX_ADAPTIVE_SENSITIVITY: u8 = 4;
pub(crate) const ADAPTIVE_SENSITIVITY_WINDOW: std::time::Duration =
    std::time::Duration::from_secs(3);

pub(crate) fn adaptive_sensitivity_scale(level: u8) -> f32 {
    match level.min(MAX_ADAPTIVE_SENSITIVITY) {
        0 => 1.0,
        1 => 0.82,
        2 => 0.67,
        3 => 0.54,
        _ => 0.43,
    }
}

#[derive(Clone, Debug)]
pub struct CapturedAudio {
    wav_cache: Arc<Mutex<Option<bytes::Bytes>>>,
    pub samples_16k: Arc<Vec<f32>>,
    pub sample_rate: u32,
    pub duration_ms: u64,
}

impl CapturedAudio {
    pub fn from_samples(mut samples: Vec<f32>, sample_rate: u32, duration_ms: u64) -> Self {
        samples.shrink_to_fit();
        Self {
            wav_cache: Arc::new(Mutex::new(None)),
            samples_16k: Arc::new(samples),
            sample_rate,
            duration_ms,
        }
    }

    pub fn wav_bytes(&self) -> anyhow::Result<bytes::Bytes> {
        let mut cache = self
            .wav_cache
            .lock()
            .map_err(|_| anyhow::anyhow!("audio WAV cache lock poisoned"))?;
        if let Some(wav) = cache.as_ref() {
            return Ok(wav.clone());
        }
        let wav = audio::encode_wav(&self.samples_16k, self.sample_rate, 1)?;
        let wav = bytes::Bytes::from(wav);
        *cache = Some(wav.clone());
        Ok(wav)
    }

    pub fn wav_len(&self) -> usize {
        self.wav_cache
            .lock()
            .ok()
            .and_then(|cache| cache.as_ref().map(bytes::Bytes::len))
            .unwrap_or(0)
    }

    pub fn clear_wav_cache(&self) {
        if let Ok(mut cache) = self.wav_cache.lock() {
            *cache = None;
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TranscriptCandidate {
    pub text: String,
    pub provider: String,
    pub model: String,
}

pub async fn transcribe_input_only(app: AppHandle, state: SharedState) -> anyhow::Result<String> {
    let Some((session, exclusive_mic_session_id)) = state::take_recording_plain(&state) else {
        anyhow::bail!("No active recording");
    };

    let _media_pause_guard = crate::system::media_control::DictationMediaPauseGuard::new();
    show_pill(&app, "processing");
    let telemetry = PipelineTelemetry::new(
        app.try_state::<crate::analytics::Analytics>()
            .map(|a| a.inner().clone()),
        state::analytics_run_id(&state),
    );

    let settings_store = match store::settings_snapshot(&app) {
        Ok(s) => s,
        Err(e) => {
            telemetry.failed_at(Stage::Preprocessing, FailureCategory::StorageFailed);
            let _ = stop_and_capture_audio(&app, session, exclusive_mic_session_id).await;
            hide_pill(&app);
            return Err(anyhow::anyhow!(e));
        }
    };
    let active_gain = store::load_audio_config(&settings_store).mic_gain;
    let sensitivity_level = state::current_sensitivity_level(&state);
    let min_rms = recording_gate_rms_for_sensitivity(active_gain, sensitivity_level);
    log::debug!(
        "pipeline: input gate active_gain={active_gain:.2} sensitivity_level={sensitivity_level} min_rms={min_rms:.6}"
    );

    let stopped_capture =
        match stop_and_capture_audio(&app, session, exclusive_mic_session_id).await {
            Ok(capture) => capture,
            Err(category) => {
                telemetry.capture_ended(category);
                return Err(anyhow::anyhow!("Failed to stop recording"));
            }
        };
    let StoppedCapture {
        audio: mut captured_audio,
        nvidia_reuse,
        realtime_reuse,
        rms,
        raw_rms,
        stream_error,
        speech_model,
        ..
    } = stopped_capture;
    drop(speech_model);
    let gate_rms = effective_recording_rms(rms, raw_rms, active_gain);
    if stream_error {
        telemetry.input_health("capture_stream_failed");
        if !capture_is_usable(captured_audio.duration_ms, gate_rms, min_rms) {
            telemetry.failed_at(Stage::Capture, FailureCategory::CaptureFailed);
            show_error_pill(&app, AUDIO_STREAM_ERROR_MESSAGE).await;
            return Err(anyhow::anyhow!(AUDIO_STREAM_ERROR_MESSAGE));
        }
        emit_error(&app, AUDIO_STREAM_PARTIAL_MESSAGE);
    }
    telemetry.recording_finished(captured_audio.duration_ms);
    if captured_audio.duration_ms < MIN_RECORDING_MS || gate_rms < min_rms {
        state::note_sensitivity_rejection(&state);
        hide_pill(&app);
        telemetry.discarded(gate_rejection(captured_audio.duration_ms, rms));
        if captured_audio.duration_ms < MIN_RECORDING_MS {
            anyhow::bail!("Recording too short");
        }
        anyhow::bail!("Audio too quiet - check your mic");
    }

    if let Some(realtime) = realtime_reuse {
        match realtime.finish(captured_audio.samples_16k.len()).await {
            Ok(samples) => {
                log::info!("pipeline: real-time RE-USE completed");
                captured_audio = CapturedAudio::from_samples(samples, 16_000, captured_audio.duration_ms);
            },
            Err(_) => {
                crate::media::nvidia_reuse::mark_realtime_failed();
                log::warn!("pipeline: real-time RE-USE failed; using the original recording");
            },
        }
    }
    if nvidia_reuse && crate::media::nvidia_reuse::selected_and_ready() {
        if let Ok(wav) = captured_audio.wav_bytes() {
            match crate::media::nvidia_reuse::enhance(wav, captured_audio.samples_16k.len()).await {
                Ok(samples) => captured_audio = CapturedAudio::from_samples(samples, 16_000, captured_audio.duration_ms),
                Err(_) => {
                    crate::media::nvidia_reuse::mark_failed();
                    log::warn!("pipeline: NVIDIA RE-USE failed; using the original recording");
                },
            }
        }
    }

    let cfg = store::load_pipeline_config(&settings_store);

    if let Err(ChainProblem { category, message }) = validate_transcription_chain(&cfg, None) {
        telemetry.failed_at(Stage::Preprocessing, category);
        hide_pill(&app);
        anyhow::bail!(message);
    }

    emit_pill_stage(&app, "transcribing");
    telemetry.start_stage(Stage::Transcription);
    let mut transcribed: Option<String> = None;
    let mut last_err: Option<anyhow::Error> = None;
    let mut chain = chain_for_recording(transcription_model_chain(&cfg), &cfg.transcription_language, captured_audio.duration_ms as i64);
    let mut next_index = 0;
    while let Some((provider_id, model)) = chain.get(next_index).cloned() {
        let index = next_index;
        next_index += 1;
        let language = cfg.transcription_language.clone();
        let key = cfg.key_for_request(&provider_id);
        match transcribe_any(
            &app,
            &captured_audio,
            &provider_id,
            &cfg.custom_providers,
            if key.is_empty() {
                None
            } else {
                Some(key.as_str())
            },
            &language,
            &model,
            0,
            &cfg.speech_vocabulary,
        )
        .await
        {
            Ok(text) if !text.is_empty() => {
                if index > 0 {
                    telemetry.fallback("transcription");
                }
                telemetry.complete_stage(Some(&format!("{provider_id}/{model}/transcription")));
                transcribed = Some(text);
                break;
            }
            Ok(_) => telemetry.provider_unusable(
                Stage::Transcription,
                &provider_id,
                &model,
                FailureCategory::EmptyResponse,
            ),
            Err(e) => {
                telemetry.provider_failed(Stage::Transcription, &provider_id, &model, &e);
                let retryable = crate::api::is_retryable_provider_error(&e);
                log::warn!(
                    "pipeline: transcription provider failed gen=0 provider={} model={} retryable={} error={}",
                    provider_id,
                    model,
                    retryable,
                    trim_err(&e.to_string())
                );
                after_sync_failure(&mut chain, next_index, &provider_id, &model, &e);
                note_error(&mut last_err, e);
            }
        }
    }

    hide_pill(&app);

    match transcribed {
        Some(text) => {
            let normalized = normalize_transcription_math_artifacts(&text);
            let normalized = strip_trailing_hallucination(&strip_hallucinated_suffix(&normalized));
            let normalized = crate::system::text::collapse_degenerate_word_runs(&normalized);
            if !has_spoken_content(&normalized) || is_transcription_hallucination(&normalized) {
                telemetry.discarded(FailureCategory::EmptyResponse);
                state::note_sensitivity_rejection(&state);
                hide_pill(&app);
                anyhow::bail!("Recording was too quiet — nothing was transcribed");
            }
            telemetry.insertion_attempted();
            telemetry.delivered("event_only", normalized.split_whitespace().count() as i64);
            state::note_sensitivity_success(&state);
            Ok(normalized)
        }
        None => {
            telemetry.transcription_failed();
            Err(last_err.unwrap_or_else(|| {
                anyhow::anyhow!("Transcription failed: no model in chain produced output")
            }))
        }
    }
}

pub async fn run_pipeline(app: AppHandle, state: SharedState) {
    run_pipeline_with_delivery(app, state, false, None, None).await;
}

pub async fn run_pipeline_event_only(app: AppHandle, state: SharedState) {
    run_pipeline_with_delivery(app.clone(), state.clone(), true, None, None).await;
    announce_setup_try_ended(&app, &state);
}

/// Tells setup that its test is over. Some endings send no text and no error, for example when
/// only a filler word or a breath was heard, and setup would wait for them forever.
/// Says nothing while a recording is still being worked on, whose own end follows.
pub(crate) fn announce_setup_try_ended(app: &AppHandle, state: &SharedState) {
    if lock_state(state).is_ok_and(|st| st.lifecycle.is_idle()) {
        app.emit("verenu:setup-try-ended", ()).ok();
    }
}

/// Finishes the recording that owns `ended_early`, if it is still the current one.
pub(crate) async fn run_pipeline_for_ended_capture(
    app: AppHandle,
    state: SharedState,
    event_only: bool,
    ended_early: Arc<std::sync::atomic::AtomicBool>,
) {
    let for_setup = event_only && !is_for_app(&app);
    run_pipeline_with_delivery(app.clone(), state.clone(), event_only, None, Some(ended_early)).await;
    if for_setup {
        announce_setup_try_ended(&app, &state);
    }
}

struct ProvidedCapture {
    audio: CapturedAudio,
    generation: u64,
    context: crate::core::context::ResolvedContextIdentity,
    process_name: String,
}

#[cfg(all(
    debug_assertions,
    any(
        all(feature = "dev-session", desktop),
        all(feature = "android-local-testing", target_os = "android")
    )
))]
pub(crate) async fn run_provided_audio(
    app: AppHandle,
    state: SharedState,
    audio: CapturedAudio,
    context: crate::core::context::ResolvedContextIdentity,
    process_name: String,
    domain: Option<String>,
) -> Result<(), String> {
    let mut context = context;
    context.website_domain = domain.as_deref().and_then(crate::core::browser_probe::extract_domain);
    let generation = state::reserve_provided_capture(&state)?;
    if let Some(analytics) = app.try_state::<crate::analytics::Analytics>() {
        let run_id = analytics.new_run_id();
        analytics.dictation_started(&run_id, false, false);
        if let Ok(mut st) = lock_state(&state) {
            st.analytics_run_id = Some(run_id);
        }
    }
    run_pipeline_with_delivery(
        app,
        state,
        true,
        Some(ProvidedCapture {
            audio,
            generation,
            context,
            process_name,
        }),
        None,
    )
    .await;
    Ok(())
}

fn should_hide_orphaned_pill(lifecycle_is_idle: bool, pill_state: &str) -> bool {
    lifecycle_is_idle && matches!(pill_state, "recording" | "handsfree")
}

async fn wait_for_cancel(rx: &mut tokio::sync::watch::Receiver<bool>) {
    loop {
        if *rx.borrow() {
            return;
        }
        if rx.changed().await.is_err() {
            return;
        }
    }
}

fn merge_prepend_audio(
    prev: CapturedAudio,
    next: CapturedAudio,
    active_gain: f32,
) -> anyhow::Result<(CapturedAudio, f32, f32)> {
    let prev_duration_ms = prev.duration_ms;
    let mut samples =
        Arc::try_unwrap(prev.samples_16k).unwrap_or_else(|samples| (*samples).clone());
    if samples.len().saturating_add(next.samples_16k.len()) > audio::MAX_RECORDING_SAMPLES {
        anyhow::bail!("combined recording exceeds the duration cap");
    }
    samples.extend_from_slice(&next.samples_16k);
    let merged_rms = audio::rms_f32(&samples);
    let duration_ms = prev_duration_ms + next.duration_ms;
    let merged = CapturedAudio::from_samples(samples, 16_000, duration_ms);
    let merged_raw_rms = if active_gain > 0.0 {
        merged_rms / active_gain
    } else {
        merged_rms
    };
    Ok((merged, merged_rms, merged_raw_rms))
}

async fn run_pipeline_with_delivery(
    app: AppHandle,
    state: SharedState,
    event_only: bool,
    provided: Option<ProvidedCapture>,
    ended_early: Option<Arc<std::sync::atomic::AtomicBool>>,
) {
    let started_at = std::time::Instant::now();
    // From before the next dictation can start.
    let closing = failover::Closing::begin();
    let handoff = if let Some(input) = &provided {
        Some((
            None,
            crate::core::window_geometry::WindowTarget::default(),
            None,
            input.generation,
            None,
            input.context.clone(),
            RunIds { analytics: state::analytics_run_id(&state), ..Default::default() },
        ))
    } else {
        state::take_recording_for_stopping(&state, ended_early.as_ref()).map(
            |(session, target, mic, generation, prepend, context, ids)| {
                (Some(session), target, mic, generation, prepend, context, ids)
            },
        )
    };
    let Some((
        session,
        target,
        exclusive_mic_session_id,
        generation,
        prepend_audio,
        resolved_context_identity,
        ids,
    )) = handoff
    else {
        if ended_early.is_some() {
            return;
        }
        log::debug!("pipeline: no session - recording never started or was already consumed");
        if should_hide_orphaned_pill(
            lock_state(&state).is_ok_and(|st| st.lifecycle.is_idle()),
            &current_pill_state(),
        ) {
            hide_pill(&app);
        }
        return;
    };
    let work = work_on_recording(StoppedRecording {
        app: app.clone(),
        state,
        event_only,
        provided,
        ended_early: ended_early.is_some(),
        started_at,
        session,
        target,
        exclusive_mic_session_id,
        generation,
        prepend_audio,
        resolved_context_identity,
        ids,
        closing,
    });
    queue::RUN.scope(generation, work).await;
    settle_pill(&app);
}

struct StoppedRecording {
    app: AppHandle,
    state: SharedState,
    event_only: bool,
    provided: Option<ProvidedCapture>,
    ended_early: bool,
    started_at: std::time::Instant,
    session: Option<audio::RecordingSession>,
    target: crate::core::window_geometry::WindowTarget,
    exclusive_mic_session_id: Option<u64>,
    generation: u64,
    prepend_audio: Option<CapturedAudio>,
    resolved_context_identity: crate::core::context::ResolvedContextIdentity,
    ids: RunIds,
    closing: failover::Closing,
}

/// Everything after the microphone closes. The user may start another dictation meanwhile.
async fn work_on_recording(recording: StoppedRecording) {
    let StoppedRecording {
        app,
        state,
        event_only,
        provided,
        ended_early,
        started_at,
        session,
        target,
        exclusive_mic_session_id,
        generation,
        prepend_audio,
        resolved_context_identity,
        mut ids,
        closing,
    } = recording;
    let _end = queue::EndOnDrop { state: state.clone(), generation };
    let _in_use = ids.recovery.as_deref().map(failover::InUse::new);
    let app_session = lock_state(&state).ok().and_then(|st| st.current_app().cloned());
    let for_app = app_session.is_some();
    if ended_early || for_app {
        crate::core::hotkey::set_handless_active(false);
    }
    let trace = diagnostics::start_trace("dictation", None);
    let mut trace_guard = PipelineDiagnosticsGuard::new(trace);
    let telemetry = PipelineTelemetry::new(
        app.try_state::<crate::analytics::Analytics>()
            .map(|a| a.inner().clone()),
        ids.analytics.clone(),
    )
    .with_archive(crate::data::archive::Draft::start(&app))
    .with_steps(&app)
    .for_app(app_session);
    telemetry.context(
        resolved_context_identity.id != db::EVERYWHERE_CONTEXT_ID,
        false,
    );
    let _media_pause_guard = crate::system::media_control::DictationMediaPauseGuard::new();

    let caps_lock_on = crate::core::hotkey::caps_lock_is_on();

    let process_name = provided
        .as_ref()
        .map(|input| input.process_name.clone())
        // Setup's test is spoken into Verenu itself, not into another app.
        .or_else(|| if event_only { Some("verenu".into()) } else { target.process_name() })
        .unwrap_or_else(|| "unknown".into())
        .to_lowercase();
    let db_handle = app.state::<DbHandle>().inner().clone();
    let resolved_context = db::query_context(&db_handle, resolved_context_identity.id).ok();
    let context_id = resolved_context_identity.id;
    log::info!("pipeline: start gen={generation} target_id={}", target.id);

    if let Some(session) = &session {
        session.active.store(false, Ordering::Relaxed);
    }
    crate::media::sound::cancel_pending_start();
    show_pill(&app, "processing");
    emit_pill_stage(&app, "transcribing");

    let audio_cfg = match store::settings_snapshot(&app) {
        Ok(s) => store::load_audio_config(&s),
        Err(e) => {
            log::warn!("pipeline: failed to load audio config, using defaults: {e}");
            store::AudioConfig::default()
        }
    };
    let active_gain = audio_cfg.mic_gain;
    let sensitivity_level = state::current_sensitivity_level(&state);
    let min_rms = recording_gate_rms_for_sensitivity(active_gain, sensitivity_level);
    log::debug!(
        "pipeline: audio gate active_gain={active_gain:.2} sensitivity_level={sensitivity_level} min_rms={min_rms:.6}"
    );

    let stage_audio = std::time::Instant::now();
    let audio_span = diagnostics::start_span(
        trace_guard.trace_id(),
        "audio_preparation",
        Some("capture"),
        None,
    );
    let capture = if let Some(input) = provided {
        let rms = audio::rms_f32(&input.audio.samples_16k);
        let realtime_reuse = if audio_cfg.noise_reduction && audio_cfg.nvidia_reuse_enabled
            && audio_cfg.nvidia_reuse_realtime_enabled && crate::media::nvidia_reuse::nvidia_reuse_realtime_ready()
        {
            crate::media::nvidia_reuse::RuntimeUse::acquire().ok().map(|runtime_use| {
                let immediate = store::settings_snapshot(&app).ok().map(|settings| store::load_pipeline_config(&settings))
                    .is_some_and(|config| config.local_model_memory_policy == "unload_immediately");
                let recording = crate::media::realtime_reuse::start(crate::media::nvidia_reuse::runtime_dir(), immediate, runtime_use);
                recording.sender().send(&input.audio.samples_16k);
                recording
            })
        } else { None };
        Ok(StoppedCapture {
            audio: input.audio,
            nvidia_reuse: audio_cfg.noise_reduction && audio_cfg.nvidia_reuse_enabled && !audio_cfg.nvidia_reuse_realtime_enabled,
            realtime_reuse,
            rms,
            raw_rms: rms,
            stream_error: false,
            recovery_write_failed: false,
            speech_model: None,
        })
    } else if let Some(session) = session {
        stop_and_capture_audio(&app, session, exclusive_mic_session_id).await
    } else {
        Err(FailureCategory::Internal)
    };
    let stopped_capture = match capture {
        Ok(capture) => capture,
        Err(category) => {
            if category == FailureCategory::CaptureFailed {
                telemetry.input_health("capture_stream_failed");
            }
            telemetry.capture_ended(category);
            state::leave_stopping_if_owned(&state, generation);
            return;
        }
    };
    let StoppedCapture {
        audio: mut captured_audio,
        nvidia_reuse,
        realtime_reuse,
        mut rms,
        mut raw_rms,
        stream_error,
        recovery_write_failed,
        speech_model,
    } = stopped_capture;
    if recovery_write_failed {
        ids.recovery = None;
    }
    let has_prepend = prepend_audio.is_some();
    if let Some(prev) = prepend_audio {
        let (merged, merged_rms, merged_raw_rms) =
            match merge_prepend_audio(prev, captured_audio, active_gain) {
                Ok(merged) => merged,
                Err(err) => {
                    log::error!("pipeline: {err}");
                    telemetry.failed_at(Stage::Capture, FailureCategory::AudioTooLong);
                    reject_with_pill(&app, "Failed to prepare recording audio");
                    abandon_live_recovery(&telemetry);
                    state::leave_stopping_if_owned(&state, generation);
                    return;
                }
            };
        captured_audio = merged;
        rms = merged_rms;
        raw_rms = merged_raw_rms;
    }
    let silence_floor = silence_floor_gate_rms_for_sensitivity(active_gain, sensitivity_level);
    if stream_error {
        telemetry.input_health("capture_stream_failed");
        let gate_rms = effective_recording_rms(rms, raw_rms, active_gain);
        if !capture_is_usable(captured_audio.duration_ms, gate_rms, silence_floor) {
            telemetry.failed_at(Stage::Capture, FailureCategory::CaptureFailed);
            abandon_live_recovery(&telemetry);
            show_error_pill(&app, AUDIO_STREAM_ERROR_MESSAGE).await;
            state::leave_stopping_if_owned(&state, generation);
            return;
        }
        emit_error(&app, AUDIO_STREAM_PARTIAL_MESSAGE);
    }
    telemetry.recording_finished(captured_audio.duration_ms);
    archive_audio(&telemetry, &captured_audio);
    if !validate_captured_audio(
        &app,
        &captured_audio,
        rms,
        raw_rms,
        silence_floor,
        active_gain,
    ) {
        telemetry.discarded(gate_rejection(captured_audio.duration_ms, rms));
        state::note_sensitivity_rejection(&state);
        abandon_live_recovery(&telemetry);
        state::leave_stopping_if_owned(&state, generation);
        return;
    }
    if audio_cfg.sound_effects_volume > 0.0 && !pill::is_overtaken(&app) {
        crate::media::sound::set_volume(audio_cfg.sound_effects_volume);
        crate::media::sound::play(crate::media::sound::SoundCue::Stop);
    }
    log::debug!(
        "pipeline: audio accepted duration_ms={} wav_bytes={} stage_ms={}",
        captured_audio.duration_ms,
        44 + captured_audio.samples_16k.len() * 2,
        stage_audio.elapsed().as_millis()
    );
    if let Some(span) = audio_span {
        let _ = diagnostics::finish_span(&span, OperationOutcome::Success);
    }
    let (cancel_tx, mut cancel_rx) = tokio::sync::watch::channel(false);
    let active = ActivePipeline {
        generation,
        cancel_tx,
        captured_audio: captured_audio.clone(),
        context: resolved_context_identity.clone(),
        target: target.clone(),
        for_app,
        ids: ids.clone(),
    };
    {
        let started = ids.started_at_unix;
        if let Some(id) = &ids.recovery {
            let started = if started != 0 {
                started
            } else {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0)
            };
            failover::commit_capture_with_context(
                &captured_audio,
                id,
                failover::FailoverKind::Processing,
                started,
                Some(resolved_context_identity.id),
            );
        }
    }
    drop(closing);
    if !state::install_processing(&state, generation, active) {
        telemetry.cancelled();
        return;
    }
    // The app can cancel while the microphone closes, when there is nothing to take yet.
    if telemetry.app().is_some_and(|app| app.is_finished()) {
        telemetry.cancelled();
        if state::leave_processing_if_owned(&state, generation) {
            hide_pill(&app);
        }
        return;
    }

    if let Some(realtime) = realtime_reuse {
        if !has_prepend {
            let result = tokio::select! {
                result = realtime.finish(captured_audio.samples_16k.len()) => Some(result),
                _ = wait_for_cancel(&mut cancel_rx) => None,
            };
            match result {
                Some(Ok(samples)) => {
                    log::info!("pipeline: real-time RE-USE completed");
                    captured_audio = CapturedAudio::from_samples(samples, 16_000, captured_audio.duration_ms);
                },
                Some(Err(_)) => {
                    crate::media::nvidia_reuse::mark_realtime_failed();
                    log::warn!("pipeline: real-time RE-USE failed; using the original recording");
                },
                None => {
                    telemetry.cancelled();
                    state::leave_processing_if_owned(&state, generation);
                    return;
                }
            }
        }
    }
    if nvidia_reuse && !has_prepend {
        if crate::media::nvidia_reuse::selected_and_ready() {
            let reuse_started = std::time::Instant::now();
            let enhanced = match captured_audio.wav_bytes() {
                Ok(wav) => {
                    tokio::select! {
                        result = crate::media::nvidia_reuse::enhance(wav, captured_audio.samples_16k.len()) => Some(result),
                        _ = wait_for_cancel(&mut cancel_rx) => None,
                    }
                }
                Err(error) => Some(Err(error)),
            };
            match enhanced {
                Some(Ok(samples)) => {
                    log::info!("pipeline: NVIDIA RE-USE completed elapsed_ms={}", reuse_started.elapsed().as_millis());
                    captured_audio = CapturedAudio::from_samples(samples, 16_000, captured_audio.duration_ms);
                }
                Some(Err(_)) => {
                    crate::media::nvidia_reuse::mark_failed();
                    log::warn!("pipeline: NVIDIA RE-USE failed; using the original recording");
                },
                None => {
                    telemetry.cancelled();
                    state::leave_processing_if_owned(&state, generation);
                    return;
                }
            }
        } else {
            log::warn!("pipeline: NVIDIA RE-USE unavailable; using the original recording");
        }
    }

    let vad_samples = captured_audio.samples_16k.clone();
    let vad_handle = tokio::task::spawn_blocking(move || {
        let started = std::time::Instant::now();
        let result = crate::media::vad::analyze_speech_with_sensitivity(
            speech_model,
            &vad_samples,
            active_gain,
            sensitivity_level,
        );
        (result, started.elapsed())
    });

    let stage_config = std::time::Instant::now();
    let config_span = diagnostics::start_span(
        trace_guard.trace_id(),
        "context_resolution",
        Some("context"),
        None,
    );
    let (mut cfg, profile) =
        match open_config_and_context(&app, &process_name, resolved_context.as_ref()).await {
            Ok(config) => config,
            Err(category) => {
                telemetry.failed_at(Stage::Preprocessing, category);
                state::leave_processing_if_owned(&state, generation);
                return;
            }
        };
    cfg.t3_skill_catalog = resolved_context_identity.t3_skills.clone();
    if for_app {
        // The phrase would hand the clipboard to the app.
        cfg.clipboard_phrase_enabled = false;
        // Its text goes to the app, which presses its own keys.
        cfg.send_phrase_enabled = false;
        cfg.auto_learn_enabled = false;
    }
    // Noise removal may have replaced the samples, and this is what gets transcribed.
    archive_audio(&telemetry, &captured_audio);
    record_config(&telemetry, &cfg, &profile, &process_name, &resolved_context_identity);
    emit_pill_context(&app, &resolved_context_identity.label);
    stages_style::announce_cleanup(&app, &cfg);
    log::debug!(
        "pipeline: config t_provider={} c_provider={} t_model={} c_model={} cleanup_enabled={} intensity={} profile={}",
        cfg.transcription_provider,
        cfg.cleanup_provider,
        cfg.transcription_default_model,
        cfg.cleanup_default_model,
        cfg.cleanup_enabled,
        cfg.cleanup_intensity,
        profile
    );
    if let Some(span) = config_span {
        let _ = diagnostics::finish_span(&span, OperationOutcome::Success);
    }
    log::debug!(
        "pipeline: context resolved stage_ms={}",
        stage_config.elapsed().as_millis()
    );

    if *cancel_rx.borrow() {
        telemetry.cancelled();
        state::leave_processing_if_owned(&state, generation);
        return;
    }

    let retry_captured_at = std::time::Instant::now();
    // Retry would insert the app's text into a window.
    let retry = (!for_app).then(|| RetryCapture {
        speech_vocabulary: cfg.speech_vocabulary.clone(),
        audio: captured_audio.clone(),
        captured_at: retry_captured_at,
        target: target.clone(),
        process_name: process_name.clone(),
        context: resolved_context_identity.clone(),
        profile: profile.clone(),
        paste_in_chunks: cfg.paste_in_chunks,
        caps_lock_on,
        before: Vec::new(),
    });
    if let (Some(retry), Ok(mut st)) = (&retry, lock_state(&state)) {
        if st.is_current(generation) {
            st.retry_capture = Some(retry.clone());
            st.retry_is_newest = true;
        }
    }
    let keep_failed = || {
        if let Some(retry) = &retry {
            queue::keep_failed(&state, generation, retry);
        }
    };

    let vad_span = diagnostics::start_span(trace_guard.trace_id(), "vad_gate", Some("vad"), None);
    telemetry.capture_closed();
    telemetry.start_stage(Stage::Vad);
    let (vad_result, vad_duration) = tokio::select! {
        result = vad_handle => match result {
            Ok((Ok(result), duration)) => (Some(result), Some(duration)),
            Ok((Err(e), duration)) => {
                log::warn!("pipeline: VAD analysis failed, falling back to RMS-only gate: {e}");
                (None, Some(duration))
            }
            Err(e) => {
                log::warn!("pipeline: VAD task panicked, falling back to RMS-only gate: {e}");
                (None, None)
            }
        },
        _ = wait_for_cancel(&mut cancel_rx) => {
            log::info!("pipeline: cancelled gen={generation} (awaiting VAD gate)");
            telemetry.cancelled();
            state::leave_processing_if_owned(&state, generation);
            return;
        }
    };
    if !passes_speech_gate(
        &app,
        rms,
        raw_rms,
        min_rms,
        active_gain,
        vad_result.as_ref(),
    ) {
        telemetry.discarded(FailureCategory::VadRejected);
        state::note_sensitivity_rejection(&state);
        state::leave_processing_if_owned(&state, generation);
        return;
    }
    if let Some(span) = vad_span {
        let _ = diagnostics::finish_span(&span, OperationOutcome::Success);
    }
    telemetry.input_health(if vad_result.is_some() {
        "vad_passed"
    } else {
        "vad_internal_failure"
    });
    telemetry.complete_stage_with_duration(None, vad_duration);

    let stage_transcribe = std::time::Instant::now();
    telemetry.start_stage(Stage::Transcription);
    let transcription_span =
        if cfg.dual_transcription_enabled && transcription_model_chain(&cfg).len() > 1 {
            diagnostics::start_parallel_span(
                trace_guard.trace_id(),
                "transcription",
                Some("transcription"),
                None,
                Some("dual-transcription"),
            )
        } else {
            diagnostics::start_span(
                trace_guard.trace_id(),
                "transcription",
                Some("transcription"),
                None,
            )
        };
    let transcribe_race = tokio::select! {
        r = run_transcription(&app, &captured_audio, &cfg, generation, &telemetry) => Some(r),
        _ = wait_for_cancel(&mut cancel_rx) => {
            log::info!("pipeline: cancelled gen={generation} (during transcription)");
            None
        }
    };
    captured_audio.clear_wav_cache();
    let Some(transcribe_outcome) = transcribe_race else {
        telemetry.cancelled();
        state::leave_processing_if_owned(&state, generation);
        return;
    };
    let Ok((raw_unorm, api_used, alternate)) = transcribe_outcome else {
        telemetry.transcription_failed();
        keep_failed();
        if state::leave_processing_if_owned(&state, generation) {
            emit_pipeline_failed(&app);
        }
        return;
    };
    telemetry.complete_stage(Some(&api_used));
    if alternate.is_some() {
        telemetry.feature("dual_transcription");
    }

    let raw = normalize_transcription_math_artifacts(&raw_unorm);
    let raw_chars_before_strip = raw.chars().count();
    let raw = if alternate
        .as_ref()
        .is_some_and(|candidate| candidate.text.trim().eq_ignore_ascii_case(raw.trim()))
    {
        raw
    } else {
        strip_trailing_hallucination(&strip_hallucinated_suffix(&raw))
    };
    if raw.chars().count() != raw_chars_before_strip {
        log::warn!(
            "pipeline: trimmed trailing hallucination provider={} chars_before={} chars_after={}",
            api_used,
            raw_chars_before_strip,
            raw.chars().count()
        );
    }
    let raw_chars_before_collapse = raw.chars().count();
    let raw = crate::system::text::collapse_degenerate_word_runs(&raw);
    if raw.chars().count() != raw_chars_before_collapse {
        log::warn!(
            "pipeline: collapsed degenerate word run provider={} chars_before={} chars_after={}",
            api_used,
            raw_chars_before_collapse,
            raw.chars().count()
        );
    }
    log::debug!(
        "pipeline: transcription ok provider={} raw_chars={}",
        api_used,
        raw.chars().count()
    );
    let (raw, alternate, press_enter) = send_phrase::strip_transcripts(raw, alternate, &cfg);
    let raw_words = raw.split_whitespace().count();
    telemetry.words(raw_words);
    archive_transcript(&telemetry, &raw, &api_used, alternate.as_ref());
    if let Some(span) = transcription_span {
        let _ = diagnostics::finish_span_with(
            &span,
            SpanFinish {
                outcome: OperationOutcome::Success,
                provider: Some(api_used.clone()),
                measurements: [("raw_words".to_owned(), raw_words as f64)]
                    .into_iter()
                    .collect(),
                ..SpanFinish::default()
            },
        );
    }
    if captured_audio.duration_ms >= 3000 {
        let words_per_sec = raw_words as f64 / (captured_audio.duration_ms as f64 / 1000.0);
        log::debug!(
            "pipeline: transcription completeness words={} duration_ms={} words_per_sec={:.2}",
            raw_words,
            captured_audio.duration_ms,
            words_per_sec
        );
    }
    log::debug!(
        "pipeline: transcription stage_ms={}",
        stage_transcribe.elapsed().as_millis()
    );

    if press_enter && !has_spoken_content(&raw) {
        telemetry.discarded(FailureCategory::EmptyResponse);
        log::info!("pipeline: only the send phrase was spoken");
        if state::leave_processing_if_owned(&state, generation) {
            pill::show_hint_pill(&app, NOTHING_TO_SEND);
        }
        return;
    }
    if !has_spoken_content(&raw) || is_transcription_hallucination(&raw) {
        telemetry.discarded(FailureCategory::EmptyResponse);
        log::warn!(
            "pipeline: transcription had no spoken content or matched a hallucination pattern, dropping silently raw_chars={}",
            raw.chars().count()
        );
        if state::leave_processing_if_owned(&state, generation) {
            hide_pill(&app);
        }
        return;
    }

    if *cancel_rx.borrow() {
        telemetry.cancelled();
        state::leave_processing_if_owned(&state, generation);
        return;
    }

    let (raw_for_cleanup, clipboard_plan, clipboard_warning) =
        prepare_clipboard_phrase(&cfg, &raw).await;
    let clipboard_instruction = clipboard_plan
        .as_ref()
        .map(clipboard_phrase::cleanup_instruction);

    let stage_cleanup = std::time::Instant::now();
    telemetry.start_stage(Stage::Cleanup);
    let cleanup_span = diagnostics::start_span(
        trace_guard.trace_id(),
        "cleanup_and_snippets",
        Some("cleanup"),
        None,
    );
    let cleanup_will_run_llm = should_run_cleanup_llm(
        cfg.cleanup_enabled,
        has_cleanup_key_in_chain(&cfg),
        true,
        &cfg.cleanup_intensity,
        &profile,
        cfg.cleanup_intensity == "none" && alternate.is_some(),
    );
    if cleanup_will_run_llm {
        telemetry.feature("cleanup");
        emit_pill_stage(&app, "cleaning");
    }
    let cleanup_race = tokio::select! {
        r = run_cleanup_and_snippets(&app, &raw_for_cleanup, alternate.as_ref(), &cfg, &profile, None, context_id, clipboard_instruction.as_deref(), generation, &telemetry) => Some(r),
        _ = wait_for_cancel(&mut cancel_rx) => {
            log::info!("pipeline: cancelled gen={generation} (during cleanup)");
            None
        }
    };
    let Some(cleanup_outcome) = cleanup_race else {
        telemetry.cancelled();
        state::leave_processing_if_owned(&state, generation);
        return;
    };
    let Ok((final_text, dict_entries, cleanup_cache_key, cleanup_cache_result_hash, cleanup_api_used, snippet_expansions)) = cleanup_outcome
    else {
        telemetry.failed(FailureCategory::Internal);
        keep_failed();
        if state::leave_processing_if_owned(&state, generation) {
            emit_pipeline_failed(&app);
        }
        return;
    };
    telemetry.complete_stage((!cleanup_api_used.is_empty()).then_some(cleanup_api_used.as_str()));
    if !has_deliverable_cleanup(&final_text, &cfg, &cleanup_api_used) {
        telemetry.discarded(FailureCategory::EmptyResponse);
        if state::leave_processing_if_owned(&state, generation) { hide_pill(&app); }
        return;
    }
    let api_used = append_cleanup_api_used(api_used, &cleanup_api_used);
    log::debug!(
        "pipeline: cleanup/snippets ok final_chars={} dict_entries={}",
        final_text.chars().count(),
        dict_entries.len()
    );
    if let Some(span) = cleanup_span {
        let _ = diagnostics::finish_span_with(
            &span,
            SpanFinish {
                outcome: OperationOutcome::Success,
                provider: (!cleanup_api_used.is_empty()).then_some(cleanup_api_used.clone()),
                measurements: [("dictionary_entries".to_owned(), dict_entries.len() as f64)]
                    .into_iter()
                    .collect(),
                ..SpanFinish::default()
            },
        );
    }
    log::debug!(
        "pipeline: cleanup stage_ms={}",
        stage_cleanup.elapsed().as_millis()
    );

    if !queue::enter_finalizing_in_turn(&state, generation).await {
        telemetry.cancelled();
        return;
    }
    emit_pill_stage(&app, "pasting");

    let finalize_span = diagnostics::start_span(
        trace_guard.trace_id(),
        "finalize_and_inject",
        Some("injection"),
        None,
    );
    let entry = match finalize_pipeline_completion(
        &app,
        &state,
        PipelineCompletionContext {
            telemetry: Some(&telemetry),
            raw: &raw,
            final_text_before_dict: &final_text,
            clipboard_plan: clipboard_plan.as_ref(),
            clipboard_warning,
            dict_entries: &dict_entries,
            snippet_expansions,
            duration_ms: captured_audio.duration_ms,
            api_used: &api_used,
            target_hwnd: target.id,
            target: target.clone(),
            cfg: &cfg,
            press_enter,
            profile: &profile,
            process_name: process_name.clone(),
            cleanup_cache_key,
            cleanup_cache_result_hash,
            captured_at: retry_captured_at,
            event_only,
            caps_lock_on,
            context: resolved_context_identity,
            recovery_id: ids.recovery.as_deref(),
        },
    )
    .await
    {
        Ok(entry) => {
            if let Some(ref span) = finalize_span {
                let _ = diagnostics::finish_span(span, OperationOutcome::Success);
            }
            entry
        }
        Err(e) => {
            if let Some(ref span) = finalize_span {
                let _ = diagnostics::finish_span(span, OperationOutcome::Failure);
            }
            log::error!("pipeline finalize failed: {e}");
            telemetry.failed_at(Stage::Formatting, FailureCategory::StorageFailed);
            keep_failed();
            state::leave_finalizing(&state, generation);
            return;
        }
    };
    state::leave_finalizing(&state, generation);
    state::note_sensitivity_success(&state);

    log::info!(
        "pipeline: completed gen={generation} words={} duration_ms={} elapsed_ms={}",
        entry.words,
        captured_audio.duration_ms,
        started_at.elapsed().as_millis()
    );
    trace_guard.success();
}

/// The dictation was only the send phrase. Nothing landed, so nothing is sent.
const NOTHING_TO_SEND: &str = "There was no text to send";

fn archive_audio(telemetry: &PipelineTelemetry, audio: &CapturedAudio) {
    telemetry.archive(|draft| {
        draft.set("audio_ms", serde_json::json!(audio.duration_ms));
        draft.audio(&audio.samples_16k, audio.sample_rate);
    });
}

fn archive_transcript(
    telemetry: &PipelineTelemetry,
    raw: &str,
    api_used: &str,
    alternate: Option<&TranscriptCandidate>,
) {
    telemetry.archive(|draft| {
        draft.set("raw_transcript", serde_json::json!(raw));
        draft.set("transcription_model", serde_json::json!(api_used.split(';').next().map(|part| {
            let part = part.strip_prefix("primary=").unwrap_or(part);
            part.strip_suffix("/transcription").unwrap_or(part)
        })));
        draft.set("alternate_transcript", serde_json::json!(alternate.map(|candidate| serde_json::json!({
            "text": candidate.text, "model": format!("{}/{}", candidate.provider, candidate.model),
        }))));
    });
}

/// Records where a dictation went and every setting that can change its cleanup prompt.
fn record_config(
    telemetry: &PipelineTelemetry,
    cfg: &store::PipelineConfig,
    profile: &str,
    process_name: &str,
    context: &crate::core::context::ResolvedContextIdentity,
) {
    telemetry.steps(|steps| {
        steps.know_services(&cfg.custom_providers);
        steps.aim_at(process_name);
    });
    telemetry.record(|record| {
        use crate::system::dictation_records::{app, id, AppliedSettings};
        record.app = app(process_name);
        record.context_id = Some(context.id);
        record.matched_website = context.website_domain.is_some();
        record.settings = Some(AppliedSettings {
            transcription_model: id(&cfg.transcription_default_model),
            transcription_fallbacks: cfg.transcription_fallback_models.len(),
            transcription_language: id(&cfg.transcription_language),
            dual_transcription: cfg.dual_transcription_enabled,
            cleanup_enabled: cfg.cleanup_enabled,
            cleanup_model: id(&cfg.cleanup_default_model),
            cleanup_fallbacks: cfg.cleanup_fallback_models.len(),
            cleanup_intensity: id(&cfg.cleanup_intensity),
            cleanup_cache: cfg.cleanup_cache_enabled,
            custom_cleanup_prompt: !cfg.cleanup_prompt_override.trim().is_empty(),
            tone: id(profile),
            contextual_formatting: cfg.contextual_formatting_enabled,
            caps_lock_uppercase: cfg.caps_lock_uppercase_enabled,
            voice_commands: cfg.voice_commands_enabled,
            clipboard_phrase: cfg.clipboard_phrase_enabled,
            send_phrase: cfg.send_phrase_enabled,
            paste_in_chunks: cfg.paste_in_chunks,
            auto_learn: cfg.auto_learn_enabled,
            t3_skills: cfg.t3_skill_catalog.is_some(),
        });
    });
    telemetry.archive(|draft| {
        for key in [&cfg.key_groq, &cfg.key_openai, &cfg.key_google, &cfg.key_assemblyai, &cfg.key_openrouter, &cfg.key_xai]
            .into_iter()
            .chain(cfg.custom_keys.values())
        {
            draft.secret(key);
        }
        draft.set("app", serde_json::json!({
            "process": process_name,
            "context_id": context.id,
            "context_name": context.label,
            "website": context.website_domain,
            "profile": profile,
        }));
        draft.set("settings", serde_json::json!({
            "prompt_version": stages_cleanup::CLEANUP_PROMPT_VERSION,
            "cleanup_enabled": cfg.cleanup_enabled,
            "cleanup_intensity": cfg.cleanup_intensity,
            "default_tone": cfg.default_tone,
            "cleanup_models": chains::cleanup_model_chain(cfg).iter().map(|(provider, model)| format!("{provider}/{model}")).collect::<Vec<_>>(),
            "transcription_models": chains::transcription_model_chain(cfg).iter().map(|(provider, model)| format!("{provider}/{model}")).collect::<Vec<_>>(),
            "transcription_language": cfg.transcription_language,
            "dual_transcription_enabled": cfg.dual_transcription_enabled,
            "voice_commands_enabled": cfg.voice_commands_enabled,
            "cleanup_cache_enabled": cfg.cleanup_cache_enabled,
            "clipboard_phrase_enabled": cfg.clipboard_phrase_enabled,
            "send_phrase_enabled": cfg.send_phrase_enabled,
            "caps_lock_uppercase_enabled": cfg.caps_lock_uppercase_enabled,
            "contextual_formatting_enabled": cfg.contextual_formatting_enabled,
            "advanced_model_ui": cfg.advanced_model_ui,
            "cleanup_prompt_override": cfg.cleanup_prompt_override,
            "style_prompt_instructions": cfg.style_prompt_instructions,
            "t3_skills": cfg.t3_skill_catalog.is_some(),
        }));
    });
}

struct PipelineDiagnosticsGuard {
    trace: TraceHandle,
    outcome: OperationOutcome,
}

impl PipelineDiagnosticsGuard {
    fn new(trace: TraceHandle) -> Self {
        Self {
            trace,
            outcome: OperationOutcome::Failure,
        }
    }
    fn trace_id(&self) -> &str {
        &self.trace.trace_id
    }
    fn success(&mut self) {
        self.outcome = OperationOutcome::Success;
    }
}

impl Drop for PipelineDiagnosticsGuard {
    fn drop(&mut self) {
        let _ = diagnostics::finish_trace(&self.trace.trace_id, self.outcome);
    }
}

async fn prepare_clipboard_phrase(
    cfg: &store::PipelineConfig,
    raw: &str,
) -> (
    String,
    Option<clipboard_phrase::ClipboardPhrasePlan>,
    Option<&'static str>,
) {
    if !cfg.clipboard_phrase_enabled
        || clipboard_phrase::replace_phrase_with_marker(raw, &cfg.clipboard_phrase, String::new())
            .is_none()
    {
        return (raw.to_string(), None, None);
    }

    match injection::read_current_clipboard_text()
        .await
        .filter(|text| !text.trim().is_empty())
    {
        Some(text) => {
            match clipboard_phrase::replace_phrase_with_marker(raw, &cfg.clipboard_phrase, text) {
                Some(plan) => (plan.pre_cleanup.clone(), Some(plan), None),
                None => {
                    log::debug!("pipeline: clipboard phrase match disappeared before planning");
                    (raw.to_string(), None, None)
                }
            }
        }
        None => (
            clipboard_phrase::remove_phrase(raw, &cfg.clipboard_phrase),
            None,
            Some("No text in clipboard"),
        ),
    }
}

#[cfg(test)]
mod tests;

fn is_for_app(app: &AppHandle) -> bool {
    app.try_state::<SharedState>()
        .is_some_and(|state| lock_state(&state).is_ok_and(|st| st.current_app().is_some()))
}

/// Tells Verenu's windows about a failed dictation of the user. Another app's failure goes to
/// that app and the pill, so setup does not take it for the user's own try.
fn emit_error(app: &AppHandle, message: &str) {
    if !is_for_app(app) {
        if let Some(state) = app.try_state::<SharedState>() {
            // Asked first, because it takes the same lock.
            let is_overtaken = pill::is_overtaken(app);
            if let Some(mut st) = lock_state(&state).ok().filter(|_| !is_overtaken) {
                st.last_error = Some(message.to_string());
            }
        }
        app.emit("verenu:error", message).ok();
    }
}

/// An app recording has no recovery file. The one on disk is an earlier recording of the user's.
fn abandon_live_recovery(telemetry: &PipelineTelemetry) {
    if telemetry.app().is_none() {
        failover::abandon_live();
    }
}

fn append_cleanup_api_used(api_used: String, cleanup_api_used: &str) -> String {
    if cleanup_api_used.is_empty() {
        api_used
    } else {
        format!("{api_used};cleanup={cleanup_api_used}")
    }
}

pub async fn retry_transcription_impl(
    app: &AppHandle,
    state: &SharedState,
    newest_only: bool,
) -> anyhow::Result<db::RecentEntry> {
    let reservation = state::RetryReservation::new(state).map_err(anyhow::Error::msg)?;
    run_retry(app, state, reservation, newest_only).await
}

/// Starts a retry for the Android pill, which cannot wait for the result. The pill then
/// follows the dictation state, like after a recording, and gets a failure from there.
pub(crate) fn start_retry(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<SharedState>().inner().clone();
    let reservation = state::RetryReservation::new(&state)?;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(error) = run_retry(&app, &state, reservation, true).await {
            log::warn!("pipeline: retry failed error={}", trim_err(&error.to_string()));
        }
    });
    Ok(())
}

/// Shows why a retry failed, and returns the same reason to whoever asked for it.
async fn retry_failure(app: &AppHandle, message: &str) -> anyhow::Error {
    show_error_pill(app, message).await;
    anyhow::Error::msg(message.to_string())
}

/// Every failure here has told the user why by the time it returns.
async fn run_retry(
    app: &AppHandle,
    state: &SharedState,
    reservation: state::RetryReservation,
    newest_only: bool,
) -> anyhow::Result<db::RecentEntry> {
    let Some(generation) = reservation.generation else {
        return retry_all(app, state, None, newest_only).await;
    };
    let result = queue::RUN.scope(generation, retry_all(app, state, Some(generation), newest_only)).await;
    drop(reservation);
    settle_pill(app);
    result
}

/// Several dictations can have failed. Each goes into its own window, in the order they were spoken.
async fn retry_all(
    app: &AppHandle,
    state: &SharedState,
    generation: Option<u64>,
    newest_only: bool,
) -> anyhow::Result<db::RecentEntry> {
    let capture = match state::retry_source(state, newest_only) {
        Ok(capture) => capture,
        Err(reason) => {
            return Err(retry_failure(app, &reason).await);
        }
    };
    state::note_sensitivity_retry(state);
    let mut failure = None;
    let mut last = None;
    for capture in capture.split() {
        let result = retry_one(app, state, capture.clone(), generation).await;
        if let (Err(_), Some(generation)) = (&result, generation) {
            queue::keep_failed(state, generation, &capture);
        }
        match result {
            Ok(entry) => last = Some(entry),
            Err(error) => {
                last = None;
                failure.get_or_insert(error);
            }
        }
    }
    match (failure, last) {
        (None, Some(entry)) => Ok(entry),
        // The text after it replaced the message.
        (Some(error), Some(_)) => Err(retry_failure(app, &error.to_string()).await),
        (error, None) => Err(error.unwrap_or_else(|| anyhow::anyhow!("There is no recording to retry"))),
    }
}

async fn retry_one(
    app: &AppHandle,
    state: &SharedState,
    mut capture: RetryCapture,
    generation: Option<u64>,
) -> anyhow::Result<db::RecentEntry> {
    // The shared state describes the next dictation as soon as that starts.
    let is_current = |st: &AppState| generation.is_none_or(|generation| st.is_current(generation));
    let analytics = app
        .try_state::<crate::analytics::Analytics>()
        .map(|a| a.inner().clone());
    let run_id = analytics.as_ref().map(|a| {
        let id = a.new_run_id();
        a.dictation_started(&id, false, false);
        a.retry_attempted(&id, 2, "user_requested");
        id
    });
    if let Some(mut st) = lock_state(state).ok().filter(|st| is_current(st)) {
        st.analytics_run_id = run_id.clone();
    }
    let telemetry = PipelineTelemetry::new(analytics, run_id)
        .with_archive(crate::data::archive::Draft::start(app));
    capture.target = capture.target.refreshed();
    if let Some(mut st) = lock_state(state).ok().filter(|st| is_current(st)) {
        st.target = capture.target.clone();
        st.pill_placement_stale = true;
    }
    show_pill(app, "processing");
    // After the error has left, or its words would change on the way out.
    let telemetry = telemetry.with_steps(app);
    telemetry.recording_finished(capture.audio.duration_ms);
    archive_audio(&telemetry, &capture.audio);
    telemetry.context(capture.context.id != db::EVERYWHERE_CONTEXT_ID, false);

    let settings_store = match store::settings_snapshot(app) {
        Ok(settings) => settings,
        Err(error) => {
            telemetry.failed_at(Stage::Preprocessing, FailureCategory::StorageFailed);
            log::error!("store: {error}");
            return Err(retry_failure(app, "Verenu could not read its settings. Try again.").await);
        }
    };
    let mut cfg = store::load_pipeline_config(&settings_store);

    if let Err(ChainProblem { category, message }) = validate_transcription_chain(&cfg, None) {
        telemetry.failed_at(Stage::Preprocessing, category);
        return Err(retry_failure(app, &message).await);
    }

    let mapping = resolve_app_mapping(Some(&settings_store), &capture.process_name);
    let db_handle = app.state::<DbHandle>().inner().clone();
    let context = db::query_context(&db_handle, capture.context.id).ok();
    cfg.speech_vocabulary = capture.speech_vocabulary.clone();
    cfg.t3_skill_catalog = capture.context.t3_skills.clone();
    let everywhere_context = db::query_context(&db_handle, db::EVERYWHERE_CONTEXT_ID).ok();
    capture.profile = apply_app_style_overrides(&mut cfg, mapping.as_ref(), context.as_ref(), everywhere_context.as_ref());
    cfg.paste_in_chunks = cfg!(desktop) && capture.paste_in_chunks;
    record_config(&telemetry, &cfg, &capture.profile, &capture.process_name, &capture.context);
    emit_pill_context(app, &capture.context.label);
    stages_style::announce_cleanup(app, &cfg);

    emit_pill_stage(app, "transcribing");
    telemetry.start_stage(Stage::Transcription);
    let (raw_unorm, api_used, alternate) =
        match run_transcription(app, &capture.audio, &cfg, 0, &telemetry).await {
            Ok(transcript) => transcript,
            Err(shown) => {
                telemetry.transcription_failed();
                return Err(anyhow::Error::msg(shown));
            }
        };
    telemetry.complete_stage(Some(&api_used));
    let raw = normalize_transcription_math_artifacts(&raw_unorm);
    let raw = if alternate
        .as_ref()
        .is_some_and(|candidate| candidate.text.trim().eq_ignore_ascii_case(raw.trim()))
    {
        raw
    } else {
        strip_trailing_hallucination(&strip_hallucinated_suffix(&raw))
    };
    let raw = crate::system::text::collapse_degenerate_word_runs(&raw);
    let (raw, alternate, press_enter) = send_phrase::strip_transcripts(raw, alternate, &cfg);
    telemetry.words(raw.split_whitespace().count());
    archive_transcript(&telemetry, &raw, &api_used, alternate.as_ref());
    if press_enter && !has_spoken_content(&raw) {
        telemetry.discarded(FailureCategory::EmptyResponse);
        return Err(retry_failure(app, NOTHING_TO_SEND).await);
    }
    if !has_spoken_content(&raw) || is_transcription_hallucination(&raw) {
        telemetry.discarded(FailureCategory::EmptyResponse);
        log::warn!(
            "pipeline: retry transcription had no spoken content or matched a hallucination pattern, dropping raw_chars={}",
            raw.chars().count()
        );
        return Err(retry_failure(app, "No speech was found in this recording").await);
    }
    if should_run_cleanup_llm(
        cfg.cleanup_enabled,
        has_cleanup_key_in_chain(&cfg),
        true,
        &cfg.cleanup_intensity,
        &capture.profile,
        cfg.cleanup_intensity == "none" && alternate.is_some(),
    ) {
        emit_pill_stage(app, "cleaning");
    }
    let (raw_for_cleanup, clipboard_plan, clipboard_warning) =
        prepare_clipboard_phrase(&cfg, &raw).await;
    telemetry.start_stage(Stage::Cleanup);
    let clipboard_instruction = clipboard_plan
        .as_ref()
        .map(clipboard_phrase::cleanup_instruction);
    let (final_text, dict_entries, cleanup_cache_key, cleanup_cache_result_hash, cleanup_api_used, snippet_expansions) =
        match run_cleanup_and_snippets(
            app,
            &raw_for_cleanup,
            alternate.as_ref(),
            &cfg,
            &capture.profile,
            None,
            capture.context.id,
            clipboard_instruction.as_deref(),
            0,
            &telemetry,
        )
        .await
        {
            Ok(cleaned) => cleaned,
            Err(shown) => return Err(anyhow::Error::msg(shown)),
        };
    telemetry.complete_stage((!cleanup_api_used.is_empty()).then_some(cleanup_api_used.as_str()));
    if !has_deliverable_cleanup(&final_text, &cfg, &cleanup_api_used) {
        telemetry.discarded(FailureCategory::EmptyResponse);
        return Err(retry_failure(app, "No text was left after cleanup").await);
    }
    let api_used = append_cleanup_api_used(api_used, &cleanup_api_used);

    if let Some(generation) = generation {
        if !queue::retry_in_turn(state, generation).await {
            telemetry.cancelled();
            return Err(retry_failure(app, "The retry was cancelled").await);
        }
    }
    emit_pill_stage(app, "pasting");
    let result = finalize_pipeline_completion(
        app,
        state,
        PipelineCompletionContext {
            telemetry: Some(&telemetry),
            raw: &raw,
            final_text_before_dict: &final_text,
            clipboard_plan: clipboard_plan.as_ref(),
            clipboard_warning,
            dict_entries: &dict_entries,
            snippet_expansions,
            duration_ms: capture.audio.duration_ms,
            api_used: &api_used,
            target_hwnd: capture.target.id,
            target: capture.target.clone(),
            cfg: &cfg,
            press_enter,
            profile: &capture.profile,
            process_name: capture.process_name,
            cleanup_cache_key,
            cleanup_cache_result_hash,
            captured_at: capture.captured_at,
            event_only: false,
            caps_lock_on: capture.caps_lock_on,
            context: capture.context,
            recovery_id: None,
        },
    )
    .await;
    if result.is_err() {
        telemetry.failed_at(Stage::Formatting, FailureCategory::StorageFailed);
    }
    let result = result?;
    state::note_sensitivity_success(state);
    Ok(result)
}
