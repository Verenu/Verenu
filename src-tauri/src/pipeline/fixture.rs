use super::*;
use crate::core::window_geometry::WindowTarget;

#[cfg(any(test, debug_assertions))]
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct PipelineTestSnippet {
    pub trigger: String,
    pub expansion: String,
    pub instructions: String,
}

#[cfg(any(test, debug_assertions))]
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct PipelineTestDictionaryEntry {
    pub term: String,
    pub mistake: Option<String>,
}

#[cfg(any(test, debug_assertions))]
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct PipelineTestRequest {
    pub db: Option<DbHandle>,
    pub audio: CapturedAudio,
    pub rms: f32,
    pub config: store::PipelineConfig,
    pub profile: String,
    pub target_hwnd: usize,
    pub target: WindowTarget,
    pub app_context: Option<String>,
    pub snippets: Vec<PipelineTestSnippet>,
    pub dictionary: Vec<PipelineTestDictionaryEntry>,
    pub caps_lock_on: bool,
}

#[cfg(any(test, debug_assertions))]
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct PipelineTestResult {
    pub raw_text: String,
    pub final_text_before_dictionary: String,
    pub injected_text: String,
    pub api_used: String,
    pub cleanup_cache_key: String,
    pub history_entry: db::RecentEntry,
    pub recent: Vec<db::RecentEntry>,
    pub stats: db::Stats,
}

#[cfg(any(test, debug_assertions))]
async fn transcribe_fixture_provider(
    audio: &CapturedAudio,
    config: &store::PipelineConfig,
    provider_id: &str,
    model: &str,
) -> anyhow::Result<String> {
    if provider_id == store::LOCAL {
        #[cfg(any(test, debug_assertions))]
        if let Some(result) =
            crate::testing::resolve_provider_fixture("transcription", provider_id, model)
        {
            return result;
        }
        anyhow::bail!("Missing mock fixture for local transcription model '{model}'");
    }

    let target = crate::api::Target::resolve(provider_id, &config.custom_providers)
        .ok_or_else(|| anyhow::anyhow!("Unknown provider '{provider_id}'"))?;
    transcription::transcribe(
        audio.wav_bytes()?,
        target,
        config.key_for(provider_id),
        &config.transcription_language,
        model,
        0,
        &config.speech_vocabulary,
    )
    .await
}

#[cfg(any(test, debug_assertions))]
#[allow(dead_code)]
pub async fn run_pipeline_fixture(
    request: PipelineTestRequest,
) -> anyhow::Result<PipelineTestResult> {
    if request.audio.duration_ms < MIN_RECORDING_MS {
        anyhow::bail!("Recording too short");
    }
    if request.rms < MIN_RECORDING_RMS {
        anyhow::bail!("Audio too quiet - check your mic");
    }
    if let Err(ChainProblem { message, .. }) = validate_transcription_chain(&request.config, None) {
        anyhow::bail!(message);
    }

    let db_handle = match request.db {
        Some(d) => d,
        None => db::open(":memory:")?,
    };
    let context_id = db::everywhere_context_id(&db_handle)?;
    for snippet in &request.snippets {
        db::insert_snippet_returning(
            &db_handle,
            &snippet.trigger,
            &snippet.expansion,
            &snippet.instructions,
            None,
        )?;
    }
    for entry in &request.dictionary {
        db::insert_dictionary_entry_returning(
            &db_handle,
            &entry.term,
            entry.mistake.as_deref(),
            None,
        )?;
    }

    let mut transcribed: Option<(String, String)> = None;
    let mut last_err: Option<anyhow::Error> = None;
    let mut chain = chain_for_recording(transcription_model_chain(&request.config), &request.config.transcription_language, request.audio.duration_ms as i64);
    let mut next_index = 0;
    while let Some((provider_id, model)) = chain.get(next_index).cloned() {
        next_index += 1;
        match transcribe_fixture_provider(&request.audio, &request.config, &provider_id, &model)
            .await
        {
            Ok(raw) if !raw.is_empty() => {
                transcribed = Some((
                    normalize_transcription_math_artifacts(&raw),
                    format!("{provider_id}/{model}/transcription"),
                ));
                break;
            }
            Ok(_) => {}
            Err(e) => {
                after_sync_failure(&mut chain, next_index, &provider_id, &model, &e);
                note_error(&mut last_err, e);
            }
        }
    }

    let (raw_text, api_used) = transcribed.ok_or_else(|| {
        last_err.unwrap_or_else(|| {
            anyhow::anyhow!("Transcription failed: no model in chain produced output")
        })
    })?;

    let (raw_text, _, press_enter) = send_phrase::strip_transcripts(raw_text, None, &request.config);
    if press_enter && !has_spoken_content(&raw_text) {
        anyhow::bail!(NOTHING_TO_SEND);
    }
    let (final_text_before_dictionary, dict_entries, cleanup_cache_key, _cleanup_cache_result_hash, cleanup_api_used, snippet_expansions) =
        run_cleanup_and_snippets_for_db(
            &db_handle,
            &raw_text,
            None,
            &request.config,
            &request.profile,
            request.app_context.as_deref(),
            context_id,
            None,
            None,
            0,
            None,
        )
        .await?;
    let api_used = append_cleanup_api_used(api_used, &cleanup_api_used);
    let apply_caps_lock_upper = request.config.caps_lock_uppercase_enabled && request.caps_lock_on;
    if !has_deliverable_cleanup(&final_text_before_dictionary, &request.config, &cleanup_api_used) {
        anyhow::bail!("No spoken content remained after cleanup");
    }
    let (injected_text, _applied_dict_ids, vocabulary_replacements) =
        dictionary::apply_substitutions_counted(&final_text_before_dictionary, &dict_entries);
    let injected_text = if apply_caps_lock_upper {
        injected_text.to_uppercase()
    } else {
        injected_text
    };
    let injected_text = request.config.t3_skill_catalog.as_ref().map_or_else(
        || injected_text.clone(),
        |catalog| catalog.normalize_mentions(&injected_text),
    );
    let clean_for_insert = injected_text.clone();
    let history_entry = db::insert_transcription_with_metrics(
        &db_handle,
        &raw_text,
        &clean_for_insert,
        0,
        request.audio.duration_ms as i64,
        &api_used,
        None,
        Some(context_id),
        None,
        Some((vocabulary_replacements, snippet_expansions)),
    )?;
    let injected = injection::inject_text(
        &injected_text,
        &|| {
            super::finalize::text_for_search(
                &injected_text,
                &raw_text,
                &db_handle,
                context_id,
                &dict_entries,
                None,
                &request.config.transcription_language,
                apply_caps_lock_upper,
            )
        },
        &request.target,
        request.config.contextual_formatting_enabled,
        request.config.contextual_formatting_enabled,
        &request.profile,
        &request.config.transcription_language,
        false,
        request.config.paste_in_chunks,
        press_enter,
        &|| false,
    )
    .await?;
    let recent = db::query_recent(&db_handle)?;
    let stats = db::query_stats(&db_handle)?;

    Ok(PipelineTestResult {
        raw_text,
        final_text_before_dictionary,
        injected_text: injected.text,
        api_used,
        cleanup_cache_key,
        history_entry,
        recent,
        stats,
    })
}
