use super::stages_style::{apply_app_style_overrides, resolve_app_mapping};
use super::*;
struct ExclusiveMicReleaseGuard(Option<u64>);

impl Drop for ExclusiveMicReleaseGuard {
    fn drop(&mut self) {
        if let Some(session_id) = self.0.take() {
            crate::system::volume::release_mic(session_id);
        }
    }
}

pub(crate) struct StoppedCapture {
    pub(crate) audio: CapturedAudio,
    pub(crate) nvidia_reuse: bool,
    pub(crate) realtime_reuse: Option<crate::media::realtime_reuse::Recording>,
    pub(crate) rms: f32,
    pub(crate) raw_rms: f32,
    pub(crate) recovery_write_failed: bool,
    pub(crate) stream_error: bool,
    pub(crate) speech_model: Option<crate::media::vad::SpeechModel>,
}

pub(crate) const AUDIO_STREAM_ERROR_MESSAGE: &str =
    "Microphone input stopped unexpectedly. Check that your microphone is connected, then try again.";

/// Shown when the microphone failed but the speech before that is still used.
pub(crate) const AUDIO_STREAM_PARTIAL_MESSAGE: &str =
    "Microphone input stopped unexpectedly. Verenu is using what it recorded before that.";

/// A muted input sends exact zeros. The quietest real microphone is well above this.
const DIGITAL_SILENCE: f32 = 1e-5;
const NO_AUDIO_MESSAGE: &str = "Your microphone did not send any audio. Check it, then try again.";

/// Whether a recording cut short by a microphone failure still holds speech worth keeping.
pub(super) fn capture_is_usable(duration_ms: u64, gate_rms: f32, min_rms: f32) -> bool {
    duration_ms >= MIN_RECORDING_MS && gate_rms >= min_rms
}

/// The writer deletes its own files, because a slow disk must not hold up the dictation.
fn disable_recovery_after_write_failure(app: &AppHandle) {
    if let Some(state) = app.try_state::<SharedState>() {
        // The next recording may have its own already.
        if let Some(mut st) = lock_state(state.inner()).ok().filter(|st| !st.is_capturing()) {
            st.failover_session_id = None;
            st.failover_reuse_id = false;
            st.failover_started_at_unix = 0;
        }
    }
}

/// The next recording may have started already.
pub(super) fn note_recording_ended(app: &AppHandle) {
    let next_is_on = app.try_state::<SharedState>().is_some_and(|state| {
        lock_state(state.inner()).is_ok_and(|st| st.is_capturing())
    });
    if let Some(manager) = app.try_state::<crate::local_stt::LocalTranscriptionManager>().filter(|_| !next_is_on) {
        manager.set_recording_active(false);
    }
}

pub(super) async fn stop_and_capture_audio(
    app: &AppHandle,
    mut session: audio::RecordingSession,
    exclusive_mic_session_id: Option<u64>,
) -> Result<StoppedCapture, FailureCategory> {
    let nvidia_reuse = session.nvidia_reuse;
    let realtime_reuse = session.realtime_reuse.take();
    let held_ms = session.started_at.elapsed().as_millis() as u64;
    let stop_result = tokio::task::spawn_blocking(move || {
        let _mic_release = ExclusiveMicReleaseGuard(exclusive_mic_session_id);
        session.stop()
    })
    .await;
    note_recording_ended(app);
    let audio::RecordingResult {
        samples_16k,
        sample_rate,
        duration_ms,
        rms,
        raw_rms,
        termination,
        recovery_write_failed,
        speech_model,
        #[cfg(target_os = "linux")]
        echo_outcome,
    } = match stop_result {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            log::error!("audio stop: {e}");
            let category = stop_failure(&e, held_ms);
            if category == FailureCategory::CaptureFailed && e.is::<audio::NoAudioCaptured>() {
                show_error_pill(app, NO_AUDIO_MESSAGE).await;
            } else {
                hide_pill(app);
            }
            return Err(category);
        }
        Err(e) => {
            log::error!("audio stop task panicked: {e}");
            hide_pill(app);
            return Err(FailureCategory::Internal);
        }
    };
    #[cfg(target_os = "linux")]
    if let Some(outcome) = echo_outcome {
        report_echo_outcome(app, outcome);
    }
    match termination {
        audio::RecordingTermination::Complete => {}
        audio::RecordingTermination::StreamError => {
            log::warn!("pipeline: microphone input stream stopped unexpectedly");
        }
        audio::RecordingTermination::DurationLimit => {
            log::warn!(
                "pipeline: recording reached the duration limit max_seconds={}",
                audio::MAX_RECORDING_SECONDS
            );
            let notice = format!(
                "Recording stopped at the {} minute limit. Verenu is using what it recorded.",
                audio::MAX_RECORDING_SECONDS / 60
            );
            emit_error(app, &notice);
        }
        audio::RecordingTermination::DroppedSamples => {
            log::warn!("pipeline: rejected recording because audio samples were dropped");
            show_error_pill(
                app,
                "Recording was interrupted because audio fell behind and samples were dropped. Please try again.",
            )
            .await;
            return Err(FailureCategory::CaptureFailed);
        }
    }
    if recovery_write_failed {
        log::warn!("pipeline: recovery recording could not be kept durable");
        disable_recovery_after_write_failure(app);
    }
    Ok(StoppedCapture {
        nvidia_reuse,
        realtime_reuse,
        audio: CapturedAudio::from_samples(samples_16k, sample_rate, duration_ms),
        rms,
        raw_rms,
        recovery_write_failed,
        speech_model,
        stream_error: termination == audio::RecordingTermination::StreamError,
    })
}

