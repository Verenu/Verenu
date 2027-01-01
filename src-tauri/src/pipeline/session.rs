use super::*;
use crate::analytics::StartRefusal;
use crate::core::context::ResolvedContextIdentity;
use chrono::{SecondsFormat, Utc};

const LOCAL_PRELOAD_DELAY: std::time::Duration = std::time::Duration::from_secs(3);

fn primary_local_model(id: &str) -> Option<String> {
    store::parse_model_id(id)
        .and_then(|(provider, model)| (provider == store::LOCAL).then_some(model))
}

/// The prompt the next on-device cleanup will start with, or `None` when this
/// dictation will not send one.
fn local_cleanup_prompt(cfg: &store::PipelineConfig, profile: &str, model: &str) -> Option<String> {
    should_run_cleanup_llm(cfg.cleanup_enabled, true, true, &cfg.cleanup_intensity, profile, false)
        .then(|| {
            prompts::get_cleanup_prompt_with_extras(
                store::LOCAL,
                model,
                profile,
                &cfg.cleanup_intensity,
                "",
                None,
                "",
                cfg.cleanup_override(profile).as_deref(),
            )
        })
}

/// Applies the recording's Context to `cfg` as the pipeline will, and returns the tone.
fn apply_recording_style(
    app: &AppHandle,
    state: &SharedState,
    settings: &store::SettingsSnapshot,
    cfg: &mut store::PipelineConfig,
) -> String {
    let (context_id, target) = lock_state(state)
        .map(|st| (st.recording_context.as_ref().map(|context| context.id), st.target.clone()))
        .unwrap_or_default();
    let process_name = target.process_name().unwrap_or_default().to_lowercase();
    let mapping = resolve_app_mapping(Some(settings), &process_name);
    let db_handle = app.state::<DbHandle>().inner().clone();
    let context = db::query_context(&db_handle, context_id.unwrap_or(db::EVERYWHERE_CONTEXT_ID)).ok();
    let everywhere = db::query_context(&db_handle, db::EVERYWHERE_CONTEXT_ID).ok();
    apply_app_style_overrides(cfg, mapping.as_ref(), context.as_ref(), everywhere.as_ref())
}

fn recording_is_current(
    lifecycle: &DictationLifecycle,
    active: &Arc<std::sync::atomic::AtomicBool>,
) -> bool {
    matches!(lifecycle, DictationLifecycle::Recording { session, .. }
        if Arc::ptr_eq(&session.active, active) && active.load(Ordering::Acquire))
}

/// Where this dictation will be sent first, once per service.
fn cloud_origins(cfg: &store::PipelineConfig) -> Vec<&'static str> {
    let cleans = should_run_cleanup_llm(cfg.cleanup_enabled, true, true, &cfg.cleanup_intensity, "", false);
    let cleanup = cleans.then_some(cfg.cleanup_default_model.as_str());
    let mut origins = Vec::new();
    for (id, speech) in [(Some(cfg.transcription_default_model.as_str()), true), (cleanup, false)] {
        let Some(id) = id else { continue };
        let Some((provider, model)) = store::parse_model_id(id) else { continue };
        // Cleanup is chosen by default. Without a key, nothing will be sent there.
        if !cfg.provider_has_auth(&provider) { continue; }
        let Some(crate::api::Target::Builtin(service)) = crate::api::Target::resolve(&provider, &[]) else { continue };
        let origin = if speech { service.speech_origin(&model, &cfg.transcription_language) } else { service.origin() };
        let Some(origin) = origin else { continue };
        if !origins.contains(&origin) { origins.push(origin); }
    }
    origins
}

/// Connects to the cloud services while the user is still talking.
fn spawn_early_connections(app: AppHandle, state: SharedState, active: Arc<std::sync::atomic::AtomicBool>) {
    let recording_state = state.clone();
    let recording = move || lock_state(&recording_state).is_ok_and(|st| recording_is_current(&st.lifecycle, &active));
    tauri::async_runtime::spawn(async move {
        // A quick tap by mistake contacts nobody.
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        if !recording() { return; }
        let Ok(settings) = store::settings_snapshot(&app) else { return };
        let mut cfg = store::load_pipeline_config(&settings);
        // This Context may leave cleanup to the rules on this device.
        apply_recording_style(&app, &state, &settings, &mut cfg);
        if validate_transcription_chain(&cfg, None).is_err() { return; }
        for origin in cloud_origins(&cfg) {
            tauri::async_runtime::spawn(crate::api::client::keep_open(origin, recording.clone()));
        }
    });
}

fn spawn_local_preload(
    app: AppHandle,
    state: SharedState,
    active: Arc<std::sync::atomic::AtomicBool>,
) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(LOCAL_PRELOAD_DELAY).await;
        let still_recording = lock_state(&state)
            .is_ok_and(|st| recording_is_current(&st.lifecycle, &active));
        if !still_recording {
            return;
        }
        let Ok(settings) = store::settings_snapshot(&app) else {
            return;
        };
        let mut cfg = store::load_pipeline_config(&settings);
        if let Some(model) = primary_local_model(&cfg.transcription_default_model) {
            if let Some(manager) = app.try_state::<crate::local_stt::LocalTranscriptionManager>() {
                let manager = manager.inner().clone();
                let app = app.clone();
                let state = state.clone();
                let active = active.clone();
                tauri::async_runtime::spawn(async move {
                    loop {
                        if !lock_state(&state).is_ok_and(|st| recording_is_current(&st.lifecycle, &active)) {
                            break;
                        }
                        let manager = manager.clone();
                        let app = app.clone();
                        let model = model.clone();
                        let preload_state = state.clone();
                        let preload_active = active.clone();
                        match tauri::async_runtime::spawn_blocking(move || manager.preload_if_idle(&app, &model, || {
                            lock_state(&preload_state).is_ok_and(|st| recording_is_current(&st.lifecycle, &preload_active))
                        })).await {
                            Ok(Ok(true)) => break,
                            Ok(Ok(false)) => tokio::time::sleep(std::time::Duration::from_millis(200)).await,
                            Ok(Err(error)) => { log::warn!("local-stt: background preload failed: {error}"); break; }
                            Err(error) => { log::warn!("local-stt: background preload task failed: {error}"); break; }
                        }
                    }
                });
            }
        }
        if let Some(model) = cfg.cleanup_enabled.then(|| primary_local_model(&cfg.cleanup_default_model)).flatten() {
            if let Some(manager) = app.try_state::<crate::local_llm::LocalLlmManager>() {
                let manager = manager.inner().clone();
                let prompt = if cfg!(desktop) {
                    let profile = apply_recording_style(&app, &state, &settings, &mut cfg);
                    local_cleanup_prompt(&cfg, &profile, &model)
                } else {
                    None
                };
                let app = app.clone();
                let state = state.clone();
                let active = active.clone();
                tauri::async_runtime::spawn(async move {
                    loop {
                        if !lock_state(&state).is_ok_and(|st| recording_is_current(&st.lifecycle, &active)) {
                            break;
                        }
                        match manager.preload_if_idle(&app, &model, prompt.as_deref(), || {
                            lock_state(&state).is_ok_and(|st| recording_is_current(&st.lifecycle, &active))
                        }, || {
                            // A normal stop keeps the lifecycle busy until the text is delivered.
                            lock_state(&state).is_ok_and(|st| !st.lifecycle.is_idle())
                        }).await {
                            Ok(true) => break,
                            Ok(false) => tokio::time::sleep(std::time::Duration::from_millis(200)).await,
                            Err(error) => {
                                log::warn!("local-llm: background preload failed: {error}");
                                break;
                            }
                        }
                    }
                });
            }
        }
    });
}

