use super::stages_style::ensure_terminal_punctuation;
use super::*;

const CLEANUP_FAST_ATTEMPT_TIMEOUT_SECS: u64 = 3;
const CLEANUP_FAST_ATTEMPTS: u8 = 2;
pub(super) const CLEANUP_PROMPT_VERSION: &str = "dictation-v12";

fn cleanup_failure_notice(is_dev_session: bool, in_app: impl FnOnce(), desktop: impl FnOnce()) {
    in_app();
    if !is_dev_session {
        desktop();
    }
}

#[cfg(test)]
mod notice_tests {
    use super::cleanup_failure_notice;
    use std::cell::Cell;

    #[test]
    fn development_sessions_keep_in_app_notice_without_desktop_notification() {
        for (dev_session, expected_desktop) in [(true, false), (false, true)] {
            let in_app = Cell::new(false);
            let desktop = Cell::new(false);
            cleanup_failure_notice(dev_session, || in_app.set(true), || desktop.set(true));
            assert!(in_app.get());
            assert_eq!(desktop.get(), expected_desktop);
        }
    }
}

fn cleanup_soft_timeout_error(provider: &str, model: &str, timeout_secs: u64) -> anyhow::Error {
    anyhow::anyhow!(
        "CLEANUP_SOFT_TIMEOUT provider={provider} model={model} timeout_secs={timeout_secs}"
    )
}

/// Longest dictation, in bytes, whose cleaned reply a model writing 100 tokens
/// a second can finish within one fast attempt. That is about 235 English words
/// or 430 Chinese characters.
const CLEANUP_FAST_ATTEMPT_MAX_BYTES: usize = 1300;

/// Seconds per attempt, and attempts per cloud model. A long reply cannot be
/// written in the usual 3 seconds, and repeating it would time out again, so it
/// gets one longer attempt instead of two short ones. Light and Medium spend
/// the same total time either way. Merges of two transcripts can take longer.
fn cloud_attempt_budget(intensity: &str, primary: &str, alternate: Option<&str>) -> (u64, u8) {
    let fast = (CLEANUP_FAST_ATTEMPT_TIMEOUT_SECS, CLEANUP_FAST_ATTEMPTS);
    match (intensity, alternate) {
        ("none", Some(alternate)) => {
            match u64::from(prompts::fusion_max_output_tokens(primary, alternate) / 512) {
                0 => fast,
                extra_secs => (CLEANUP_FAST_ATTEMPT_TIMEOUT_SECS + extra_secs, 1),
            }
        }
        ("none" | "high", _) => fast,
        _ if primary.len() > CLEANUP_FAST_ATTEMPT_MAX_BYTES => (
            CLEANUP_FAST_ATTEMPT_TIMEOUT_SECS * u64::from(CLEANUP_FAST_ATTEMPTS),
            1,
        ),
        _ => fast,
    }
}

#[cfg(test)]
mod attempt_budget_tests {
    use super::cloud_attempt_budget;

    #[test]
    fn only_long_merges_trade_the_retry_for_a_longer_attempt() {
        let words = |count: usize| "dictated ".repeat(count);
        let budget = |intensity, count| {
            cloud_attempt_budget(intensity, &words(count), Some(words(count).as_str()))
        };
        assert_eq!(budget("none", 100), (3, 2));
        assert_eq!(budget("none", 400), (6, 1));
        assert_eq!(budget("none", 5000), (11, 1));
        assert_eq!(budget("high", 1000), (3, 2));
        assert_eq!(cloud_attempt_budget("none", &words(1000), None), (3, 2));
    }

    #[test]
    fn long_cleanup_trades_the_retry_for_one_attempt_of_the_same_total_time() {
        for intensity in ["light", "medium"] {
            for (unit, longest_fast) in [("word ", 260), ("会", 433)] {
                let budget = |count| cloud_attempt_budget(intensity, &unit.repeat(count), None);
                assert_eq!(budget(1), (3, 2));
                assert_eq!(budget(longest_fast), (3, 2));
                assert_eq!(budget(longest_fast + 1), (6, 1));
                assert_eq!(budget(20_000), (6, 1));
            }
        }
    }
}

fn is_cleanup_soft_timeout(error: &anyhow::Error) -> bool {
    error.to_string().starts_with("CLEANUP_SOFT_TIMEOUT ")
}