/// The Audio settings page keeps showing a problem. The notices appear only when
/// it is new, so a missing tool does not interrupt every dictation.
#[cfg(target_os = "linux")]
fn report_echo_outcome(
    app: &AppHandle,
    outcome: Result<(), crate::media::pipewire_echo::EchoProblem>,
) {
    if !crate::media::pipewire_echo::record_outcome(outcome) {
        return;
    }
    let message = outcome.err().map(|problem| problem.message());
    app.emit("verenu:echo-cancellation-problem", message).ok();
    if let Some(message) = message {
        app.emit("verenu:model-notice", message).ok();
        if !crate::is_dev_session() {
            crate::system::notify::notify_echo_cancellation_problem(app, message);
        }
    }
}

pub(super) fn validate_captured_audio(
    app: &AppHandle,
    audio: &CapturedAudio,
    rms: f32,
    raw_rms: f32,
    min_rms: f32,
    active_gain: f32,
) -> bool {
    let gate_rms = effective_recording_rms(rms, raw_rms, active_gain);
    if audio.duration_ms < MIN_RECORDING_MS || gate_rms < min_rms {
        let msg = if audio.duration_ms < MIN_RECORDING_MS {
            "Recording too short"
        } else if cfg!(desktop) && raw_rms < DIGITAL_SILENCE {
            NO_AUDIO_MESSAGE
        } else {
            "Audio too quiet — check your mic"
        };
        log::debug!(
            "pipeline: rejected — duration={}ms rms={rms:.4} gate_rms={gate_rms:.4} min_rms={min_rms:.4}",
            audio.duration_ms
        );
        reject_with_pill(app, msg);
        return false;
    }
    true
}

/// A tap that ends before the microphone delivers a sample is a short recording,
/// not a broken microphone.
pub(super) fn stop_failure(error: &anyhow::Error, held_ms: u64) -> FailureCategory {
    if error.is::<audio::NoAudioCaptured>() && held_ms < MIN_RECORDING_MS {
        FailureCategory::AudioTooShort
    } else {
        FailureCategory::CaptureFailed
    }
}

/// Why the length and volume gate turned a recording away.
pub(super) fn gate_rejection(duration_ms: u64, rms: f32) -> FailureCategory {
    if duration_ms < MIN_RECORDING_MS {
        FailureCategory::AudioTooShort
    } else if rms == 0.0 {
        FailureCategory::AudioEmpty
    } else {
        FailureCategory::AudioTooQuiet
    }
}