#[cfg(test)]
#[test]
fn each_cloud_service_is_contacted_once_and_local_models_never() {
    let with = |transcription: &str, cleanup: Option<&str>, intensity: &str, google_key: &str| {
        let mut cfg = store::load_pipeline_config(&store::SettingsSnapshot::from_pairs([]));
        cfg.allow_native_credential_lookup = false;
        for key in [&mut cfg.key_groq, &mut cfg.key_assemblyai] { *key = "key".into(); }
        cfg.key_google = google_key.into();
        cfg.cleanup_intensity = intensity.into();
        cfg.transcription_default_model = transcription.into();
        cfg.cleanup_enabled = cleanup.is_some();
        cfg.cleanup_default_model = cleanup.unwrap_or("groq/unused").into();
        cloud_origins(&cfg)
    };
    let origins = |transcription: &str, cleanup: Option<&str>| with(transcription, cleanup, "medium", "key");
    assert_eq!(origins("groq/whisper-large-v3-turbo", Some("groq/qwen/qwen3.8-27b")), ["https://api.groq.com/"]);
    assert_eq!(origins("assemblyai/universal-2", Some("google/gemini-3.5-flash-lite")), ["https://api.assemblyai.com/", "https://generativelanguage.googleapis.com/"]);
    assert_eq!(origins("assemblyai/universal-3-6-pro", None), ["https://sync.assemblyai.com/"]);
    assert_eq!(origins("local/whisper-small", None), [""; 0]);
    for (intensity, key) in [("none", "key"), ("rules", "key"), ("medium", "")] { assert_eq!(with("local/whisper-small", Some("google/gemini-3.5-flash-lite"), intensity, key), [""; 0]); }
    assert_eq!(origins("custom:12345678-1234-1234-1234-123456789012/whisper-1", Some("local/qwen")), [""; 0]);
}

#[cfg(test)]
mod local_preload_tests {
    use super::*;

    #[test]
    fn only_selected_local_models_are_preload_candidates() {
        assert_eq!(
            primary_local_model("local/whisper-small"),
            Some("whisper-small".into())
        );
        assert_eq!(primary_local_model("openai/example"), None);
        assert_eq!(primary_local_model("invalid"), None);
    }

    fn cleanup_config(settings: serde_json::Value) -> store::PipelineConfig {
        let settings = settings.as_object().unwrap().clone();
        store::load_pipeline_config(&store::SettingsSnapshot::from_pairs(settings))
    }

    #[test]
    fn prompt_is_read_ahead_only_when_cleanup_will_send_it() {
        for (enabled, intensity, expected) in [
            (true, "light", true),
            (true, "medium", true),
            (true, "high", true),
            (true, "none", false),
            (true, "rules", false),
            (false, "medium", false),
        ] {
            let cfg = cleanup_config(serde_json::json!({
                "cleanup_enabled": enabled,
                "cleanup_intensity": intensity,
            }));
            assert_eq!(cfg.cleanup_intensity, intensity);
            assert_eq!(
                local_cleanup_prompt(&cfg, "casual", "model").is_some(),
                expected,
                "enabled={enabled} intensity={intensity}"
            );
        }
    }

    #[test]
    fn read_ahead_prompt_shares_its_beginning_with_a_real_one() {
        let shared_chars = |cfg: &store::PipelineConfig| {
            let ahead = local_cleanup_prompt(cfg, "casual", "model").unwrap();
            let real = prompts::get_cleanup_prompt_with_alternate_and_evidence(
                "local",
                "model",
                "formal",
                &cfg.cleanup_intensity,
                "Always write Verenu with a capital V.",
                "- preferred: Verenu",
                None,
                "a synthetic sentence",
                cfg.cleanup_override("formal").as_deref(),
                None,
            );
            let shared = ahead.bytes().zip(real.bytes()).take_while(|(a, b)| a == b).count();
            (shared, ahead)
        };

        let (shared, ahead) = shared_chars(&cleanup_config(serde_json::json!({})));
        assert!(shared * 10 > ahead.len() * 8, "shared {shared} of {}", ahead.len());

        let (shared, ahead) = shared_chars(&cleanup_config(serde_json::json!({
            "advanced_model_ui": true,
            "cleanup_prompt_override": "My own template. {{ cleanup_preset }}",
        })));
        assert!(ahead.contains("My own template."));
        assert!(shared > ahead.find("My own template.").unwrap());
    }