#[allow(clippy::too_many_arguments)]
async fn run_local_cleanup_request(
    app: Option<&AppHandle>,
    model: &str,
    expanded: &str,
    profile: &str,
    intensity: &str,
    extra_rules: &str,
    evidence: &str,
    app_context: Option<&str>,
    custom_template: Option<&str>,
    alternate_transcript: Option<&str>,
) -> anyhow::Result<String> {
    #[cfg(any(test, debug_assertions))]
    if let Some(result) = crate::testing::resolve_provider_fixture("cleanup", "local", model) {
        return result;
    }

    let prompt = prompts::get_cleanup_prompt_with_alternate_and_evidence(
        "local",
        model,
        profile,
        intensity,
        extra_rules,
        evidence,
        app_context,
        expanded,
        custom_template,
        alternate_transcript,
    );
    let max_output_tokens = if intensity == "none" {
        alternate_transcript
            .map(|alternate| prompts::fusion_max_output_tokens(expanded, alternate))
            .unwrap_or_else(|| prompts::cleanup_max_output_tokens(store::LOCAL, intensity, expanded))
    } else {
        prompts::cleanup_max_output_tokens(store::LOCAL, intensity, expanded)
    };
    #[cfg(test)]
    if let Some(endpoint) = crate::testing::local_cleanup_endpoint() {
        return crate::local_llm::runtime::request_cleanup_with_alternate(
            &endpoint,
            model,
            &prompt,
            expanded,
            alternate_transcript,
            max_output_tokens,
        )
        .await;
    }

    let app = app.ok_or_else(|| anyhow::anyhow!("Local cleanup runtime unavailable"))?;
    let manager = app
        .state::<crate::local_llm::LocalLlmManager>()
        .inner()
        .clone();
    let state = manager.state();
    let already_warm = state.is_loaded && state.current_model_id.as_deref() == Some(model);
    if !already_warm {
        super::pill_model_loading(app);
    }
    let result = manager
        .cleanup_with_prompt_and_alternate(
            app,
            model,
            expanded,
            &prompt,
            alternate_transcript,
            max_output_tokens,
            || super::pill_model_ready(app),
        )
        .await;
    if !already_warm {
        // Also covers a model that could not be loaded.
        super::pill_model_ready(app);
    }
    result
}

fn cleanup_output_is_unusable(intensity: &str, reference: &str, text: &str) -> bool {
    prompts::looks_like_refusal(text)
        || prompts::looks_like_model_artifact_leak(text)
        || prompts::looks_like_degenerate_repetition(text)
        || prompts::looks_like_fabricated_content(reference, text)
        || prompts::looks_like_excessive_content_loss(intensity, reference, text)
        || prompts::looks_like_unwanted_expansion(intensity, reference, text)
        || prompts::looks_like_perspective_flip(reference, text)
}