pub(super) fn passes_speech_gate(
    app: &AppHandle,
    rms: f32,
    raw_rms: f32,
    min_rms: f32,
    active_gain: f32,
    vad_result: Option<&crate::media::vad::SpeechDetectionResult>,
) -> bool {
    let gate_rms = effective_recording_rms(rms, raw_rms, active_gain);
    if speech_gate_accepts(vad_result, gate_rms, min_rms) {
        log::debug!(
            "pipeline: speech gate accepted gate_rms={gate_rms:.4} min_rms={min_rms:.4} vad={:?}",
            vad_result
        );
        return true;
    }
    log::debug!(
        "pipeline: speech gate rejected — no speech detected rms={rms:.4} min_rms={min_rms:.4} vad={:?}",
        vad_result
    );
    reject_with_pill(app, "No speech detected");
    false
}

pub(super) fn speech_gate_accepts(
    vad_result: Option<&crate::media::vad::SpeechDetectionResult>,
    gate_rms: f32,
    min_rms: f32,
) -> bool {
    vad_result.map_or(gate_rms >= min_rms, |result| result.contains_speech)
}

pub(super) async fn open_config_and_context(
    app: &AppHandle,
    process_name: &str,
    context: Option<&db::Context>,
) -> Result<(store::PipelineConfig, String), FailureCategory> {
    let settings_store = match store::settings_snapshot(app) {
        Ok(s) => s,
        Err(e) => {
            log::error!("store: {e}");
            hide_pill(app);
            return Err(FailureCategory::StorageFailed);
        }
    };
    let mut cfg = store::load_pipeline_config(&settings_store);
    if let Err(ChainProblem { category, message }) = validate_transcription_chain(&cfg, None) {
        show_error_pill(app, &message).await;
        return Err(category);
    }
    let mapping = resolve_app_mapping(Some(&settings_store), process_name);
    let everywhere_context = db::query_context(app.state::<DbHandle>().inner(), db::EVERYWHERE_CONTEXT_ID).ok();
    let profile = apply_app_style_overrides(&mut cfg, mapping.as_ref(), context, everywhere_context.as_ref());
    if let Some(context) = context {
        cfg.speech_vocabulary = crate::local_stt::vocabulary::Vocabulary::for_context(
            app.state::<DbHandle>().inner(), context.id,
        ).unwrap_or_default();
    }
    log::debug!(
        "pipeline: app mapping resolved process={process_name} matched={} profile={profile} cleanup_intensity={} default_tone={}",
        mapping.as_ref().map(|m| m.exe.as_str()).unwrap_or("none"),
        cfg.cleanup_intensity,
        cfg.default_tone,
    );
    Ok((cfg, profile))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn transcribe_any(
    app: &AppHandle,
    audio: &CapturedAudio,
    provider_id: &str,
    customs: &[crate::api::custom::CustomProvider],
    api_key: Option<&str>,
    language: &str,
    model: &str,
    gen: u64,
    vocabulary: &crate::local_stt::vocabulary::Vocabulary,
) -> anyhow::Result<String> {
    let started = std::time::Instant::now();
    if provider_id == store::LOCAL {
        let manager = app
            .state::<crate::local_stt::LocalTranscriptionManager>()
            .inner()
            .clone();
        let state = manager.state();
        let already_warm = state.is_loaded && state.current_model_id.as_deref() == Some(model);
        if !already_warm {
            pill_model_loading(app);
        }
        let result = crate::local_stt::transcribe::transcribe(
            manager,
            app.clone(),
            model.to_string(),
            Arc::clone(&audio.samples_16k),
            audio.sample_rate,
            language.to_string(),
            vocabulary.clone(),
            false,
            {
                let app = app.clone();
                move || pill_model_ready(&app)
            },
        )
        .await;
        if already_warm {
            crate::model_performance::record(
                "transcription",
                provider_id,
                model,
                started.elapsed().as_secs_f64() * 1000.0 * 10_000.0
                    / audio.duration_ms.max(1) as f64,
                result.is_ok(),
            );
        }
        if !already_warm {
            // Also covers a model that could not be loaded.
            pill_model_ready(app);
        }
        return result;
    }

    let target = crate::api::Target::resolve(provider_id, customs)
        .ok_or_else(|| anyhow::anyhow!("The custom provider for this model was removed"))?;
    let key = match (&target, api_key) {
        (crate::api::Target::Custom(p), _) if !p.requires_key => api_key.unwrap_or_default(),
        (_, Some(key)) => key,
        _ => anyhow::bail!("No API key saved for {provider_id}"),
    };
    let timeout = std::time::Duration::from_secs((20 + audio.duration_ms / 500).min(120));
    let request = transcription::transcribe(audio.wav_bytes()?, target, key, language, model, gen, vocabulary);
    let result = crate::api::upload::in_time(timeout, request).await;
    if result.is_ok() && !crate::api::custom::is_custom_id(provider_id) {
        crate::system::connectivity::note_online();
    }
    crate::model_performance::record(
        "transcription",
        provider_id,
        model,
        started.elapsed().as_secs_f64() * 1000.0 * 10_000.0 / audio.duration_ms.max(1) as f64,
        result.is_ok(),
    );
    result
}

pub(super) async fn confirm_offline(app: &AppHandle) -> bool {
    let checks_enabled = store::settings_snapshot(app)
        .map(|s| {
            s.get(store::VERENU_SERVICE_CHECKS_ENABLED)
                .and_then(|v| v.as_bool())
                .unwrap_or(true)
        })
        .unwrap_or(true);
    crate::system::connectivity::confirm_offline(checks_enabled).await
}

/// The error is the message the user has already been shown.
pub(super) async fn run_transcription(
    app: &AppHandle,
    audio: &CapturedAudio,
    cfg: &store::PipelineConfig,
    gen: u64,
    telemetry: &PipelineTelemetry,
) -> Result<(String, String, Option<TranscriptCandidate>), String> {
    log::debug!(
        "pipeline: transcription stage start gen={} provider={} model={} language={} wav_bytes={} pcm_samples={}",
        gen,
        cfg.transcription_provider,
        cfg.transcription_default_model,
        cfg.transcription_language,
        audio.wav_len(),
        audio.samples_16k.len()
    );

    let dual_enabled = cfg.dual_transcription_enabled && transcription_model_chain(cfg).len() > 1;
    let mut empty_moonshine_model = None;
    let mut result = if dual_enabled {
        run_dual_transcription_candidates(app, audio, cfg, gen, telemetry, &mut empty_moonshine_model).await
    } else {
        run_primary_transcription_chain(app, audio, cfg, gen, telemetry, &mut empty_moonshine_model)
            .await
            .map(|(raw, provider, model)| (raw, provider, model, None))
    };
    if result.is_err() {
        if let Some(model) = forced_model(audio, empty_moonshine_model).await {
            if let Some(raw) = force_local_text(app, audio, cfg, &model).await {
                log::info!("pipeline: forced first word recovered text gen={gen} model={model}");
                result = Ok((raw, store::LOCAL.to_string(), model, None));
            }
        }
    }
    let (raw, provider_id, model, alternate_result) = match result {
        Ok((raw, provider_id, model, alternate)) => (raw, provider_id, model, alternate),
        Err(error) => {
            let user_msg = crate::api::user_facing_error(&error);
            log::error!(
                "pipeline: transcription failed gen={} error={}",
                gen,
                trim_err(&error.to_string())
            );
            if crate::api::is_connectivity_error(&error) && confirm_offline(app).await {
                emit_connectivity_recheck(app);
                let message = "No internet connection — check your network and try again.";
                show_error_pill(app, message).await;
                return Err(message.to_string());
            }
            if crate::api::is_retryable_provider_error(&error) {
                emit_provider_recheck(app);
            }
            show_error_pill(app, &user_msg).await;
            return Err(user_msg);
        }
    };

    // Kept as the provider sent it. `raw_transcript` is what is left after the fixes below.
    telemetry.archive(|draft| {
        draft.set("provider_transcript", serde_json::json!(raw));
        draft.set("provider_alternate_transcript", serde_json::json!(alternate_result.as_ref().map(|(text, _, _)| text)));
    });
    let corroborated_candidate = alternate_result.as_ref().is_some_and(|(alternate, _, _)| {
        let primary = prepare_transcript_text(alternate, false, true);
        let alternate = prepare_transcript_text(&raw, false, true);
        !primary.trim().is_empty() && primary.trim().eq_ignore_ascii_case(alternate.trim())
    });
    let primary_text =
        prepare_transcript_text(&raw, alternate_result.is_some(), corroborated_candidate);
    if primary_text.is_empty() {
        telemetry.discarded(FailureCategory::EmptyResponse);
        let message = "Nothing transcribed - please try speaking more clearly";
        show_error_pill(app, message).await;
        return Err(message.to_string());
    }
    let alternate = alternate_result.and_then(|(text, provider, model)| {
        let text = prepare_transcript_text(&text, true, corroborated_candidate);
        (!text.is_empty()).then_some(TranscriptCandidate {
            text,
            provider,
            model,
        })
    });
    let mut notices = Vec::new();
    if provider_id == store::LOCAL && cfg.transcription_provider != store::LOCAL {
        notices.push("Used local speech models because cloud transcription was unavailable.");
    }
    if cfg.dual_transcription_enabled && alternate.is_none() {
        notices.push(
            "Only one speech model succeeded. The second transcription check was unavailable.",
        );
    }
    if !notices.is_empty() {
        app.emit("verenu:model-notice", notices.join(" ")).ok();
    }
    let api_used = match &alternate {
        Some(candidate) => format!(
            "primary={}/{};secondary={}/{}",
            provider_id, model, candidate.provider, candidate.model
        ),
        None => format!("{provider_id}/{model}/transcription"),
    };
    Ok((primary_text, api_used, alternate))
}

/// Remembers the first Moonshine model that returned nothing. Text cannot be forced
/// from any other engine.
fn note_empty_model(empty_moonshine_model: &mut Option<String>, provider: &str, model: String) {
    let is_moonshine = provider == store::LOCAL
        && crate::local_stt::model::manifest_by_id(&model).is_some_and(|manifest| {
            manifest.engine_type == crate::local_stt::model::LocalSttEngineType::MoonshineStreaming
        });
    if is_moonshine {
        empty_moonshine_model.get_or_insert(model);
    }
}

/// The local model to force text from after every model failed. It must have run and
/// returned nothing on a recording with clear speech, because forcing writes words for
/// any sound, including noise.
async fn forced_model(audio: &CapturedAudio, empty_moonshine_model: Option<String>) -> Option<String> {
    let model = empty_moonshine_model?;
    let samples = Arc::clone(&audio.samples_16k);
    let clear = tokio::task::spawn_blocking(move || crate::media::vad::has_clear_speech(&samples))
        .await
        .map_err(anyhow::Error::from)
        .and_then(|result| result)
        .inspect_err(|error| log::warn!("pipeline: clear speech check failed error={error}"));
    clear.unwrap_or(false).then_some(model)
}

async fn force_local_text(
    app: &AppHandle,
    audio: &CapturedAudio,
    cfg: &store::PipelineConfig,
    model: &str,
) -> Option<String> {
    let manager = app
        .state::<crate::local_stt::LocalTranscriptionManager>()
        .inner()
        .clone();
    crate::local_stt::transcribe::transcribe(
        manager,
        app.clone(),
        model.to_string(),
        Arc::clone(&audio.samples_16k),
        audio.sample_rate,
        cfg.transcription_language.clone(),
        cfg.speech_vocabulary.clone(),
        true,
        || {},
    )
    .await
    .inspect_err(|error| {
        log::warn!("pipeline: forced first word failed error={}", trim_err(&error.to_string()));
    })
    .ok()
    .filter(|text| !text.is_empty())
}

const DUAL_TRANSCRIPTION_TIMEOUT_SECS: u64 = 30;

type CandidateOutcome = (usize, String, String, anyhow::Result<String>);
type DualSelection = (String, String, String, Option<(String, String, String)>);

async fn run_dual_transcription_candidates(
    app: &AppHandle,
    audio: &CapturedAudio,
    cfg: &store::PipelineConfig,
    gen: u64,
    telemetry: &PipelineTelemetry,
    empty_moonshine_model: &mut Option<String>,
) -> anyhow::Result<(String, String, String, Option<(String, String, String)>)> {
    let mut chain = chain_for_recording(runtime_model_chain(Some(app), cfg, "transcription"), &cfg.transcription_language, audio.duration_ms as i64);
    let mut next_index = 0usize;
    let mut in_flight = tokio::task::JoinSet::<CandidateOutcome>::new();
    let mut successes = Vec::<(usize, String, String, String)>::new();
    let mut last_err: Option<anyhow::Error> = None;
    let mut heard_nothing = false;
    let mut offline = crate::system::connectivity::recently_confirmed_offline();
    loop {
        while next_index < chain.len() && successes.len() + in_flight.len() < 2 {
            let (provider, model) = &chain[next_index];
            if !candidate_available_offline(provider, offline) {
                telemetry.provider_skipped(Stage::Transcription, provider, model, FailureCategory::Network);
                next_index += 1;
                continue;
            }
            if provider == store::LOCAL && !in_flight.is_empty() {
                break;
            }
            telemetry.attempt(Stage::Transcription, provider);
            spawn_transcription_candidate(
                &mut in_flight,
                app,
                audio,
                cfg,
                next_index,
                chain[next_index].clone(),
                next_index > 0 && provider != store::LOCAL,
                gen,
                telemetry.usage_collector(),
            );
            telemetry.archive(|draft| draft.secret(&cfg.key_for_request(&chain[next_index].0)));
            next_index += 1;
            if provider == store::LOCAL {
                break;
            }
        }
        let Some(joined) = in_flight.join_next().await else {
            break;
        };
        match joined {
            Ok((index, provider, model, Ok(text))) if !text.trim().is_empty() => {
                log::debug!(
                    "pipeline: dual transcription candidate success index={} provider={} model={} chars={}",
                    index,
                    provider,
                    model,
                    text.chars().count()
                );
                telemetry.answered(Stage::Transcription, &provider);
                successes.push((index, text, provider, model));
                if successes.len() >= 2 {
                    in_flight.abort_all();
                    break;
                }
            }
            Ok((index, provider, model, Ok(_))) => {
                heard_nothing = true;
                telemetry.provider_unusable(Stage::Transcription, &provider, &model, FailureCategory::EmptyResponse);
                log::warn!(
                    "pipeline: dual transcription candidate empty index={} provider={} model={}",
                    index,
                    provider,
                    model
                );
                note_empty_model(empty_moonshine_model, &provider, model);
            }
            Ok((index, provider, model, Err(error))) => {
                telemetry.provider_failed(Stage::Transcription, &provider, &model, &error);
                log::warn!(
                    "pipeline: dual transcription candidate failed index={} provider={} model={} error={}",
                    index,
                    provider,
                    model,
                    trim_err(&error.to_string())
                );
                if provider != store::LOCAL
                    && (crate::api::is_connectivity_error(&error)
                        || error.to_string().contains("timeout"))
                    && !offline
                {
                    offline = confirm_offline(app).await;
                }
                after_sync_failure(&mut chain, next_index, &provider, &model, &error);
                note_error(&mut last_err, error);
            }
            Err(error) => {
                log::warn!("pipeline: dual transcription task failed error={error}");
            }
        }
    }

    let Some((primary_text, primary_provider, primary_model, alternate)) =
        select_dual_transcription_successes(successes, telemetry)
    else {
        return Err(chain_error(last_err, heard_nothing));
    };
    Ok((primary_text, primary_provider, primary_model, alternate))
}

fn select_dual_transcription_successes(
    mut successes: Vec<(usize, String, String, String)>,
    telemetry: &PipelineTelemetry,
) -> Option<DualSelection> {
    successes.sort_by_key(|(index, _, _, _)| *index);
    let mut successes = successes.into_iter();
    let (index, text, provider, model) = successes.next()?;
    if index > 0 {
        telemetry.fallback("transcription");
    }
    let alternate = successes.next().map(|(_, text, provider, model)| (text, provider, model));
    Some((text, provider, model, alternate))
}

#[cfg(test)]
mod dual_selection_tests {
    use super::*;

    #[test]
    fn a_model_that_heard_nothing_outranks_one_that_could_not_run() {
        let missing = || Some(anyhow::anyhow!("Download the selected local model."));
        assert!(chain_error(missing(), true).to_string().starts_with("Nothing transcribed"));
        assert!(chain_error(missing(), false).to_string().starts_with("Download"));
        assert!(chain_error(None, false).to_string().starts_with("Nothing transcribed"));
    }

    #[test]
    fn a_refused_key_is_what_the_user_hears_about() {
        let refused = |provider, model| crate::api::auth_401_error(provider, model, "-", crate::api::AuthErrorCategory::InvalidOrRevokedKey);
        let mut last = None;
        note_error(&mut last, refused("AssemblyAI", store::ASSEMBLYAI_SYNC_MODEL));
        note_error(&mut last, anyhow::anyhow!("Groq is busy"));
        assert!(crate::api::user_facing_error(&last.unwrap()).contains("AssemblyAI API key"));
        // Other models work as before.
        let mut last = Some(refused("Groq", "whisper-large-v3"));
        note_error(&mut last, anyhow::anyhow!("OpenAI is busy"));
        assert_eq!(last.unwrap().to_string(), "OpenAI is busy");
    }

    #[test]
    fn an_earlier_empty_model_does_not_take_the_place_of_moonshine() {
        let mut empty = None;
        for (provider, model) in [
            ("groq", "moonshine-tiny"),
            (store::LOCAL, "whisper-small"),
            (store::LOCAL, "moonshine-tiny"),
            (store::LOCAL, "moonshine-small"),
        ] {
            note_empty_model(&mut empty, provider, model.to_string());
        }
        assert_eq!(empty.as_deref(), Some("moonshine-tiny"));
    }

    #[tokio::test]
    async fn text_is_forced_only_from_an_empty_moonshine_model_with_clear_speech() {
        let empty = || Some("moonshine-tiny".to_string());
        let loud = CapturedAudio::from_samples(vec![0.2; 16_000], 16_000, 1_000);
        assert_eq!(forced_model(&loud, empty()).await, None, "loud audio alone is not speech");

        let wav = include_bytes!("../../../resources/model-speed-sample.wav");
        let speech = hound::WavReader::new(wav.as_slice())
            .expect("sample")
            .samples::<i16>()
            .map(|sample| f32::from(sample.expect("sample")) / 32_768.0)
            .collect();
        let speech = CapturedAudio::from_samples(speech, 16_000, 1_000);
        assert_eq!(forced_model(&speech, None).await, None);
        assert_eq!(forced_model(&speech, empty()).await, empty());
    }

    #[test]
    fn selected_dual_candidate_records_fallback_only_when_primary_is_missing() {
        for (indices, expected) in [(vec![1, 2], true), (vec![1, 0], false), (vec![], false)] {
            let telemetry = PipelineTelemetry::new(None, None);
            let candidates = indices.into_iter().map(|index| {
                (index, format!("text{index}"), format!("provider{index}"), "model".into())
            }).collect();
            let selected = select_dual_transcription_successes(candidates, &telemetry);
            if let Some((_, provider, _, _)) = selected {
                assert_eq!(provider, if expected { "provider1" } else { "provider0" });
            }
            let log = telemetry.history_log(1, 1000, &[]);
            assert_eq!(!log["failures"].as_array().unwrap().is_empty(), expected);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_transcription_candidate(
    in_flight: &mut tokio::task::JoinSet<CandidateOutcome>,
    app: &AppHandle,
    audio: &CapturedAudio,
    cfg: &store::PipelineConfig,
    index: usize,
    candidate: (String, String),
    bounded: bool,
    gen: u64,
    usage: crate::api::usage::Collector,
) {
    let app = app.clone();
    let audio = audio.clone();
    let key = cfg.key_for_request(&candidate.0);
    let language = cfg.transcription_language.clone();
    let customs = cfg.custom_providers.clone();
    let vocabulary = cfg.speech_vocabulary.clone();
    in_flight.spawn(async move {
        let (provider, model) = candidate;
        let request = crate::api::usage::scope(Some(usage), "transcription", &provider, &model, transcribe_any(
            &app,
            &audio,
            &provider,
            &customs,
            if key.is_empty() { None } else { Some(key.as_str()) },
            &language,
            &model,
            gen,
            &vocabulary,
        ));
        let result = if bounded {
            match tokio::time::timeout(
                std::time::Duration::from_secs(DUAL_TRANSCRIPTION_TIMEOUT_SECS),
                request,
            )
            .await
            {
                Ok(result) => result,
                Err(_) => Err(anyhow::anyhow!(
                    "secondary transcription timed out after {} seconds",
                    DUAL_TRANSCRIPTION_TIMEOUT_SECS
                )),
            }
        } else {
            request.await
        };
        (index, provider, model, result)
    });
}

fn prepare_transcript_text(
    raw: &str,
    strip_provider_artifacts: bool,
    preserve_corroborated_artifacts: bool,
) -> String {
    let normalized = normalize_transcription_math_artifacts(raw);
    let normalized = if preserve_corroborated_artifacts {
        normalized
    } else {
        strip_trailing_hallucination(&strip_hallucinated_suffix(&normalized))
    };
    let normalized = crate::system::text::collapse_degenerate_word_runs(&normalized);
    if strip_provider_artifacts && !preserve_corroborated_artifacts {
        crate::pipeline::gates::strip_provider_artifacts(&normalized)
    } else {
        normalized
    }
}

async fn run_primary_transcription_chain(
    app: &AppHandle,
    audio: &CapturedAudio,
    cfg: &store::PipelineConfig,
    gen: u64,
    telemetry: &PipelineTelemetry,
    empty_moonshine_model: &mut Option<String>,
) -> anyhow::Result<(String, String, String)> {
    let mut last_err: Option<anyhow::Error> = None;
    let mut heard_nothing = false;
    let mut offline = crate::system::connectivity::recently_confirmed_offline();
    let mut chain = chain_for_recording(runtime_model_chain(Some(app), cfg, "transcription"), &cfg.transcription_language, audio.duration_ms as i64);
    let mut next_index = 0;
    while let Some((provider_id, model)) = chain.get(next_index).cloned() {
        let provider_index = next_index;
        next_index += 1;
        if !candidate_available_offline(&provider_id, offline) {
            telemetry.provider_skipped(Stage::Transcription, &provider_id, &model, FailureCategory::Network);
            continue;
        }
        let key = cfg.key_for_request(&provider_id);
        telemetry.archive(|draft| draft.secret(&key));
        telemetry.attempt(Stage::Transcription, &provider_id);
        match crate::api::usage::scope(Some(telemetry.usage_collector()), "transcription", &provider_id, &model, transcribe_any(
            app,
            audio,
            &provider_id,
            &cfg.custom_providers,
            if key.is_empty() {
                None
            } else {
                Some(key.as_str())
            },
            &cfg.transcription_language,
            &model,
            gen,
            &cfg.speech_vocabulary,
        ))
        .await
        {
            Ok(raw) if !raw.is_empty() => {
                if provider_index > 0 { telemetry.fallback("transcription"); }
                log::debug!(
                    "pipeline: transcription provider success gen={} provider={} model={} chars={}",
                    gen,
                    provider_id,
                    model,
                    raw.chars().count()
                );
                return Ok((raw, provider_id, model));
            }
            Ok(_) => {
                heard_nothing = true;
                telemetry.provider_unusable(
                    Stage::Transcription,
                    &provider_id,
                    &model,
                    FailureCategory::EmptyResponse,
                );
                note_empty_model(empty_moonshine_model, &provider_id, model);
            }
            Err(e) => {
                telemetry.provider_failed(Stage::Transcription, &provider_id, &model, &e);
                let retryable = crate::api::is_retryable_provider_error(&e);
                if provider_id != store::LOCAL
                    && (crate::api::is_connectivity_error(&e) || e.to_string().contains("timeout"))
                    && !offline
                {
                    offline = confirm_offline(app).await;
                }
                log::warn!(
                    "pipeline: transcription provider failed gen={} provider={} model={} retryable={} error={}",
                    gen,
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

    Err(chain_error(last_err, heard_nothing))
}

/// Keeps the last error, or the one about a key that Sync refused, because that one can be fixed.
pub(super) fn note_error(last_err: &mut Option<anyhow::Error>, error: anyhow::Error) {
    let refused = |error: &anyhow::Error| crate::api::is_wrong_key_error(error) && error.to_string().contains(store::ASSEMBLYAI_SYNC_MODEL);
    if !last_err.as_ref().is_some_and(refused) { *last_err = Some(error); }
}

/// Why no model in the chain produced text. A model that worked and heard nothing says more about
/// the recording than another model that is missing or unreachable.
fn chain_error(last_err: Option<anyhow::Error>, heard_nothing: bool) -> anyhow::Error {
    match last_err {
        Some(error) if !heard_nothing => error,
        _ => anyhow::anyhow!("Nothing transcribed - please try speaking more clearly"),
    }
}