    #[test]
    fn stopped_or_replaced_recording_cannot_trigger_preload() {
        let session = audio::RecordingSession::lifecycle_fixture();
        let active = session.active.clone();
        let recording = DictationLifecycle::Recording {
            session,
            mute_claim: None,
            exclusive_mic_session_id: None,
            handless: false,
            handless_from_hold: false,
            prepend_audio: None,
        };
        assert!(recording_is_current(&recording, &active));
        assert!(!recording_is_current(&DictationLifecycle::Idle, &active));
        let replacement = audio::RecordingSession::lifecycle_fixture();
        assert!(!recording_is_current(&recording, &replacement.active));
        active.store(false, Ordering::Release);
        assert!(!recording_is_current(&recording, &active));
    }
}

/// Whether any dictation can end with Enter. The group is not known for certain yet, so one
/// group that has it on is enough.
#[cfg(desktop)]
fn send_phrase_may_be_used(app: &AppHandle) -> bool {
    store::settings_handle(app)
        .ok()
        .and_then(|settings| settings.get(store::SEND_PHRASE_ENABLED))
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
        || app
            .try_state::<crate::DbHandle>()
            .is_some_and(|db| crate::data::db::any_context_sends(db.inner()).unwrap_or(false))
}

#[cfg(target_os = "linux")]
fn output_volume_policy(legacy_mute: bool, enabled: bool, target: u8) -> (bool, bool) {
    let mute = legacy_mute || (enabled && target == 0);
    let reduce = enabled && (1..100).contains(&target) && !mute;
    (mute, reduce)
}

#[cfg(all(test, target_os = "linux"))]
mod output_volume_policy_tests {
    use super::output_volume_policy;

    #[test]
    fn slider_and_legacy_mute_select_one_output_path() {
        assert_eq!(output_volume_policy(false, false, 25), (false, false));
        assert_eq!(output_volume_policy(false, true, 0), (true, false));
        assert_eq!(output_volume_policy(false, true, 30), (false, true));
        assert_eq!(output_volume_policy(false, true, 100), (false, false));
        assert_eq!(output_volume_policy(true, true, 30), (true, false));
    }
}

/// What to do with a recording whose capture ends before anyone stops it.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum CaptureEnd {
    /// Finish it as a normal dictation.
    #[default]
    Insert,
    /// Finish it and return the text through events only.
    EventOnly,
    /// Keep it until the caller that started it stops it.
    LeaveToCaller,
}

#[derive(Clone, Copy, Default)]
pub struct RecordingStartOptions {
    pub show_recording_pill: bool,
    pub emit_globally: bool,
    pub start_cue_delay_ms: Option<u64>,
    pub durable: bool,
    pub on_capture_end: CaptureEnd,
    /// The app session that reserved this start. `None` for the user's own dictation.
    pub app_session: Option<uuid::Uuid>,
}

/// Someone cancelled the start while the microphone was still opening.
pub(crate) const START_CANCELLED: &str = "Recording start reservation was lost before the microphone opened";

pub fn start_recording_session(
    app: &AppHandle,
    state: &SharedState,
    pill_state: &str,
    handless: bool,
) {
    let start_cue_delay_ms = if start_stop_sounds_enabled(app) {
        Some(if handless {
            crate::media::sound::START_CUE_HANDSFREE_DELAY_MS
        } else {
            crate::media::sound::START_CUE_NORMAL_DELAY_MS
        })
    } else {
        None
    };

    if let Err(e) = start_recording_session_ex(
        app,
        state,
        pill_state,
        handless,
        RecordingStartOptions {
            show_recording_pill: true,
            emit_globally: false,
            start_cue_delay_ms,
            durable: pill_state == "recording" || pill_state == "handsfree",
            on_capture_end: CaptureEnd::Insert,
            app_session: None,
        },
    ) {
        if e == START_CANCELLED {
            log::info!("start recording: cancelled before the microphone opened");
            return;
        }
        log::error!("start recording: {e}");
        crate::system::dictation_records::push(crate::system::dictation_records::DictationRecord {
            started_at_ms: chrono::Utc::now().timestamp_millis().max(0) as u64,
            outcome: "not_started",
            failure: Some(crate::system::dictation_records::Failure {
                stage: "capture",
                category: start_failure_outcome(&e),
            }),
            ..Default::default()
        });
        super::pill::show_start_failure(
            app,
            &format!("Failed to start recording: {}", crate::api::user_facing_message(&e)),
        );
    }
}

pub fn start_recording_session_ex(
    app: &AppHandle,
    state: &SharedState,
    pill_state: &str,
    handless: bool,
    options: RecordingStartOptions,
) -> Result<(), String> {
    start_recording_session_ex_with_context(app, state, pill_state, handless, options, None)
}

fn reserved_by(state: &AppState, app_session: Option<uuid::Uuid>) -> bool {
    state.app_session.as_ref().map(|app| app.id()) == app_session
}

pub fn start_recording_session_ex_with_context(
    app: &AppHandle,
    state: &SharedState,
    pill_state: &str,
    handless: bool,
    options: RecordingStartOptions,
    captured_context: Option<ResolvedContextIdentity>,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let _urgent = crate::system::mac_app::Urgent::begin();
    open_recording(app, state, pill_state, handless, options, captured_context)
        // The recording before it may have left this to the new one.
        .inspect_err(|_| super::stages_transcription::note_recording_ended(app))
}