pub(crate) fn cleanup_output_is_unusable_against_candidates(
    intensity: &str,
    primary: &str,
    alternate: Option<&str>,
    text: &str,
) -> bool {
    let intrinsic_failure = prompts::looks_like_refusal(text)
        || prompts::looks_like_model_artifact_leak(text)
        || prompts::looks_like_degenerate_repetition(text);
    if intrinsic_failure {
        return true;
    }

    let primary_failure = cleanup_output_is_unusable(intensity, primary, text);
    match alternate {
        Some(alternate) => {
            primary_failure && cleanup_output_is_unusable(intensity, alternate, text)
        }
        None => primary_failure,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn guard_cleanup_refusal(
    cleaned: String,
    raw: &str,
    expanded: &str,
    provider_id: &str,
    customs: &[crate::api::custom::CustomProvider],
    model: &str,
    key: &str,
    profile: &str,
    intensity: &str,
    extra_rules: &str,
    evidence: &str,
    app_context: Option<&str>,
    app: Option<&AppHandle>,
    alternate_transcript: Option<&str>,
    gen: u64,
    telemetry: Option<&PipelineTelemetry>,
) -> Option<String> {
    if !cleanup_output_is_unusable_against_candidates(
        intensity,
        expanded,
        alternate_transcript,
        &cleaned,
    ) || prompts::looks_like_refusal(raw)
    {
        return Some(cleaned);
    }

    log::warn!(
        "pipeline: cleanup output looks like a refusal, leaked model internals, or fabricated content, retrying once with hardened prompt provider={provider_id} model={model}"
    );

    if let Some(telemetry) = telemetry {
        telemetry.retry(2, "output_rejected");
        telemetry.attempt(Stage::Cleanup, provider_id);
    }
    let retried = if provider_id == store::LOCAL {
        crate::api::cleanup_capture::attempt(provider_id, model, "retry_after_rejection", run_local_cleanup_request(
            app,
            model,
            expanded,
            profile,
            intensity,
            extra_rules,
            evidence,
            app_context,
            Some(prompts::hardened_retry_template()),
            alternate_transcript,
        ))
        .await
    } else {
        let Some(cp) = crate::api::Target::resolve(provider_id, customs) else {
            return Some(cleaned);
        };
        crate::api::usage::scope(telemetry.map(|t| t.usage_collector()), "cleanup", provider_id, model, crate::api::cleanup_capture::attempt(provider_id, model, "retry_after_rejection", cleanup::cleanup_with_alternate_and_evidence(
            expanded,
            cp,
            key,
            model,
            profile,
            intensity,
            extra_rules,
            evidence,
            app_context,
            Some(prompts::hardened_retry_template()),
            alternate_transcript,
            gen,
        )))
        .await
    };

    match retried {
        Ok(retried)
            if !retried.is_empty()
                && (!cleanup_output_is_unusable_against_candidates(
                    intensity,
                    expanded,
                    alternate_transcript,
                    &retried,
                ) || cleanup_output_is_unusable(intensity, raw, raw)) =>
        {
            log::debug!(
                "pipeline: cleanup refusal retry succeeded provider={provider_id} model={model}"
            );
            Some(retried)
        }
        Ok(_) => {
            log::warn!(
                "pipeline: cleanup refusal retry still unusable, falling back to pre-cleanup text provider={provider_id} model={model}"
            );
            None
        }
        Err(e) => {
            log::warn!(
                "pipeline: cleanup refusal retry failed, falling back to pre-cleanup text provider={provider_id} model={model} error={}",
                trim_err(&e.to_string())
            );
            None
        }
    }
}

struct CleanupSuccess {
    fallback: bool,
    cleaned: String,
    provider_id: String,
    model: String,
    key: String,
}

#[allow(clippy::too_many_arguments)]
async fn run_cleanup_provider_chain(
    expanded: &str,
    alternate_transcript: Option<&str>,
    cfg: &store::PipelineConfig,
    profile: &str,
    extra_rules: &str,
    evidence: &str,
    app_context: Option<&str>,
    app: Option<&AppHandle>,
    gen: u64,
    telemetry: Option<&PipelineTelemetry>,
) -> (Option<CleanupSuccess>, Option<anyhow::Error>, bool) {
    let mut last_cleanup_err: Option<anyhow::Error> = None;
    let mut saw_soft_timeout = false;
    let mut offline = crate::system::connectivity::recently_confirmed_offline();
    let (cloud_timeout_secs, cloud_attempts) =
        cloud_attempt_budget(&cfg.cleanup_intensity, expanded, alternate_transcript);
    let cloud_timeout_secs = cloud_timeout_secs + crate::api::client::extra_seconds_for_slow_link();
    for (provider_index, (provider_id, model)) in runtime_model_chain(app, cfg, "cleanup")
        .into_iter()
        .enumerate()
    {
        let skipped = |category| {
            if let Some(telemetry) = telemetry {
                telemetry.provider_skipped(Stage::Cleanup, &provider_id, &model, category);
            }
        };
        if !candidate_available_offline(&provider_id, offline) {
            skipped(FailureCategory::Network);
            continue;
        }
        if !crate::api::cleanup::chain_entry_supports_cleanup(
            &cfg.custom_providers,
            &provider_id,
            &model,
        ) {
            log::warn!(
                "pipeline: skipping cleanup model that cannot satisfy reasoning policy provider={} model={}",
                provider_id,
                model
            );
            skipped(FailureCategory::RequestRejected);
            continue;
        }
        let is_local = provider_id == store::LOCAL;
        let is_apple = provider_id == store::APPLE_INTELLIGENCE;
        if !cfg.provider_has_auth(&provider_id) && !is_local && !is_apple {
            skipped(FailureCategory::NotConfigured);
            continue;
        }
        let key = cfg.key_for_request(&provider_id);
        if let Some(telemetry) = telemetry {
            telemetry.archive(|draft| draft.secret(&key));
        }
        let attempts = if is_local || is_apple {
            1
        } else {
            cloud_attempts
        };
        for attempt in 1..=attempts {
            if attempt > 1 {
                if let Some(telemetry) = telemetry {
                    telemetry.retry(attempt, "timeout");
                }
            }
            if let Some(telemetry) = telemetry {
                telemetry.attempt(Stage::Cleanup, &provider_id);
            }
            let custom_template = cfg.cleanup_override(profile);
            let started = std::time::Instant::now();
            let outcome = if is_local {
                crate::api::cleanup_capture::attempt(&provider_id, &model, "cleanup", run_local_cleanup_request(
                    app,
                    &model,
                    expanded,
                    profile,
                    &cfg.cleanup_intensity,
                    extra_rules,
                    evidence,
                    app_context,
                    custom_template.as_deref(),
                    alternate_transcript,
                ))
                .await
            } else {
                let Some(cp) = crate::api::Target::resolve(&provider_id, &cfg.custom_providers)
                else {
                    continue;
                };
                match tokio::time::timeout(
                    std::time::Duration::from_secs(if is_apple {
                        crate::api::apple_intelligence::TIMEOUT_SECS + 1
                    } else {
                        cloud_timeout_secs
                    }),
                    crate::api::usage::scope(telemetry.map(|t| t.usage_collector()), "cleanup", &provider_id, &model, crate::api::cleanup_capture::attempt(&provider_id, &model, "cleanup", cleanup::cleanup_with_alternate_and_evidence(
                        expanded,
                        cp,
                        &key,
                        &model,
                        profile,
                        &cfg.cleanup_intensity,
                        extra_rules,
                        evidence,
                        app_context,
                        custom_template.as_deref(),
                        alternate_transcript,
                        gen,
                    ))),
                )
                .await
                {
                    Ok(result) => result,
                    Err(_) => Err(cleanup_soft_timeout_error(&provider_id, &model, cloud_timeout_secs)),
                }
            };
            crate::model_performance::record(
                "cleanup",
                &provider_id,
                &model,
                started.elapsed().as_secs_f64() * 1000.0 * 100.0
                    / expanded.chars().count().max(1) as f64,
                outcome.as_ref().is_ok_and(|text| !text.trim().is_empty()),
            );
            if outcome.is_ok()
                && !is_local
                && !is_apple
                && !crate::api::custom::is_custom_id(&provider_id)
            {
                crate::system::connectivity::note_online();
            }
            match outcome {
                Ok(cleaned) if !cleaned.is_empty() => {
                    if let Some(telemetry) = telemetry {
                        telemetry.answered(Stage::Cleanup, &provider_id);
                    }
                    log::debug!(
                        "pipeline: cleanup provider success gen={} provider={} model={} attempt={} cleaned_chars={}",
                        gen,
                        provider_id,
                        model,
                        attempt,
                        cleaned.chars().count()
                    );
                    return (
                        Some(CleanupSuccess {
                            fallback: provider_index > 0,
                            cleaned,
                            provider_id,
                            model,
                            key,
                        }),
                        None,
                        false,
                    );
                }
                Ok(_) => {
                    if let Some(telemetry) = telemetry {
                        telemetry.provider_unusable(
                            Stage::Cleanup,
                            &provider_id,
                            &model,
                            FailureCategory::EmptyResponse,
                        );
                    }
                    last_cleanup_err = None;
                    break;
                }
                Err(e) => {
                    if let Some(telemetry) = telemetry {
                        telemetry.provider_failed(Stage::Cleanup, &provider_id, &model, &e);
                    }
                    let retryable =
                        crate::api::is_retryable_provider_error(&e) || is_cleanup_soft_timeout(&e);
                    log::warn!(
                        "pipeline: cleanup provider failed gen={} provider={} model={} attempt={}/{} retryable={} error={}",
                        gen,
                        provider_id,
                        model,
                        attempt,
                        attempts,
                        retryable,
                        trim_err(&e.to_string())
                    );
                    if !is_local
                        && !is_apple
                        && !offline
                        && (crate::api::is_connectivity_error(&e) || is_cleanup_soft_timeout(&e))
                    {
                        if let Some(app) = app {
                            offline = super::stages_transcription::confirm_offline(app).await;
                        }
                    }
                    let should_retry =
                        !offline && is_cleanup_soft_timeout(&e) && attempt < attempts;
                    saw_soft_timeout |= is_cleanup_soft_timeout(&e);
                    last_cleanup_err = Some(e);
                    if should_retry {
                        continue;
                    }
                    break;
                }
            }
        }
    }

    (None, last_cleanup_err, saw_soft_timeout)
}

#[allow(clippy::too_many_arguments)]
/// The error is the message the user has already been shown.
pub(super) async fn run_cleanup_and_snippets(
    app: &AppHandle,
    raw: &str,
    alternate: Option<&TranscriptCandidate>,
    cfg: &store::PipelineConfig,
    profile: &str,
    app_context: Option<&str>,
    context_id: i64,
    protected_instruction: Option<&str>,
    gen: u64,
    telemetry: &PipelineTelemetry,
) -> Result<(String, Vec<db::DictionaryEntry>, String, String, String, i64), String> {
    let db_handle = app.state::<DbHandle>();
    match crate::api::cleanup_capture::scope(telemetry.cleanup_calls(), run_cleanup_and_snippets_for_db(
        db_handle.inner(),
        raw,
        alternate,
        cfg,
        profile,
        app_context,
        context_id,
        protected_instruction,
        Some(app),
        gen,
        Some(telemetry),
    ))
    .await
    {
        Ok(result) => Ok(result),
        Err(e) => {
            let user_msg = format!("Cleanup failed: {}", crate::api::user_facing_error(&e));
            log::error!(
                "pipeline: cleanup failed gen={} error={}",
                gen,
                trim_err(&e.to_string())
            );
            if crate::api::is_retryable_provider_error(&e) {
                emit_provider_recheck(app);
            }
            show_error_pill(app, &user_msg).await;
            Err(user_msg)
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_cleanup_and_snippets_for_db(
    db_handle: &DbHandle,
    raw: &str,
    alternate: Option<&TranscriptCandidate>,
    cfg: &store::PipelineConfig,
    profile: &str,
    app_context: Option<&str>,
    context_id: i64,
    protected_instruction: Option<&str>,
    app: Option<&AppHandle>,
    gen: u64,
    telemetry: Option<&PipelineTelemetry>,
) -> anyhow::Result<(String, Vec<db::DictionaryEntry>, String, String, String, i64)> {
    let mut db_snippets =
        db::query_effective_snippets_for_context(db_handle, context_id).unwrap_or_default();
    let initial_snippet_uses: i64 = db_snippets.iter().map(|snippet| snippet.use_count).sum();
    let dict_entries =
        db::query_effective_dictionary_for_context(db_handle, context_id).unwrap_or_default();
    log::debug!(
        "pipeline: cleanup inputs gen={} snippets={} dict_entries={}",
        gen,
        db_snippets.len(),
        dict_entries.len()
    );

    let snippet_instructions = snippets::collect_snippet_instructions_from(raw, &db_snippets);
    log::debug!(
        "pipeline: cleanup stage start gen={} raw_chars={} snippet_override_lines={} cleanup_enabled={}",
        gen,
        raw.chars().count(),
        snippet_instructions
            .lines()
            .filter(|l| !l.trim().is_empty())
            .count(),
        cfg.cleanup_enabled
    );
    if crate::system::logger::is_verbose() && !snippet_instructions.is_empty() {
        log::debug!(
            "pipeline: cleanup snippet_instructions_meta lines={} chars={} fingerprint={}",
            snippet_instructions
                .lines()
                .filter(|line| !line.trim().is_empty())
                .count(),
            snippet_instructions.chars().count(),
            snippet_instructions_fingerprint(&snippet_instructions)
        );
    }

    let pure_expansion = if cfg.cleanup_intensity == "rules" || snippet_instructions.is_empty() {
        snippets::try_pure_snippet_expand_from(raw, &db_snippets, db_handle)
    } else {
        None
    };
    let rules_active = cfg.cleanup_enabled && cfg.cleanup_intensity != "none"
        && super::text_rules::explicit_english(&cfg.transcription_language);
    let commands_active = rules_active && cfg.voice_commands_enabled;
    let basic_active = rules_active && effective_intensity(cfg) == "rules";
    let terms = dictionary::protected_spellings(&dict_entries);
    let expanded = pure_expansion.clone().unwrap_or_else(|| {
        if basic_active || commands_active {
            snippets::expand_snippets_with_spoken_transform(raw, &mut db_snippets, db_handle, true, |spoken, prefix| {
                super::text_rules::process_after(spoken, basic_active, commands_active, &terms, prefix)
            })
        } else {
            snippets::expand_snippets_from(raw, &mut db_snippets, db_handle)
        }
    });
    let snippet_expansions = if pure_expansion.is_some() { 1 } else {
        db_snippets.iter().map(|snippet| snippet.use_count).sum::<i64>() - initial_snippet_uses
    };
    if let (true, Some(telemetry)) = (basic_active, telemetry) {
        telemetry.cleanup_ran();
    }
    if cfg.cleanup_intensity == "rules" || (commands_active && expanded.trim().is_empty()) {
        return Ok((expanded, dict_entries, String::new(), String::new(), String::new(), snippet_expansions));
    }
    log::debug!(
        "pipeline: snippets expanded pure_fast_path={} expanded_chars={}",
        pure_expansion.is_some(),
        expanded.chars().count()
    );

    let mut dictionary_evidence = dictionary::build_relevant_dictionary_prompt_from_sources(
        &dict_entries,
        raw,
        alternate.map(|candidate| candidate.text.as_str()),
    );
    let skill_parts = (cfg.cleanup_enabled
        && pure_expansion.is_none()
        && cfg.cleanup_intensity != "none")
        .then(|| {
            cfg.t3_skill_catalog
                .as_ref()
                .and_then(|catalog| catalog.prompt_parts())
        })
        .flatten();
    log::debug!(
        "pipeline: t3 skill evidence catalog={} cleanup_enabled={} attached={}",
        cfg.t3_skill_catalog.is_some(),
        cfg.cleanup_enabled && cfg.cleanup_intensity != "none",
        skill_parts.is_some()
    );
    if cfg.t3_skill_catalog.is_some() {
        log::info!(
            "pipeline: t3 skill handoff cleanup_enabled={} attached={}",
            cfg.cleanup_enabled && cfg.cleanup_intensity != "none",
            skill_parts.is_some()
        );
    }
    if let Some((_, evidence)) = &skill_parts {
        if !dictionary_evidence.is_empty() {
            dictionary_evidence.push_str("\n\n");
        }
        dictionary_evidence.push_str(evidence);
    }
    let alternate_has_snippet = commands_active
        && alternate.is_some_and(|candidate| snippets::has_snippet_trigger(&candidate.text, &db_snippets));
    let processed_alternate = if commands_active {
        alternate.map(|candidate| {
            let mut candidate = candidate.clone();
            candidate.text = snippets::transform_alternate_with_primary_snippets(
                raw, &candidate.text, &db_snippets,
                |spoken, prefix| super::text_rules::process_after(spoken, false, true, &terms, prefix),
            );
            candidate
        })
    } else { None };
    let alternate = processed_alternate.as_ref().or(alternate);
    let context_custom_instructions = db::query_effective_context_instructions(db_handle, context_id).unwrap_or_default();
    let command_instruction = if commands_active && pure_expansion.is_none() {
        let protected_payload = protected_instruction.is_some()
            || snippets::has_snippet_trigger(raw, &db_snippets)
            || alternate_has_snippet
            || super::text_rules::has_protected_spans(&expanded, &terms)
            || alternate.is_some_and(|candidate| super::text_rules::has_protected_spans(&candidate.text, &terms));
        if protected_payload {
            super::text_rules::MODEL_COMMAND_PRESERVATION_INSTRUCTION
        } else {
            super::text_rules::MODEL_COMMAND_RECOVERY_INSTRUCTION
        }
    } else { "" };
    let user_overrides = [
        snippet_instructions.as_str(),
        context_custom_instructions.as_deref().unwrap_or(""),
        protected_instruction.unwrap_or(""),
        skill_parts
            .as_ref()
            .map(|parts| parts.0.as_str())
            .unwrap_or(""),
        command_instruction,
    ]
    .iter()
    .filter(|s| !s.is_empty())
    .copied()
    .collect::<Vec<_>>()
    .join("\n\n");
    let has_user_overrides = !user_overrides.trim().is_empty();
    log::debug!(
        "pipeline: cleanup prompt inputs overrides_chars={} evidence_chars={} override_lines={} evidence_lines={}",
        user_overrides.chars().count(),
        dictionary_evidence.chars().count(),
        user_overrides.lines().filter(|l| !l.trim().is_empty()).count(),
        dictionary_evidence.lines().filter(|l| !l.trim().is_empty()).count()
    );

    if let Some(telemetry) = telemetry {
        // Everything needed to rebuild this prompt with a different template.
        telemetry.archive(|draft| draft.set("prompt_inputs", serde_json::json!({
            "text": expanded,
            "alternate": alternate.map(|candidate| candidate.text.as_str()),
            "profile": profile,
            "intensity": cfg.cleanup_intensity,
            "instructions": user_overrides,
            "evidence": dictionary_evidence,
            "custom_template": cfg.cleanup_override(profile),
        })));
    }

    let mut used_cache_key = String::new();
    let mut used_cache_result_hash = String::new();
    let mut cleanup_api_used = String::new();
    let needs_transcript_fusion = cfg.cleanup_intensity == "none" && alternate.is_some();
    let final_text = if should_run_cleanup_llm(
        cfg.cleanup_enabled,
        has_cleanup_key_in_chain(cfg),
        pure_expansion.is_none() || has_user_overrides,
        &cfg.cleanup_intensity,
        profile,
        needs_transcript_fusion,
    ) {
        let mut prompt_context = user_overrides.clone();
        if !dictionary_evidence.trim().is_empty() {
            if !prompt_context.is_empty() {
                prompt_context.push_str("\n\n");
            }
            prompt_context.push_str(&dictionary_evidence);
        }
        let context_fingerprint = cleanup_context_fingerprint(cfg, &prompt_context, app_context);
        let cache_context = db::cleanup_cache_context_identity(db_handle, context_id)
            .ok()
            .flatten();
        let cache_plan = cleanup_cache_plan_for_context(
            &expanded,
            profile,
            &cfg.cleanup_intensity,
            &snippet_instructions,
            alternate.map(|candidate| candidate.text.as_str()),
            Some(context_fingerprint),
            cache_context.as_deref(),
        );
        let cache_key = if protected_instruction.is_some() || !cfg.cleanup_cache_enabled || cache_context.is_none() {
            String::new()
        } else {
            cache_plan.key.clone()
        };
        if protected_instruction.is_none() && !cache_key.is_empty() {
            used_cache_key = cache_key.clone();
            if let Some((overridden, result_hash)) = cleanup_cache_hit_text(
                db_handle,
                &cache_key,
                &cfg.cleanup_intensity,
                &snippet_instructions,
                &expanded,
                alternate.map(|candidate| candidate.text.as_str()),
            ) {
                record_lookup(true);
                if let Some(telemetry) = telemetry {
                    telemetry.cleanup_cached();
                }
                return Ok((overridden, dict_entries, cache_key, result_hash, String::new(), snippet_expansions));
            }
            record_lookup(false);
        }
        log::debug!(
            "pipeline: cleanup cache {} key_len={}",
            if cache_plan.allow_cache {
                "miss"
            } else {
                "bypass"
            },
            cache_key.len()
        );
        let provider_started = std::time::Instant::now();
        if let Some(telemetry) = telemetry {
            telemetry.cleanup_ran();
        }
        let (cleanup_res, last_cleanup_err, saw_soft_timeout) = run_cleanup_provider_chain(
            &expanded,
            alternate.map(|candidate| candidate.text.as_str()),
            cfg,
            profile,
            &user_overrides,
            &dictionary_evidence,
            app_context,
            app,
            gen,
            telemetry,
        )
        .await;
        let provider_succeeded = cleanup_res.is_some();
        let used_fallback = cleanup_res.as_ref().is_some_and(|success| success.fallback);
        if let Some(success) = cleanup_res.as_ref() {
            cleanup_api_used = format!("{}/{}", success.provider_id, success.model);
        }
        let guarded = match cleanup_res {
            Some(success) => {
                guard_cleanup_refusal(
                    success.cleaned,
                    raw,
                    &expanded,
                    &success.provider_id,
                    &cfg.custom_providers,
                    &success.model,
                    &success.key,
                    profile,
                    &cfg.cleanup_intensity,
                    &user_overrides,
                    &dictionary_evidence,
                    app_context,
                    app,
                    alternate.map(|candidate| candidate.text.as_str()),
                    gen,
                    telemetry,
                )
                .await
            }
            None => None,
        };

        let guarded = guarded.filter(|cleaned| {
            let rejection = cfg.t3_skill_catalog
                .as_ref()
                .and_then(|catalog| catalog.output_rejection(&expanded, cleaned));
            let valid = rejection.is_none();
            if cfg.t3_skill_catalog.is_some() {
                log::info!("pipeline: t3 skill validation gen={} accepted={} output_changed={} rejection={:?}",
                    gen, valid, cleaned != &expanded, rejection);
            }
            valid
        });
        record_provider_duration(provider_started.elapsed());
        if guarded.is_some() && used_fallback {
            if let Some(telemetry) = telemetry { telemetry.fallback("cleanup"); }
        }
        if guarded.is_none() {
            if let Some(telemetry) = telemetry {
                if let Some((provider, model)) = cleanup_api_used.split_once('/') {
                    telemetry.provider_unusable(
                        Stage::Cleanup,
                        provider,
                        model,
                        FailureCategory::OutputRejected,
                    );
                }
                telemetry.cleanup_unavailable();
            }
        }
        if guarded.is_none() {
            if let Some(app) = app {
                cleanup_failure_notice(
                    crate::is_dev_session(),
                    || {
                        app.emit(
                            "verenu:model-notice",
                            "Cleanup was unavailable. Your transcript was preserved.",
                        )
                        .ok();
                    },
                    || crate::system::notify::notify_cleanup_failed(app),
                );
            }
        }
        match guarded {
            Some(cleaned) => {
                if cleanup_api_used.starts_with("local/")
                    && !cfg.cleanup_default_model.starts_with("local/")
                {
                    if let Some(app) = app {
                        app.emit(
                            "verenu:model-notice",
                            "Used local cleanup because cloud cleanup was unavailable.",
                        )
                        .ok();
                    }
                }
                let use_default_style =
                    cfg.cleanup_intensity != "none" && !cfg.has_style_instructions(profile);
                let cleaned = if !use_default_style {
                    cleaned
                } else {
                    crate::system::text::strip_unspoken_em_dashes(&expanded, &cleaned)
                };
                let cleaned = if use_default_style {
                    crate::system::text::strip_filler_hesitations(&cleaned)
                } else {
                    cleaned
                };
                let cleaned = if !use_default_style {
                    cleaned
                } else {
                    ensure_terminal_punctuation(&cleaned, profile, &cfg.cleanup_intensity)
                };
                let cleaned = cfg.t3_skill_catalog.as_ref().map_or_else(
                    || cleaned.clone(),
                    |catalog| catalog.normalize_mentions(&cleaned),
                );
                let overridden =
                    snippets::apply_cleanup_instruction_overrides(&cleaned, &snippet_instructions);
                if !cache_key.is_empty() {
                    used_cache_result_hash = db::cleanup_cache_result_hash(&cleaned);
                    let expires = sqlite_utc_plus(db::CLEANUP_CACHE_IDLE_DAYS);
                    match db::cleanup_cache_insert_if(
                        db_handle,
                        &cache_key,
                        &cleaned,
                        &expires,
                        cache_plan.has_snippets,
                        || {
                            app.map_or(cfg.cleanup_cache_enabled, |app| {
                                store::settings_handle(app).is_ok_and(|settings| {
                                    settings
                                        .get(store::CLEANUP_CACHE_ENABLED)
                                        .and_then(|value| value.as_bool())
                                        .unwrap_or(true)
                                })
                            })
                        },
                    ) {
                        Ok(_) => {
                            log::debug!("pipeline: cleanup cache insert ok expires_at={expires}")
                        }
                        Err(err) => log::warn!("pipeline: cleanup cache insert failed: {err}"),
                    }
                }
                overridden
            }
            None if !provider_succeeded && saw_soft_timeout => {
                log::warn!("pipeline: cleanup stalled twice, delivering pre-cleanup transcription");
                cleanup_api_used.clear();
                let text =
                    snippets::apply_cleanup_instruction_overrides(&expanded, &snippet_instructions);
                if cfg.cleanup_enabled && cfg.cleanup_intensity != "none" {
                    crate::system::text::strip_filler_hesitations(&text)
                } else {
                    text
                }
            }
            None if !provider_succeeded && last_cleanup_err.is_some() => {
                cleanup_api_used.clear();
                snippets::apply_cleanup_instruction_overrides(&expanded, &snippet_instructions)
            }
            None => {
                cleanup_api_used.clear();
                let text =
                    snippets::apply_cleanup_instruction_overrides(&expanded, &snippet_instructions);
                if cfg.cleanup_enabled && cfg.cleanup_intensity != "none" {
                    crate::system::text::strip_filler_hesitations(&text)
                } else {
                    text
                }
            }
        }
    } else {
        let text = snippets::apply_cleanup_instruction_overrides(&expanded, &snippet_instructions);
        if cfg.cleanup_enabled && cfg.cleanup_intensity != "none" {
            crate::system::text::strip_filler_hesitations(&text)
        } else {
            text
        }
    };

    Ok((final_text, dict_entries, used_cache_key, used_cache_result_hash, cleanup_api_used, snippet_expansions))
}