fn open_recording(
    app: &AppHandle,
    state: &SharedState,
    pill_state: &str,
    handless: bool,
    options: RecordingStartOptions,
    captured_context: Option<ResolvedContextIdentity>,
) -> Result<(), String> {
    let settings = store::settings_snapshot(app);
    let audio_config = match settings {
        Ok(ref settings) => store::load_audio_config(settings),
        Err(ref e) => {
            log::warn!(
                "Failed to load settings.json store for audio config: {:?}",
                e
            );
            store::AudioConfig::default()
        }
    };

    #[cfg(target_os = "macos")]
    {
        // Setup tests dictation inside Verenu itself, which types into no other app, and asks for
        // Accessibility after that test. Pasting still checks it.
        let in_setup = settings.as_ref().is_ok_and(|settings| {
            settings.get(store::SETUP_COMPLETE).and_then(|value| value.as_bool()) != Some(true)
        });
        if !in_setup
            && !crate::system::mac_app::is_accessibility_verified()
            && !crate::commands::check_accessibility_permission(false)
        {
            release_starting_reservation_for_claim(state, None, options.app_session);
            crate::analytics::with(app, |analytics| {
                analytics.permission_event("accessibility", "missing");
            });
            report_refusal(app, options.app_session, StartRefusal::AccessibilityPermission);
            return Err(
                "Accessibility permission is required for Verenu on macOS. Open System Settings > Privacy & Security > Accessibility and enable Verenu."
                    .to_string(),
            );
        }

        match crate::system::mac_app::microphone_permission_status() {
            crate::system::mac_app::MicrophonePermission::Denied
            | crate::system::mac_app::MicrophonePermission::Restricted => {
                release_starting_reservation_for_claim(state, None, options.app_session);
                crate::analytics::with(app, |analytics| {
                    analytics.input_health("microphone_permission_missing");
                });
                report_refusal(app, options.app_session, StartRefusal::MicrophonePermission);
                return Err(
                    "Microphone access is blocked on macOS. Open System Settings > Privacy & Security > Microphone and enable Verenu."
                        .to_string(),
                );
            }
            _ => {}
        }
    }

    let device = audio_config.device;
    let use_default_input_device = device.is_none();
    let nvidia_reuse = audio_config.noise_reduction && audio_config.nvidia_reuse_enabled
        && !audio_config.nvidia_reuse_realtime_enabled
        && crate::media::nvidia_reuse::selected_and_ready();
    let echo_cancellation = cfg!(target_os = "linux") && audio_config.echo_cancellation;
    #[cfg(target_os = "linux")]
    let (mute_audio, reduce_audio) = output_volume_policy(
        audio_config.mute_audio,
        audio_config.duck_audio,
        audio_config.duck_target,
    );
    #[cfg(not(target_os = "linux"))]
    let mute_audio = audio_config.mute_audio;
    let exclusive_mic = audio_config.exclusive_mic;
    let pause_media = audio_config.pause_media_during_dictation;
    let mic_gain = audio_config.mic_gain;
    #[cfg(target_os = "linux")]
    let duck_settings = reduce_audio.then_some(crate::system::output_duck::DuckSettings {
        target: audio_config.duck_target,
        down: std::time::Duration::from_millis(audio_config.duck_fade_down_ms),
        up: std::time::Duration::from_millis(audio_config.duck_fade_up_ms),
        smooth_down: true,
        smooth_up: audio_config.duck_fade_up_smooth,
    });
    let exclusive_mic_session_id =
        if cfg!(target_os = "macos") && exclusive_mic && use_default_input_device {
            Some(crate::system::volume::register_session())
        } else {
            None
        };

    let target = lock_state(state).map(|st| st.target.clone()).unwrap_or_default();
    // Apps that build their accessibility tree on demand get the length of the recording to do it.
    #[cfg(target_os = "linux")]
    if let Some(window) = &target.linux {
        crate::core::atspi::caret::prewarm(window.pid);
    }
    #[cfg(target_os = "macos")]
    crate::core::context_probe::prewarm((target.id & 0xFFFF_FFFF) as i32);
    #[cfg(desktop)]
    if send_phrase_may_be_used(app) {
        crate::core::injection::remember_field(&target);
    }
    let captured_context = captured_context.or_else(|| {
        lock_state(state)
            .ok()
            .and_then(|st| st.recording_context.clone())
    });
    let has_captured_context = captured_context.is_some();
    let recording_context = captured_context.unwrap_or_else(|| {
        emit_context_for_window(app, &target).unwrap_or_else(|| {
            let context = ResolvedContextIdentity::everywhere();
            crate::pipeline::pill::queue_pill_context(&context.label);
            context
        })
    });
    if has_captured_context {
        crate::pipeline::pill::queue_pill_context(&recording_context.label);
    }

    let (durable_id, prepend_for_lifecycle, mute_claim) = {
        let mut st = match lock_state(state) {
            Ok(st) => st,
            Err(e) => {
                if let Some(session_id) = exclusive_mic_session_id {
                    crate::system::volume::release_mic(session_id);
                }
                release_starting_reservation_for_claim(state, None, options.app_session);
                return Err(e.to_string());
            }
        };
        let prepend_audio = match &st.lifecycle {
            DictationLifecycle::Starting { prepend_audio } if reserved_by(&st, options.app_session) => prepend_audio.clone(),
            _ => {
                log::warn!(
                    "start_recording_session_ex: lifecycle was not Starting when installing Recording"
                );
                drop(st);
                if let Some(session_id) = exclusive_mic_session_id {
                    crate::system::volume::release_mic(session_id);
                }
                return Err(START_CANCELLED.to_string());
            }
        };
        st.recording_context = Some(recording_context.clone());
        let durable_id = if options.durable {
            let id = if st.failover_reuse_id {
                st.failover_reuse_id = false;
                st.failover_session_id
                    .clone()
                    .unwrap_or_else(super::failover::new_session_id)
            } else {
                super::failover::new_session_id()
            };
            st.failover_session_id = Some(id.clone());
            if st.failover_started_at_unix == 0 {
                st.failover_started_at_unix = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
            }
            Some(id)
        } else {
            st.failover_session_id = None;
            st.failover_reuse_id = false;
            st.failover_started_at_unix = 0;
            None
        };
        let mute_claim = mute_audio.then(crate::media::sound::claim_local_mute);
        (durable_id, prepend_audio, mute_claim)
    };
    let recovery_id = durable_id.clone();
    let abandon_recovery = || {
        if let Some(id) = &recovery_id {
            super::failover::abandon_live_of(id);
        }
    };
    let durable_sink = durable_id.and_then(|id| {
        super::failover::open_live_writer(
            id,
            prepend_for_lifecycle
                .as_ref()
                .map(|a| a.samples_16k.as_slice()),
            app,
            state,
        )
    });

    let prepend_samples = prepend_for_lifecycle
        .as_ref()
        .map(|audio| audio.samples_16k.len());
    let max_output_samples =
        prepend_samples.map(|samples| audio::MAX_RECORDING_SAMPLES.saturating_sub(samples));
    let realtime = if audio_config.noise_reduction && audio_config.nvidia_reuse_enabled && audio_config.nvidia_reuse_realtime_enabled
        && prepend_samples.is_none() && crate::media::nvidia_reuse::nvidia_reuse_realtime_ready()
    {
        crate::media::nvidia_reuse::RuntimeUse::acquire().ok().map(|runtime_use| {
            let immediate = settings.as_ref().ok().map(store::load_pipeline_config)
                .is_some_and(|config| config.local_model_memory_policy == "unload_immediately");
            crate::media::realtime_reuse::start(crate::media::nvidia_reuse::runtime_dir(), immediate, runtime_use)
        })
    } else { None };
    let realtime_sender = realtime.as_ref().map(|recording| recording.sender());
    let noise_reduction = audio_config.noise_reduction && !nvidia_reuse && realtime.is_none();
    let (started, mute_report) = crate::media::mute_gate::start_after_mute(
        mute_claim.map(|claim| claim.task()),
        crate::media::mute_gate::MUTE_CONFIRM_TIMEOUT,
        || {
            audio::RecordingSession::start(
                device,
                noise_reduction,
                mic_gain,
                durable_sink,
                max_output_samples,
                echo_cancellation,
                realtime_sender,
            )
        },
    );
    match started {
        #[allow(unused_mut)]
        Ok(mut session) => {
            session.nvidia_reuse = nvidia_reuse;
            session.realtime_reuse = realtime;
            #[cfg(target_os = "linux")]
            if let Some(settings) = duck_settings {
                if let Err(error) = session.start_output_duck(settings) {
                    log::warn!("Unable to lower output volume: {error}");
                }
            }
            let analytics_run_id = app
                .try_state::<crate::analytics::Analytics>()
                .map(|analytics| analytics.new_run_id());
            let level_arc = session.level.clone();
            let raw_level_arc = session.raw_level.clone();
            let envelope_arc = session.envelope.clone();
            let active_arc = session.active.clone();
            let speech_detected_arc = session.speech_detected.clone();
            let stream_error_arc = session.stream_error.clone();
            let ended_early_arc = session.ended_early.clone();
            {
                let mut st = match lock_state(state) {
                    Ok(st) => st,
                    Err(e) => {
                        let _ = session.stop();
                        release_starting_reservation_for_claim(state, mute_claim, options.app_session);
                        if let Some(claim) = mute_claim {
                            claim.release();
                        }
                        if let Some(session_id) = exclusive_mic_session_id {
                            crate::system::volume::release_mic(session_id);
                        }
                        abandon_recovery();
                        return Err(e.to_string());
                    }
                };
                if !matches!(&st.lifecycle, DictationLifecycle::Starting { .. })
                    || !reserved_by(&st, options.app_session)
                    || mute_claim.is_some_and(|claim| !claim.is_current())
                {
                    log::warn!(
                        "start_recording_session_ex: lifecycle was not Starting when installing Recording"
                    );
                    drop(st);
                    let _ = session.stop();
                    if let Some(claim) = mute_claim {
                        claim.release();
                    }
                    if let Some(session_id) = exclusive_mic_session_id {
                        crate::system::volume::release_mic(session_id);
                    }
                    abandon_recovery();
                    return Err(START_CANCELLED.to_string());
                }
                if pause_media {
                    crate::system::media_control::begin_dictation_media_pause();
                }
                if let Some(app) = st.current_app() {
                    app.begin_recording(level_arc.clone(), ended_early_arc.clone());
                    session.for_app = true;
                }
                st.lifecycle = DictationLifecycle::Recording {
                    session,
                    mute_claim,
                    exclusive_mic_session_id,
                    handless,
                    handless_from_hold: false,
                    prepend_audio: prepend_for_lifecycle.clone(),
                };
                st.analytics_run_id = analytics_run_id.clone();
            }
            if let (Some(analytics), Some(run_id)) = (
                app.try_state::<crate::analytics::Analytics>(),
                analytics_run_id.as_deref(),
            ) {
                analytics.input_health("capture_initialized");
                analytics.dictation_started(run_id, handless, noise_reduction);
                if options.app_session.is_some() {
                    analytics.started_by_app(run_id);
                }
                if noise_reduction {
                    analytics.feature_used(run_id, "noise_reduction");
                }
                if pause_media {
                    analytics.feature_used(run_id, "media_pause");
                }
                if handless {
                    analytics.feature_used(run_id, "hands_free");
                }
            }
            state::note_sensitivity_for_new_recording(state);
            if options.durable
                && prepend_for_lifecycle
                    .as_ref()
                    .is_some_and(|audio| audio.duration_ms >= MIN_RECORDING_MS)
            {
                super::failover::retire_committed();
                if let Ok(mut st) = lock_state(state) {
                    let current_id = st.failover_session_id.clone();
                    let stale = st
                        .cancelled_capture
                        .as_ref()
                        .is_some_and(|c| current_id.as_ref().is_some_and(|id| &c.id != id));
                    if stale {
                        st.cancelled_capture = None;
                        emit_cancelled_capture_cleared(app);
                    }
                }
            }
            if let Some(manager) = app.try_state::<crate::local_stt::LocalTranscriptionManager>() {
                manager.set_recording_active(true);
            }
            spawn_early_connections(app.clone(), state.clone(), active_arc.clone());
            spawn_local_preload(app.clone(), state.clone(), active_arc.clone());
            if let Some(manager) = app.try_state::<crate::sync::SyncManager>() {
                manager.monitor_muting();
            }
            if options.show_recording_pill {
                show_pill(app, pill_state);
                // Afterwards, because a new recording clears what the last one said.
                super::stages_style::announce_cleanup_in_background(app, target.clone(), recording_context.id);
            }
            #[cfg(target_os = "windows")]
            if options.app_session.is_none() {
                follow_late_start(app.clone(), state.clone(), active_arc.clone(), target.clone());
            }
            spawn_capture_end_watcher(
                app.clone(),
                state.clone(),
                stream_error_arc,
                ended_early_arc,
                active_arc.clone(),
                options.on_capture_end,
            );
            spawn_level_emitter(
                app.clone(),
                level_arc,
                raw_level_arc,
                envelope_arc,
                active_arc,
                speech_detected_arc,
                options.emit_globally,
            );
            if let Some(session_id) = exclusive_mic_session_id {
                tauri::async_runtime::spawn_blocking(move || {
                    crate::system::volume::hog_mic(session_id)
                });
            }
            if let Some(delay_ms) = options
                .start_cue_delay_ms
                .filter(|_| !mute_report.gate.is_confirmed())
            {
                crate::media::sound::play_start_delayed(delay_ms);
            }
            Ok(())
        }
        Err(e) => {
            if let Some(session_id) = exclusive_mic_session_id {
                crate::system::volume::release_mic(session_id);
            }
            abandon_recovery();
            release_starting_reservation_for_claim(state, mute_claim, options.app_session);
            if let Some(claim) = mute_claim {
                claim.release();
            }
            report_start_failure(app, options.app_session, &e);
            Err(e.to_string())
        }
    }
}

/// These reports tell whether setup worked for the user, so another app's attempt has none.
fn report_refusal(app: &AppHandle, app_session: Option<uuid::Uuid>, refusal: StartRefusal) {
    if app_session.is_none() {
        crate::analytics::recording_refused(app, refusal);
    }
}

/// Reports a recording that never started. The error text stays local.
fn report_start_failure(app: &AppHandle, app_session: Option<uuid::Uuid>, error: &anyhow::Error) {
    let outcome = start_failure_outcome(&format!("{error:#}"));
    crate::analytics::with(app, |analytics| {
        analytics.input_health(outcome);
        if outcome == "capture_initialization_failed" {
            analytics.capture_failure(
                crate::analytics::ErrorDomain::Capture,
                "capture_failed",
                crate::analytics::FailureCategory::CaptureFailed,
                "pipeline_capture",
            );
        }
    });
    report_refusal(app, app_session, match outcome {
        "microphone_permission_missing" => StartRefusal::MicrophonePermission,
        "no_input_device" => StartRefusal::NoMicrophone,
        _ => StartRefusal::CaptureFailed,
    });
}

fn start_failure_outcome(message: &str) -> &'static str {
    let message = message.to_ascii_lowercase();
    if message.contains("permission") || message.contains("access is blocked") || message.contains("access denied") {
        "microphone_permission_missing"
    } else if message.contains("no input device")
        || message.contains("no default input")
        || message.contains("no microphone")
        || message.contains("not found")
        || message.contains("no longer available")
        || message.contains("zero channels")
    {
        "no_input_device"
    } else {
        "capture_initialization_failed"
    }
}

/// Closes a cancelled run however the cancellation ends. The run is captured up
/// front because a new dictation can replace the one in the shared state.
struct CancelledRun<'a> {
    app: &'a AppHandle,
    run_id: Option<String>,
}

impl CancelledRun<'_> {
    fn report(&self, report: impl FnOnce(&crate::analytics::Analytics, &str)) {
        if let Some(run_id) = &self.run_id {
            crate::analytics::with(self.app, |analytics| {
                if analytics.run_is_open(run_id) {
                    report(analytics, run_id);
                }
            });
        }
    }

    fn failed(&self, category: crate::analytics::FailureCategory) {
        self.report(|analytics, run_id| {
            analytics.pipeline_failed(run_id, crate::analytics::Stage::Capture, category);
            analytics.delivery_outcome(run_id, "failure_terminal");
        });
    }
}

impl Drop for CancelledRun<'_> {
    fn drop(&mut self) {
        self.report(|analytics, run_id| analytics.dictation_cancelled(run_id, false));
    }
}

/// Drops a recording that nobody may resume: one an app asked for, or practice during setup. The microphone closes before the pill hides.
pub(crate) async fn discard_recording(
    app: &AppHandle,
    state: &SharedState,
    mut session: audio::RecordingSession,
    exclusive_mic_session_id: Option<u64>,
) {
    let _closing = session.closing.take();
    let _run = CancelledRun { app, run_id: super::state::analytics_run_id(state) };
    let for_app = session.for_app;
    let stopped = tokio::task::spawn_blocking(move || {
        let _ = session.stop();
        if let Some(session_id) = exclusive_mic_session_id {
            crate::system::volume::release_mic(session_id);
        }
    })
    .await;
    if stopped.is_err() {
        log::error!("recording: the discarded recording did not stop cleanly");
    }
    super::stages_transcription::note_recording_ended(app);
    if for_app && start_stop_sounds_enabled(app) {
        crate::media::sound::play(crate::media::sound::SoundCue::Cancel);
    }
    if state_is_idle(state) {
        hide_pill(app);
    }
}

pub async fn cancel_recording_with_resume(
    app: &AppHandle,
    state: &SharedState,
    session: audio::RecordingSession,
    exclusive_mic_session_id: Option<u64>,
    prepend_audio: Option<CapturedAudio>,
    recording_context: ResolvedContextIdentity,
) {
    if session.for_app {
        return discard_recording(app, state, session, exclusive_mic_session_id).await;
    }
    keep_cancelled_recording(app, state, session, exclusive_mic_session_id, prepend_audio, recording_context).await;
    // An older dictation may still be going.
    super::settle_pill(app);
}

async fn keep_cancelled_recording(
    app: &AppHandle,
    state: &SharedState,
    mut session: audio::RecordingSession,
    exclusive_mic_session_id: Option<u64>,
    prepend_audio: Option<CapturedAudio>,
    recording_context: ResolvedContextIdentity,
) {
    let _closing = session.closing.take();
    let run = CancelledRun { app, run_id: super::state::analytics_run_id(state) };
    let stopped_capture = match stop_and_capture_audio(app, session, exclusive_mic_session_id).await {
        Ok(capture) => capture,
        Err(category) => {
            if category == crate::analytics::FailureCategory::AudioTooShort {
                run.report(|analytics, run_id| analytics.recording_discarded(run_id, category));
            } else {
                run.failed(category);
            }
            return;
        }
    };
    run.report(|analytics, run_id| {
        analytics.recording_finished(run_id, stopped_capture.audio.duration_ms);
    });
    if stopped_capture.recovery_write_failed {
        log::warn!("recording: cancelled capture not offered for resume after recovery failure");
        if state_is_idle(state) {
            hide_pill(app);
        }
        return;
    }
    let StoppedCapture {
        audio: mut captured_audio,
        mut rms,
        mut raw_rms,
        stream_error,
        ..
    } = stopped_capture;
    let active_gain = store::settings_snapshot(app)
        .map(|s| store::load_audio_config(&s).mic_gain)
        .unwrap_or(store::default_mic_gain());

    if let Some(previous) = prepend_audio {
        match super::merge_prepend_audio(previous, captured_audio, active_gain) {
            Ok((merged, merged_rms, merged_raw_rms)) => {
                captured_audio = merged;
                rms = merged_rms;
                raw_rms = merged_raw_rms;
            }
            Err(error) => {
                log::warn!("recording: cancelled continuation merge failed: {error}");
                super::failover::abandon_live();
                return;
            }
        }
    }

    let min_rms = recording_gate_rms(active_gain);
    let gate_rms = effective_recording_rms(rms, raw_rms, active_gain);

    if stream_error
        && !super::stages_transcription::capture_is_usable(captured_audio.duration_ms, gate_rms, min_rms)
    {
        run.failed(crate::analytics::FailureCategory::CaptureFailed);
        super::failover::abandon_live();
        if state_is_idle(state) {
            super::show_error_pill(app, super::stages_transcription::AUDIO_STREAM_ERROR_MESSAGE)
                .await;
        }
        return;
    }

    if captured_audio.duration_ms < MIN_RECORDING_MS || gate_rms < min_rms {
        log::info!("recording: cancelled — capture discarded (duration/quiet gate)");
        // The same result as a stopped recording that fails this gate.
        run.report(|analytics, run_id| {
            analytics.recording_discarded(
                run_id,
                super::stages_transcription::gate_rejection(captured_audio.duration_ms, rms),
            );
        });
        super::failover::abandon_live();
        if start_stop_sounds_enabled(app) {
            crate::media::sound::play(crate::media::sound::SoundCue::Cancel);
        }
        if state_is_idle(state) {
            hide_pill(app);
        }
        return;
    }

    log::info!("recording: cancelled — capture stashed for resume");
    stash_cancelled_capture(
        app,
        state,
        captured_audio,
        CaptureOrigin::UserCancelled,
        recording_context,
    );
}

fn state_is_idle(state: &SharedState) -> bool {
    lock_state(state).is_ok_and(|st| st.lifecycle.is_idle())
}

pub fn stash_cancelled_capture(
    app: &AppHandle,
    state: &SharedState,
    audio: CapturedAudio,
    origin: CaptureOrigin,
    context: ResolvedContextIdentity,
) {
    #[allow(clippy::large_enum_variant)]
    enum StashOutcome {
        /// `quiet` while an app records, because the pill and the sounds are the app's then.
        Stashed { capture: CancelledCapture, quiet: bool },
        LockPoisoned,
        SessionActive,
    }
    let outcome = match lock_state(state) {
        Ok(st) => {
            if st.newer_is_running() {
                StashOutcome::SessionActive
            } else {
                let id = st
                    .failover_session_id
                    .clone()
                    .unwrap_or_else(super::failover::new_session_id);
                let started_at_unix = if st.failover_started_at_unix != 0 {
                    st.failover_started_at_unix
                } else {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0)
                };
                let kind = match origin {
                    CaptureOrigin::UserCancelled => super::failover::FailoverKind::Cancelled,
                    CaptureOrigin::Interrupted => super::failover::FailoverKind::Recording,
                };
                // An app that started since then replaced the target. Resume finds a new one.
                let target = if st.current_app().is_some() { Default::default() } else { st.target.clone() };
                drop(st);
                super::failover::commit_capture_with_context(
                    &audio,
                    &id,
                    kind,
                    started_at_unix,
                    Some(context.id),
                );
                let capture = CancelledCapture {
                    audio,
                    captured_at: std::time::Instant::now(),
                    id,
                    origin,
                    created_at_rfc3339: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
                    started_at_unix,
                    target,
                    context,
                };
                match lock_state(state) {
                    Ok(mut st) => {
                        if st.newer_is_running() {
                            StashOutcome::SessionActive
                        } else {
                            st.cancelled_capture = Some(capture.clone());
                            st.failover_session_id = None;
                            st.failover_reuse_id = false;
                            st.failover_started_at_unix = 0;
                            StashOutcome::Stashed { capture, quiet: st.current_app().is_some() }
                        }
                    }
                    Err(_) => StashOutcome::LockPoisoned,
                }
            }
        }
        Err(_) => StashOutcome::LockPoisoned,
    };
    match outcome {
        StashOutcome::Stashed { capture, quiet: true } => emit_cancelled_capture(app, &capture),
        StashOutcome::Stashed { capture, quiet: false } => {
            if let (Some(analytics), Some(run_id)) = (
                app.try_state::<crate::analytics::Analytics>(),
                super::state::analytics_run_id(state).as_deref(),
            ) {
                match capture.origin {
                    CaptureOrigin::UserCancelled => analytics.dictation_cancelled(run_id, true),
                    CaptureOrigin::Interrupted => analytics.delivery_outcome(run_id, "interrupted"),
                }
            }
            if start_stop_sounds_enabled(app) {
                crate::media::sound::play(crate::media::sound::SoundCue::Cancel);
            }
            emit_cancelled_capture(app, &capture);
            match capture.origin {
                CaptureOrigin::UserCancelled => show_cancelled_pill(app),
                CaptureOrigin::Interrupted => show_interrupted_pill(app),
            }
        }
        StashOutcome::SessionActive => {
            log::debug!("skipping cancelled-capture pill: a new session is active");
        }
        StashOutcome::LockPoisoned => {
            log::warn!("failed to stash cancelled capture (state lock poisoned)");
            hide_pill(app);
        }
    }
}

pub(crate) fn release_starting_reservation(state: &SharedState) {
    release_starting_reservation_for_claim(state, None, None);
}

pub(super) fn release_starting_reservation_for_claim(
    state: &SharedState,
    claim: Option<crate::media::sound::LocalMuteClaim>,
    app_session: Option<uuid::Uuid>,
) {
    let mut st = match state.lock() {
        Ok(st) => st,
        Err(poisoned) => {
            log::warn!(
                "Recording state lock was poisoned while releasing start reservation; recovering"
            );
            poisoned.into_inner()
        }
    };
    if matches!(st.lifecycle, DictationLifecycle::Starting { .. })
        && claim.is_none_or(|claim| claim.is_current())
        && reserved_by(&st, app_session)
    {
        st.finish_current();
    }
}

/// Runs the pipeline when capture ends without the user stopping it.
/// Aims the recording at Start when Start opens only after the shortcut was pressed. See `start_menu::LateStart`.
#[cfg(target_os = "windows")]
fn follow_late_start(
    app: AppHandle,
    state: SharedState,
    active: Arc<std::sync::atomic::AtomicBool>,
    before: crate::core::window_geometry::WindowTarget,
) {
    use crate::core::injection::start_menu::{is_start, LateStart, Turn};
    use crate::core::window_geometry::WindowTarget;
    if before.process_name().is_some_and(|process| is_start(&process)) {
        return;
    }
    let context = lock_state(&state).ok().and_then(|st| st.recording_context.clone());
    tauri::async_runtime::spawn(async move {
        let began = std::time::Instant::now();
        let mut late = LateStart::default();
        let mut seen = (before.id, false);
        while active.load(Ordering::Acquire) && !late.is_over(began.elapsed()) {
            let front = crate::core::window_context::get_foreground_hwnd();
            if front != seen.0 {
                let process = crate::core::window_context::get_process_name_for_hwnd(front);
                seen = (front, process.is_some_and(|process| is_start(&process)));
            }
            if let Some(turn) = late.look(seen.1, began.elapsed()) {
                let (target, context) = match turn {
                    Turn::ToStart => {
                        let target = WindowTarget::capture_foreground();
                        let context = emit_context_for_window(&app, &target);
                        (target, context.or_else(|| Some(ResolvedContextIdentity::everywhere())))
                    }
                    Turn::Back => (before.clone(), context.clone()),
                };
                let Ok(mut st) = lock_state(&state) else { return };
                // The next recording has its own target.
                if !active.load(Ordering::Acquire) || !st.is_capturing() {
                    return;
                }
                log::info!("pipeline: Start opened or closed during the recording turn={turn:?}");
                st.target = target;
                st.recording_context = context;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    });
}

fn spawn_capture_end_watcher(
    app: AppHandle,
    state: SharedState,
    stream_error: Arc<std::sync::atomic::AtomicBool>,
    ended_early: Arc<std::sync::atomic::AtomicBool>,
    active: Arc<std::sync::atomic::AtomicBool>,
    on_capture_end: CaptureEnd,
) {
    if on_capture_end == CaptureEnd::LeaveToCaller {
        return;
    }
    tauri::async_runtime::spawn(async move {
        loop {
            // Read before the reasons: each is set before `active` is cleared.
            let still_active = active.load(Ordering::Acquire);
            if stream_error.load(Ordering::Acquire) || ended_early.load(Ordering::Acquire) {
                log::warn!("pipeline: capture ended unexpectedly; stopping the active dictation");
                super::run_pipeline_for_ended_capture(
                    app,
                    state,
                    on_capture_end == CaptureEnd::EventOnly,
                    ended_early,
                )
                .await;
                break;
            }
            if !still_active {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    });
}

/// What the pill hears about the microphone, in one message.
#[derive(Clone, serde::Serialize)]
pub(super) struct VoiceUpdate<'a> {
    /// One loudness value per `ENVELOPE_WINDOW_MS`.
    pub(super) levels: &'a [f32],
    /// Whether the speech detector hears a voice, or null without one.
    pub(super) voice: Option<bool>,
    /// The unprocessed microphone level, which tells a muted microphone from a quiet one.
    pub(super) raw: f32,
}

/// Short enough that the first word shows at once, and no faster than audio arrives.
#[cfg(not(target_os = "android"))]
const LEVEL_INTERVAL_MS: u64 = 33;
#[cfg(target_os = "android")]
const LEVEL_INTERVAL_MS: u64 = 50;

pub fn spawn_level_emitter(
    app: AppHandle,
    level: Arc<std::sync::atomic::AtomicU32>,
    raw_level: Arc<std::sync::atomic::AtomicU32>,
    envelope: Arc<crate::media::audio::EnvelopeTap>,
    active: Arc<std::sync::atomic::AtomicBool>,
    speech_detected: Arc<std::sync::atomic::AtomicBool>,
    emit_globally: bool,
) {
    tauri::async_runtime::spawn(async move {
        #[cfg(target_os = "android")]
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;

        let mut speech_emitted = false;
        let mut emit_speech_detected = || {
            if speech_emitted || !speech_detected.load(Ordering::Acquire) {
                return;
            }
            speech_emitted = true;
            if emit_globally {
                let _ = app.emit("pill-speech-detected", ());
            } else {
                #[cfg(not(target_os = "android"))]
                super::pill_window::speech_detected(&app);
            }
        };

        let emit_voice = |levels: &[f32], raw: f32| {
            #[cfg(target_os = "android")]
            if !levels.is_empty() {
                crate::android::bridge::note_audio_envelope(levels);
            }
            #[cfg(target_os = "android")]
            let _ = raw;
            #[cfg(not(target_os = "android"))]
            super::pill_window::hear(&app, VoiceUpdate { levels, voice: envelope.voice(), raw });
        };

        let mut levels = Vec::with_capacity(8);
        while active.load(Ordering::Relaxed) {
            let level_val = f32::from_bits(level.load(Ordering::Relaxed));
            crate::android::bridge::note_audio_level(level_val);
            emit_speech_detected();
            if emit_globally {
                let _ = app.emit("audio-level", level_val);
            }
            envelope.drain_into(&mut levels);
            emit_voice(&levels, f32::from_bits(raw_level.load(Ordering::Relaxed)));
            tokio::time::sleep(std::time::Duration::from_millis(LEVEL_INTERVAL_MS)).await;
        }

        emit_voice(&envelope.drain(), 0.0);
        crate::android::bridge::note_audio_level(0.0);
        emit_speech_detected();
        if emit_globally {
            let _ = app.emit("audio-level", 0.0);
        }
    });
}
pub(crate) fn start_stop_sounds_enabled(app: &AppHandle) -> bool {
    store::settings_snapshot(app)
        .map(|s| {
            let config = store::load_audio_config(&s);
            crate::media::sound::set_volume(config.sound_effects_volume);
            config.sound_effects_volume > 0.0
        })
        .unwrap_or(true)
}
