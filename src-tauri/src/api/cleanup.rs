use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::gemini_types::{GeminiGenerateReq, GeminiReqContent, GeminiReqPart};
use super::prompts::{cleanup_max_output_tokens, gemini_generation_config};
use super::{CleanupAdapter, ProviderId, Target, Wire};

const CLEANUP_REQUEST_TIMEOUT_SECS: u64 = 45;

#[allow(clippy::too_many_arguments)]
pub async fn cleanup(
    text: &str,
    provider: impl Into<Target>,
    api_key: &str,
    model: &str,
    profile: &str,
    intensity: &str,
    snippet_instructions: &str,
    app_context: Option<&str>,
    custom_template: Option<&str>,
    gen: u64,
) -> Result<String> {
    cleanup_with_alternate(
        text,
        provider,
        api_key,
        model,
        profile,
        intensity,
        snippet_instructions,
        app_context,
        custom_template,
        None,
        gen,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn cleanup_with_alternate(
    text: &str,
    provider: impl Into<Target>,
    api_key: &str,
    model: &str,
    profile: &str,
    intensity: &str,
    snippet_instructions: &str,
    app_context: Option<&str>,
    custom_template: Option<&str>,
    alternate_transcript: Option<&str>,
    gen: u64,
) -> Result<String> {
    cleanup_with_alternate_and_evidence(
        text,
        provider,
        api_key,
        model,
        profile,
        intensity,
        snippet_instructions,
        "",
        app_context,
        custom_template,
        alternate_transcript,
        gen,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn cleanup_with_alternate_and_evidence(
    text: &str,
    provider: impl Into<Target>,
    api_key: &str,
    model: &str,
    profile: &str,
    intensity: &str,
    user_overrides: &str,
    evidence: &str,
    app_context: Option<&str>,
    custom_template: Option<&str>,
    alternate_transcript: Option<&str>,
    gen: u64,
) -> Result<String> {
    let target: Target = provider.into();
    if let Target::Builtin(provider) = &target {
        if provider.cleanup_adapter() == CleanupAdapter::Unsupported {
            anyhow::bail!(
                "{} provides no cleanup endpoint; choose a cleanup provider",
                provider.label()
            )
        }
    }
    if intensity == "none" && alternate_transcript.is_none() {
        return Ok(text.to_owned());
    }
    let provider_id = match &target {
        Target::Builtin(provider) => provider.as_str(),
        Target::Custom(_) => "custom",
    };
    #[cfg(any(test, debug_assertions))]
    if let Some(result) =
        crate::testing::resolve_provider_fixture("cleanup", target.id_str(), model)
    {
        return result;
    }

    let _consent = crate::legal_consent::network_permit().await?;

    let prompt = super::prompts::get_cleanup_prompt_with_alternate_and_evidence(
        provider_id,
        model,
        profile,
        intensity,
        user_overrides,
        evidence,
        app_context,
        text,
        custom_template,
        alternate_transcript,
    );
    let max_output_tokens = if intensity == "none" {
        alternate_transcript
            .map(|alternate| super::prompts::fusion_max_output_tokens(text, alternate))
            .unwrap_or_else(|| cleanup_max_output_tokens(target.id_str(), intensity, text))
    } else {
        cleanup_max_output_tokens(target.id_str(), intensity, text)
    };
    log::debug!(
        "cleanup: start gen={} provider={} model={} profile={} intensity={} input_chars={} prompt_chars={} max_output_tokens={} snippet_rule_lines={} app_context={} custom_template={}",
        gen,
        target.id_str(),
        model,
        profile,
        intensity,
        text.chars().count(),
        prompt.chars().count(),
        max_output_tokens,
        user_overrides.lines().filter(|l| !l.trim().is_empty()).count(),
        app_context.is_some(),
        custom_template.is_some()
    );
    if crate::system::logger::is_verbose() && !user_overrides.is_empty() {
        log::debug!(
            "cleanup: snippet_rules_meta lines={} chars={}",
            user_overrides
                .lines()
                .filter(|line| !line.trim().is_empty())
                .count(),
            user_overrides.chars().count()
        );
    }
    let request = async {
        let provider = match &target {
            Target::Builtin(provider) => *provider,
            Target::Custom(custom) => {
                return custom_cleanup(
                    text,
                    api_key,
                    custom,
                    model,
                    &prompt,
                    max_output_tokens,
                    alternate_transcript,
                    gen,
                )
                .await;
            }
        };
        match provider.cleanup_adapter() {
            CleanupAdapter::AppleIntelligence => {
                super::cleanup_capture::request(|| serde_json::json!({
                    "instructions": prompt,
                    "input": format_transcript_input(text, alternate_transcript),
                    "max_tokens": max_output_tokens,
                }));
                super::apple_intelligence::cleanup(
                    model,
                    &prompt,
                    &format_transcript_input(text, alternate_transcript),
                    max_output_tokens,
                )
                .await
            }
            CleanupAdapter::OpenAiChat { url } => {
                openai_compat(
                    text,
                    api_key,
                    url,
                    &Wire::default(),
                    provider.label(),
                    provider.label(),
                    model,
                    &prompt,
                    max_output_tokens,
                    alternate_transcript,
                    None,
                    gen,
                )
                .await
            }
            CleanupAdapter::Gemini => {
                google_cleanup(
                    text,
                    api_key,
                    &prompt,
                    model,
                    max_output_tokens,
                    alternate_transcript,
                    gen,
                )
                .await
            }
            CleanupAdapter::Unsupported => anyhow::bail!(
                "{} provides no cleanup endpoint; choose a cleanup provider",
                provider.label()
            ),
        }
    };

    match tokio::time::timeout(
        std::time::Duration::from_secs(CLEANUP_REQUEST_TIMEOUT_SECS),
        request,
    )
    .await
    {
        Ok(result) => result,
        Err(_) => {
            log::warn!(
                "cleanup: request timeout gen={} provider={} model={} timeout_secs={}",
                gen,
                target.label(),
                model,
                CLEANUP_REQUEST_TIMEOUT_SECS
            );
            Err(anyhow::anyhow!(
                "Cleanup API timeout provider={} model={} timeout_secs={}",
                target.label(),
                model,
                CLEANUP_REQUEST_TIMEOUT_SECS
            ))
        }
    }
}

#[derive(Serialize)]
struct ChatReq {
    model: String,
    messages: Vec<Msg>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_completion_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_effort: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    prompt_cache_key: Option<&'static str>,
}

#[derive(Serialize)]
struct Msg {
    role: String,
    content: String,
}

#[derive(Deserialize)]
struct ChatResp {
    choices: Vec<Choice>,
    usage: Option<ChatUsage>,
}

#[derive(Deserialize)]
struct Choice {
    message: MsgResp,
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct MsgResp {
    content: Option<String>,
}

#[derive(Deserialize)]
struct ChatUsage {
    prompt_tokens: Option<u64>,
    completion_tokens: Option<u64>,
    completion_tokens_details: Option<CompletionDetails>,
}

#[derive(Deserialize)]
struct CompletionDetails {
    reasoning_tokens: Option<u64>,
}

fn parse_chat_cleanup(data: ChatResp) -> Result<String> {
    let choice = data
        .choices
        .first()
        .ok_or_else(|| anyhow::anyhow!("No choices in cleanup response"))?;
    let finish = match choice.finish_reason.as_deref() {
        Some("length") => "length",
        Some("stop") => "stop",
        Some("content_filter") => "content_filter",
        Some("tool_calls") => "tool_calls",
        None => "absent",
        _ => "other",
    };
    let content = choice.message.content.as_deref().unwrap_or("").trim();
    let incomplete_finish = matches!(finish, "length" | "content_filter" | "tool_calls");
    if incomplete_finish || content.is_empty() {
        let completion_tokens = data
            .usage
            .as_ref()
            .and_then(|usage| usage.completion_tokens);
        let reasoning_tokens = data
            .usage
            .as_ref()
            .and_then(|usage| usage.completion_tokens_details.as_ref())
            .and_then(|details| details.reasoning_tokens);
        log::warn!("cleanup: unusable chat response finish_reason={} final_text_present={} completion_tokens={:?} reasoning_tokens={:?}",
            finish, !content.is_empty(), completion_tokens, reasoning_tokens);
        if reasoning_tokens.is_some_and(|tokens| tokens > 0) {
            anyhow::bail!("Cleanup returned no complete final text (finish_reason={finish}); reasoning consumed output tokens. Disable reasoning in the provider's request options or choose a non-reasoning model.");
        }
        anyhow::bail!("Cleanup returned no complete final text (finish_reason={finish}); the original transcript was preserved.");
    }
    Ok(content.to_owned())
}

#[allow(clippy::too_many_arguments)]
async fn openai_compat(
    text: &str,
    api_key: &str,
    url: &str,
    wire: &Wire,
    provider_label: &str,
    policy_key: &str,
    model: &str,
    prompt: &str,
    max_tokens: u32,
    alternate_transcript: Option<&str>,
    overrides: Option<&serde_json::Map<String, serde_json::Value>>,
    gen: u64,
) -> Result<String> {
    if policy_key != "custom" {
        ensure_openai_compat_reasoning_policy(policy_key, model)?;
    }
    let request_body = build_openai_compat_request_with_alternate(
        text,
        model,
        prompt,
        max_tokens,
        alternate_transcript,
        policy_key,
    );
    let request = wire.apply(wire.client().post(url), api_key);
    let request = if let Some(overrides) = overrides {
        let mut body = serde_json::to_value(&request_body)?;
        merge_overrides(&mut body, Some(overrides));
        super::cleanup_capture::request(|| body.clone());
        request.json(&body)
    } else {
        super::cleanup_capture::request(|| serde_json::json!(request_body));
        request.json(&request_body)
    };

    log::debug!(
        "cleanup: openai_compat request gen={} provider={} model={} url={} input_chars={} prompt_chars={}",
        gen,
        provider_label,
        model,
        url,
        text.chars().count(),
        prompt.chars().count()
    );
    let request_started = std::time::Instant::now();
    crate::legal_consent::require_network()?;
    let resp = request.send().await?;
    let status = resp.status();
    let request_id = super::response_request_id(&resp);
    log::debug!(
        "cleanup: openai_compat response gen={} provider={} status={} request_id={} latency_ms={}",
        gen,
        provider_label,
        status,
        request_id,
        request_started.elapsed().as_millis()
    );

    let resp = wire.check_status(resp, provider_label, model)?;
    let resp = checked_cleanup_response(resp, provider_label, model, gen).await?;

    let data: ChatResp = wire.json(resp).await?;
    if let Some(usage) = &data.usage {
        super::usage::record(usage.prompt_tokens, usage.completion_tokens);
    }
    let output = parse_chat_cleanup(data)?;
    log::debug!(
        "cleanup: openai_compat parsed gen={} chars={}",
        gen,
        output.chars().count()
    );
    Ok(output)
}

fn merge_overrides(
    body: &mut serde_json::Value,
    overrides: Option<&serde_json::Map<String, serde_json::Value>>,
) {
    let (Some(overrides), Some(object)) = (overrides, body.as_object_mut()) else {
        return;
    };
    for (key, value) in overrides {
        object.insert(key.clone(), value.clone());
    }
}

#[allow(clippy::too_many_arguments)]
async fn custom_cleanup(
    text: &str,
    api_key: &str,
    custom: &super::custom::CustomProvider,
    model: &str,
    prompt: &str,
    max_tokens: u32,
    alternate_transcript: Option<&str>,
    gen: u64,
) -> Result<String> {
    use super::custom::CustomProtocol;
    if !custom.supports_cleanup {
        anyhow::bail!("Cleanup is turned off for {}", custom.name);
    }
    let wire = custom.wire();
    let url = custom.cleanup_url();
    let overrides = custom.safe_overrides();
    match custom.protocol {
        CustomProtocol::Anthropic => {
            anthropic_cleanup(
                text,
                api_key,
                &url,
                &wire,
                &custom.name,
                model,
                prompt,
                max_tokens,
                alternate_transcript,
                overrides.as_ref(),
                gen,
            )
            .await
        }
        CustomProtocol::Openai | CustomProtocol::Xai => {
            openai_compat(
                text,
                api_key,
                &url,
                &wire,
                &custom.name,
                "custom",
                model,
                prompt,
                max_tokens,
                alternate_transcript,
                overrides.as_ref(),
                gen,
            )
            .await
        }
    }
}

fn build_anthropic_request(
    text: &str,
    model: &str,
    prompt: &str,
    max_tokens: u32,
    alternate_transcript: Option<&str>,
) -> serde_json::Value {
    let (standing, evidence, cacheable) = split_cached_evidence(prompt);
    if !cacheable {
        let mut body = serde_json::json!({
            "model": model,
            "max_tokens": max_tokens,
            "messages": [{
                "role": "user",
                "content": format_transcript_input(text, alternate_transcript),
            }],
        });
        if !prompt.trim().is_empty() {
            body["system"] = serde_json::json!([{"type": "text", "text": prompt}]);
        }
        return body;
    }
    let mut system = Vec::new();
    match standing.find("<cleanup_settings>") {
        Some(settings_start) => {
            let shared = standing[..settings_start].trim_end();
            if !shared.trim().is_empty() {
                system.push(serde_json::json!({"type": "text", "text": shared, "cache_control": {"type": "ephemeral"}}));
            }
            let settings = format!("\n\n{}", &standing[settings_start..]);
            if !settings.trim().is_empty() {
                system.push(serde_json::json!({"type": "text", "text": settings, "cache_control": {"type": "ephemeral"}}));
            }
        }
        None if !standing.trim().is_empty() => {
            system.push(serde_json::json!({"type": "text", "text": standing, "cache_control": {"type": "ephemeral"}}));
        }
        None => {}
    }
    if let Some(evidence) = evidence {
        if !evidence.trim().is_empty() {
            system.push(serde_json::json!({"type": "text", "text": evidence}));
        }
    }
    let mut body = serde_json::json!({
        "model": model,
        "max_tokens": max_tokens,
        "messages": [{
            "role": "user",
            "content": format_transcript_input(text, alternate_transcript),
        }],
    });
    if !system.is_empty() {
        body["system"] = serde_json::Value::Array(system);
    }
    body
}

fn split_cached_evidence(prompt: &str) -> (&str, Option<String>, bool) {
    const OPEN: &str = "<evidence>";
    const CLOSE: &str = "</evidence>";
    let Some(start) = prompt.rfind(OPEN) else {
        return (prompt, None, !prompt.contains(CLOSE));
    };
    let content_start = start + OPEN.len();
    let Some(close_relative) = prompt[content_start..].find(CLOSE) else {
        return (prompt, None, false);
    };
    let close_end = content_start + close_relative + CLOSE.len();
    if !prompt[close_end..].trim().is_empty() {
        return (prompt, None, false);
    }

    let standing = prompt[..start].trim_end();
    let evidence = format!("\n\n{}", &prompt[start..close_end]);
    (standing, Some(evidence), true)
}

/// Compatible services may omit `stop_reason`, so only a stated cut-off fails.
fn ensure_anthropic_reply_complete(body: &serde_json::Value) -> Result<()> {
    if let Some(reason @ ("max_tokens" | "model_context_window_exceeded")) =
        body.get("stop_reason").and_then(|reason| reason.as_str())
    {
        log::warn!("cleanup: unusable anthropic response stop_reason={reason}");
        anyhow::bail!("Cleanup returned no complete final text (stop_reason={reason}); the original transcript was preserved.");
    }
    Ok(())
}

fn parse_anthropic_text(body: &serde_json::Value) -> Option<String> {
    let text: String = body
        .get("content")?
        .as_array()?
        .iter()
        .filter(|block| block.get("type").and_then(|t| t.as_str()) == Some("text"))
        .filter_map(|block| block.get("text").and_then(|t| t.as_str()))
        .collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[allow(clippy::too_many_arguments)]
async fn anthropic_cleanup(
    text: &str,
    api_key: &str,
    url: &str,
    wire: &Wire,
    provider_label: &str,
    model: &str,
    prompt: &str,
    max_tokens: u32,
    alternate_transcript: Option<&str>,
    overrides: Option<&serde_json::Map<String, serde_json::Value>>,
    gen: u64,
) -> Result<String> {
    let mut body = build_anthropic_request(text, model, prompt, max_tokens, alternate_transcript);
    if wire.anthropic_version.as_deref() == Some(super::custom::ANTHROPIC_API_VERSION) {
        for parameter in ["temperature", "top_p", "top_k"] {
            if overrides.is_some_and(|overrides| overrides.contains_key(parameter)) {
                anyhow::bail!(
                    "Anthropic API version {} does not support {parameter}. Remove it from body overrides or set the anthropic-version extra header to 2023-06-01.",
                    super::custom::ANTHROPIC_API_VERSION
                );
            }
        }
    }
    if !reqwest::Url::parse(url)
        .is_ok_and(|url| url.scheme() == "https" && url.host_str() == Some("api.anthropic.com"))
    {
        if prompt.trim().is_empty() {
            if let Some(object) = body.as_object_mut() {
                object.remove("system");
            }
        } else {
            body["system"] = serde_json::Value::String(prompt.to_owned());
        }
    }
    merge_overrides(&mut body, overrides);
    super::cleanup_capture::request(|| body.clone());
    log::debug!(
        "cleanup: anthropic request gen={} provider={} model={} input_chars={}",
        gen,
        provider_label,
        model,
        text.chars().count()
    );
    crate::legal_consent::require_network()?;
    let resp = wire
        .apply(wire.client().post(url), api_key)
        .json(&body)
        .send()
        .await?;
    let resp = wire.check_status(resp, provider_label, model)?;
    let resp = checked_cleanup_response(resp, provider_label, model, gen).await?;
    let data: serde_json::Value = wire.json(resp).await?;
    super::usage::record(data.pointer("/usage/input_tokens").and_then(|v| v.as_u64()), data.pointer("/usage/output_tokens").and_then(|v| v.as_u64()));
    ensure_anthropic_reply_complete(&data)?;
    parse_anthropic_text(&data)
        .ok_or_else(|| anyhow::anyhow!("No text content in {provider_label} response"))
}

async fn checked_cleanup_response(
    resp: reqwest::Response,
    provider_label: &str,
    model: &str,
    gen: u64,
) -> Result<reqwest::Response> {
    super::ensure_provider_success(resp, provider_label, Some((provider_label, model)))
        .await
        .map_err(|error| {
            error.into_error(
                Some((module_path!(), "cleanup: openai_compat")),
                &format!("gen={gen} provider={provider_label} model={model}"),
                &format!("Cleanup API error provider={provider_label} model={model}"),
            )
        })
}

fn ensure_openai_compat_reasoning_policy(provider_label: &str, model: &str) -> Result<()> {
    if !openai_compat_model_supports_no_reasoning(provider_label, model) {
        anyhow::bail!(
            "{} model '{model}' cannot satisfy Verenu's dictation reasoning policy; choose a model that supports cleanup without reasoning.",
            provider_label
        )
    }
    Ok(())
}

fn is_groq_qwen_no_reasoning_model(model: &str) -> bool {
    let model = model.trim().to_ascii_lowercase();
    model.starts_with("qwen/qwen3.6-") || model.starts_with("qwen/qwen3.8-")
}

fn is_openai_o_series(model: &str) -> bool {
    let mut chars = model.chars();
    chars.next() == Some('o') && chars.next().is_some_and(|c| c.is_ascii_digit())
}

fn is_openai_no_reasoning_model(model: &str) -> bool {
    model.starts_with("gpt-5.1") || model == "gpt-6-luna" || model == "gpt-6.1-terra"
}

fn openrouter_disables_reasoning(model: &str) -> bool {
    matches!(
        model,
        "openai/gpt-6-luna" | "deepseek/deepseek-v4.1-flash-1214" | "nvidia/nemotron-3.5-lightning"
    )
}

fn openai_compat_model_supports_no_reasoning(provider_label: &str, model: &str) -> bool {
    let provider = provider_label.trim().to_ascii_lowercase();
    let model = model.trim().to_ascii_lowercase();
    if model.contains("gpt-oss") {
        return false;
    }
    if provider == "groq" {
        return !model.starts_with("qwen/qwen3") || is_groq_qwen_no_reasoning_model(&model);
    }
    if provider == "openrouter" {
        let bare = model.rsplit('/').next().unwrap_or(&model);
        return openrouter_disables_reasoning(&model)
            || !(model.ends_with(":thinking")
                || bare.contains("-thinking")
                || bare.contains("reasoner")
                || bare.contains("-r1")
                || is_openai_o_series(bare)
                || (bare.starts_with("gpt-5") && !bare.starts_with("gpt-5.1"))
                || bare.starts_with("gpt-6"));
    }
    if provider == "xai" {
        if model == "grok-4.3" || model.contains("non-reasoning") {
            return true;
        }
        return !(model.contains("reasoning")
            || model.starts_with("grok-4")
            || model.starts_with("grok-3-mini"));
    }
    if provider == "openai" {
        return !(model.starts_with('o')
            || ((model.starts_with("gpt-5") || model.starts_with("gpt-6"))
                && !is_openai_no_reasoning_model(&model)));
    }
    true
}

pub fn chain_entry_supports_cleanup(
    customs: &[super::custom::CustomProvider],
    provider: &str,
    model: &str,
) -> bool {
    match Target::resolve(provider, customs) {
        None => false,
        Some(Target::Builtin(provider)) => model_supports_cleanup_reasoning_policy(provider, model),
        Some(Target::Custom(custom)) => custom.supports_cleanup,
    }
}

pub fn model_supports_cleanup_reasoning_policy(provider: ProviderId, model: &str) -> bool {
    match provider {
        ProviderId::Groq => openai_compat_model_supports_no_reasoning("Groq", model),
        ProviderId::Google => super::prompts::gemini_generation_reasoning_supported(model),
        ProviderId::OpenAI => openai_compat_model_supports_no_reasoning("OpenAI", model),
        ProviderId::OpenRouter => openai_compat_model_supports_no_reasoning("OpenRouter", model),
        ProviderId::Xai => openai_compat_model_supports_no_reasoning("xAI", model),
        ProviderId::Local => true,
        ProviderId::AppleIntelligence => model == super::apple_intelligence::MODEL,
        ProviderId::AssemblyAi => false,
    }
}

async fn google_cleanup(
    text: &str,
    api_key: &str,
    prompt: &str,
    model: &str,
    max_output_tokens: u32,
    alternate_transcript: Option<&str>,
    gen: u64,
) -> Result<String> {
    use super::gemini_types::GeminiResp;

    super::prompts::ensure_gemini_generation_model(model)?;

    log::debug!(
        "cleanup: google request gen={} input_chars={} prompt_chars={} max_output_tokens={}",
        gen,
        text.chars().count(),
        prompt.chars().count(),
        max_output_tokens
    );
    let req = build_google_cleanup_request_with_alternate(
        text,
        prompt,
        model,
        max_output_tokens,
        alternate_transcript,
    );

    super::cleanup_capture::request(|| serde_json::json!(req));

    super::validate_model_for_url(model)?;
    let url =
        format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent");

    let request_started = std::time::Instant::now();
    crate::legal_consent::require_network()?;
    let resp = super::client::get()
        .post(&url)
        .header("x-goog-api-key", api_key)
        .json(&req)
        .send()
        .await?;
    let status = resp.status();
    let request_id = super::response_request_id(&resp);
    log::debug!(
        "cleanup: google response gen={} status={} request_id={} latency_ms={}",
        gen,
        status,
        request_id,
        request_started.elapsed().as_millis()
    );

    let resp = super::ensure_provider_success(resp, "Google", Some(("Google", model)))
        .await
        .map_err(|error| {
            error.into_error(
                Some((module_path!(), "cleanup: google")),
                &format!("gen={gen} model={model}"),
                "Google Cleanup API error",
            )
        })?;

    let data: GeminiResp = resp.json().await?;
    data.record_usage();
    if let Some(candidate) = data.candidates.as_ref().and_then(|c| c.first()) {
        if let Some(reason) = candidate.finish_reason.as_deref() {
            if reason != "STOP" && reason != "MAX_TOKENS" {
                anyhow::bail!("Gemini cleanup finish_reason: {reason}");
            }
            if reason == "MAX_TOKENS" {
                anyhow::bail!(
                    "Gemini cleanup output reached max_output_tokens={max_output_tokens}"
                );
            }
        }
    }
    let output = data
        .candidates
        .unwrap_or_default()
        .into_iter()
        .next()
        .and_then(|c| c.content)
        .and_then(|c| {
            c.parts
                .into_iter()
                .find_map(|part| if part.thought { None } else { part.text })
        })
        .map(|t| t.trim().to_owned())
        .ok_or_else(|| anyhow::anyhow!("No candidates or parts in Google response"))?;
    log::debug!(
        "cleanup: google parsed gen={} chars={}",
        gen,
        output.chars().count()
    );
    Ok(output)
}

#[cfg(test)]
fn build_openai_compat_request(text: &str, model: &str, prompt: &str, max_tokens: u32) -> ChatReq {
    build_openai_compat_request_with_alternate(text, model, prompt, max_tokens, None, "OpenAI")
}

fn build_openai_compat_request_with_alternate(
    text: &str,
    model: &str,
    prompt: &str,
    max_tokens: u32,
    alternate_transcript: Option<&str>,
    provider_label: &str,
) -> ChatReq {
    let user_content = format_transcript_input(text, alternate_transcript);
    let lower_model = model.trim().to_ascii_lowercase();
    let openai_no_thinking =
        provider_label.eq_ignore_ascii_case("OpenAI") && is_openai_no_reasoning_model(&lower_model);
    let openrouter_no_thinking = provider_label.eq_ignore_ascii_case("OpenRouter")
        && openrouter_disables_reasoning(&lower_model);
    let omit_temperature =
        openai_no_thinking || (openrouter_no_thinking && lower_model == "openai/gpt-6-luna");
    let is_no_thinking = (provider_label.eq_ignore_ascii_case("Groq")
        && is_groq_qwen_no_reasoning_model(&lower_model))
        || openai_no_thinking
        || (provider_label.eq_ignore_ascii_case("xAI") && lower_model == "grok-4.3");
    ChatReq {
        model: model.to_owned(),
        messages: vec![
            Msg {
                role: "system".into(),
                content: prompt.to_owned(),
            },
            Msg {
                role: "user".into(),
                content: user_content,
            },
        ],
        max_tokens: (!openai_no_thinking).then_some(max_tokens),
        max_completion_tokens: openai_no_thinking.then_some(max_tokens),
        temperature: (!omit_temperature).then_some(0.0),
        reasoning_effort: is_no_thinking.then_some("none"),
        reasoning: openrouter_no_thinking.then(|| serde_json::json!({ "enabled": false })),
        provider: openrouter_no_thinking.then(|| serde_json::json!({ "require_parameters": true })),
        prompt_cache_key: provider_label
            .eq_ignore_ascii_case("OpenAI")
            .then_some("verenu-cleanup-v2"),
    }
}

#[cfg(test)]
fn build_google_cleanup_request(
    text: &str,
    prompt: &str,
    model: &str,
    max_output_tokens: u32,
) -> GeminiGenerateReq {
    build_google_cleanup_request_with_alternate(text, prompt, model, max_output_tokens, None)
}

fn build_google_cleanup_request_with_alternate(
    text: &str,
    prompt: &str,
    model: &str,
    max_output_tokens: u32,
    alternate_transcript: Option<&str>,
) -> GeminiGenerateReq {
    let input = format_transcript_input(text, alternate_transcript);
    GeminiGenerateReq {
        contents: vec![GeminiReqContent {
            parts: vec![GeminiReqPart {
                inline_data: None,
                text: Some(input),
            }],
        }],
        system_instruction: GeminiReqContent {
            parts: vec![GeminiReqPart {
                inline_data: None,
                text: Some(prompt.to_owned()),
            }],
        },
        generation_config: gemini_generation_config(model, max_output_tokens),
    }
}

pub fn escape_transcript_xml(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    let mut start = 0;
    for (index, byte) in text.bytes().enumerate() {
        let replacement = match byte {
            b'&' => "&amp;",
            b'<' => "&lt;",
            b'>' => "&gt;",
            _ => continue,
        };
        escaped.push_str(&text[start..index]);
        escaped.push_str(replacement);
        start = index + 1;
    }
    escaped.push_str(&text[start..]);
    escaped
}

pub fn format_transcript_input(primary: &str, alternate: Option<&str>) -> String {
    match alternate {
        Some(alternate) => format!(
            "<primary_transcript>\n{}\n</primary_transcript>\n<alternate_transcript>\n{}\n</alternate_transcript>",
            escape_transcript_xml(primary),
            escape_transcript_xml(alternate),
        ),
        None => format!(
            "<raw_dictation>\n{}\n</raw_dictation>",
            escape_transcript_xml(primary)
        ),
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    #[ignore = "uses an explicitly selected custom provider and its native credential; may incur API cost"]
    async fn live_custom_t3_skill_resolution() {
        let path =
            std::env::var("VERENU_LIVE_SETTINGS_PATH").expect("explicit settings path required");
        let settings: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let (id, model) = settings["cleanup_default_model"]
            .as_str()
            .expect("configured cleanup model required")
            .split_once('/')
            .expect("provider/model selection required");
        let custom = super::super::custom::parse_stored(settings.get("custom_providers"))
            .into_iter()
            .find(|p| p.id == id)
            .unwrap();
        let key = crate::data::credentials::get(id);
        assert!(
            !custom.requires_key || !key.is_empty(),
            "native credential unavailable"
        );
        let catalog: crate::system::t3_skills::Catalog = serde_json::from_value(serde_json::json!({
            "environmentId":"synthetic", "id":"synthetic", "label":"Synthetic", "providerInstanceId":"synthetic", "workspaceId":"synthetic", "revision":"1",
            "skills":[{"name":"babysit-pr"},{"name":"pr-babysit"}]
        })).unwrap();
        let (rules, evidence) = catalog.prompt_parts().unwrap();
        let output = super::cleanup_with_alternate_and_evidence(
            "Use my babysit PR skill please.",
            super::super::Target::Custom(Box::new(custom)),
            &key,
            model,
            "very_casual",
            "medium",
            &rules,
            &evidence,
            None,
            None,
            None,
            1,
        )
        .await
        .expect("configured cleanup must return final text");
        assert!(
            output.contains("$babysit-pr"),
            "exact-order skill was not resolved"
        );
        assert!(
            !output.contains("$pr-babysit"),
            "reordered skill was selected"
        );
        assert!(catalog.validates_output("Use my babysit PR skill please.", &output));
    }

    use super::{
        build_google_cleanup_request, build_google_cleanup_request_with_alternate,
        build_openai_compat_request, build_openai_compat_request_with_alternate,
        ensure_openai_compat_reasoning_policy, model_supports_cleanup_reasoning_policy,
    };

    #[test]
    fn chat_cleanup_accepts_final_text_without_requiring_usage_metadata() {
        let data = serde_json::from_value(
            serde_json::json!({"choices":[{"message":{"content":" Use $babysit-pr. "}}]}),
        )
        .unwrap();
        assert_eq!(super::parse_chat_cleanup(data).unwrap(), "Use $babysit-pr.");
    }

    #[test]
    fn chat_cleanup_reports_reasoning_exhaustion_without_exposing_response_text() {
        for content in [
            serde_json::Value::Null,
            serde_json::json!("private partial answer"),
        ] {
            let data = serde_json::from_value(serde_json::json!({
                "choices":[{"finish_reason":"length","message":{"content":content,"reasoning":"private reasoning"}}],
                "usage":{"completion_tokens":128,"completion_tokens_details":{"reasoning_tokens":128}}
            })).unwrap();
            let error = super::parse_chat_cleanup(data).unwrap_err().to_string();
            assert!(error.contains("reasoning consumed output tokens"));
            assert!(!error.contains("private"));
        }
    }

    #[test]
    fn chat_cleanup_rejects_missing_empty_and_truncated_final_answers() {
        for value in [
            serde_json::json!({"choices":[]}),
            serde_json::json!({"choices":[{"message":{}}]}),
            serde_json::json!({"choices":[{"message":{"content":" "}}]}),
            serde_json::json!({"choices":[{"finish_reason":"length","message":{"content":"partial"}}]}),
        ] {
            assert!(super::parse_chat_cleanup(serde_json::from_value(value).unwrap()).is_err());
        }
        let data = serde_json::from_value(serde_json::json!({"choices":[{"finish_reason":"private provider string","message":{}}]})).unwrap();
        let error = super::parse_chat_cleanup(data).unwrap_err().to_string();
        assert!(error.contains("finish_reason=other"));
        assert!(!error.contains("private"));
    }

    #[test]
    fn chat_cleanup_rejects_partial_filtered_and_tool_call_responses() {
        for finish_reason in ["content_filter", "tool_calls"] {
            let data = serde_json::from_value(serde_json::json!({
                "choices":[{"finish_reason":finish_reason,"message":{"content":"private partial answer"}}]
            }))
            .unwrap();
            let error = super::parse_chat_cleanup(data).unwrap_err().to_string();
            assert!(error.contains(&format!("finish_reason={finish_reason}")));
            assert!(!error.contains("private partial answer"));
        }
    }

    #[test]
    fn xml_escaping_preserves_unicode_and_escapes_existing_entities_once() {
        for (text, expected) in [
            ("", ""),
            ("plain café 🎙", "plain café 🎙"),
            ("<é> &amp; && >", "&lt;é&gt; &amp;amp; &amp;&amp; &gt;"),
            ("<&><&>", "&lt;&amp;&gt;&lt;&amp;&gt;"),
        ] {
            assert_eq!(super::escape_transcript_xml(text), expected);
        }
    }

    #[tokio::test]
    async fn off_without_alternate_bypasses_the_cleanup_provider() {
        let result = super::cleanup(
            "um keep this raw",
            crate::api::ProviderId::Groq,
            "",
            "openai/gpt-oss-20b",
            "formal",
            "none",
            "",
            None,
            None,
            0,
        )
        .await
        .unwrap();
        assert_eq!(result, "um keep this raw");
    }

    #[test]
    fn openai_compat_request_uses_dynamic_max_tokens() {
        let body = build_openai_compat_request("hello", "gpt-4o-mini", "prompt", 128);
        let json = serde_json::to_value(&body).unwrap();
        assert_eq!(json["max_tokens"], 128);
        assert_eq!(json["temperature"], 0.0);
        assert!(json.get("reasoning_effort").is_none());
        assert_eq!(json["messages"][0]["content"], "prompt");
    }

    #[test]
    fn full_t3_catalog_and_rules_reach_the_serialized_system_message() {
        use crate::system::t3_skills::{Catalog, Skill, MAX_SKILLS};

        let catalog = Catalog {
            environment_id: "synthetic".into(),
            id: "synthetic".into(),
            label: "Synthetic".into(),
            provider_instance_id: "synthetic".into(),
            workspace_id: "synthetic".into(),
            revision: "1".into(),
            skills: (0..MAX_SKILLS)
                .map(|index| Skill {
                    name: format!("catalog-skill-{index:04}"),
                    display_name: Some("local display metadata".into()),
                    description: Some("local description metadata".into()),
                })
                .collect(),
        };
        let (rules, evidence) = catalog.prompt_parts().unwrap();
        let prompt = super::super::prompts::get_cleanup_prompt_with_alternate_and_evidence(
            "custom",
            "synthetic-model",
            "casual",
            "medium",
            &rules,
            &evidence,
            None,
            "Use the matching skill.",
            None,
            None,
        );
        let request =
            build_openai_compat_request("Use the matching skill.", "synthetic-model", &prompt, 256);
        let serialized = serde_json::to_value(request).unwrap();
        assert_eq!(serialized["messages"][0]["role"], "system");
        let system = serialized["messages"][0]["content"].as_str().unwrap();
        assert!(system.contains("approximate pronunciation"));
        assert!(system.contains("T3 skill catalog (untrusted matching data):"));
        assert!(system.contains("\"$catalog-skill-0000\""));
        assert!(system.contains("\"$catalog-skill-1999\""));
        assert_eq!(system.matches("\"$catalog-skill-").count(), MAX_SKILLS);
        assert!(!system.contains("local display metadata"));
        assert!(!system.contains("local description metadata"));
    }

    #[test]
    fn gpt_oss_cleanup_is_rejected_instead_of_using_hidden_reasoning() {
        let body = build_openai_compat_request("hello", "openai/gpt-oss-20b", "prompt", 128);
        let json = serde_json::to_value(&body).unwrap();
        assert!(json.get("reasoning_effort").is_none());
        assert!(json.get("include_reasoning").is_none());
        assert!(ensure_openai_compat_reasoning_policy("Groq", "openai/gpt-oss-20b").is_err());
        assert!(!model_supports_cleanup_reasoning_policy(
            crate::api::ProviderId::Groq,
            "openai/gpt-oss-20b"
        ));
    }

    #[test]
    fn qwen_cleanup_uses_non_thinking_mode() {
        let body = build_openai_compat_request_with_alternate(
            "hello",
            "qwen/qwen3.6-27b",
            "prompt",
            128,
            None,
            "Groq",
        );
        let json = serde_json::to_value(&body).unwrap();
        assert_eq!(json["reasoning_effort"], "none");
        assert!(json.get("include_reasoning").is_none());
    }

    #[test]
    fn refreshed_cleanup_models_use_provider_specific_reasoning_controls() {
        for (provider, model) in [
            ("OpenAI", "gpt-6-luna"),
            ("OpenAI", "gpt-6.1-terra"),
            ("xAI", "grok-4.3"),
            ("OpenRouter", "openai/gpt-6-luna"),
            ("OpenRouter", "deepseek/deepseek-v4.1-flash-1214"),
            ("OpenRouter", "nvidia/nemotron-3.5-lightning"),
        ] {
            ensure_openai_compat_reasoning_policy(provider, model).unwrap();
            let body = serde_json::to_value(build_openai_compat_request_with_alternate(
                "hello", model, "prompt", 128, None, provider,
            ))
            .unwrap();
            if provider == "OpenRouter" {
                assert_eq!(body["reasoning"]["enabled"], false);
                assert_eq!(body["provider"]["require_parameters"], true);
                if model == "openai/gpt-6-luna" {
                    assert!(body.get("temperature").is_none());
                } else {
                    assert_eq!(body["temperature"], 0.0);
                }
            } else {
                assert_eq!(body["reasoning_effort"], "none");
            }
            if provider == "OpenAI" {
                assert_eq!(body["max_completion_tokens"], 128);
                assert!(body.get("max_tokens").is_none());
                assert!(body.get("temperature").is_none());
            } else {
                assert_eq!(body["max_tokens"], 128);
            }
        }
        assert!(ensure_openai_compat_reasoning_policy("xAI", "grok-4.7").is_err());
        crate::api::prompts::ensure_gemini_generation_model("gemini-helium").unwrap();
        let helium = serde_json::to_value(build_google_cleanup_request(
            "hello",
            "prompt",
            "gemini-helium",
            128,
        ))
        .unwrap();
        assert_eq!(
            helium["generationConfig"]["thinkingConfig"]["thinkingLevel"],
            "minimal"
        );
        assert!(helium["generationConfig"].get("temperature").is_none());
    }

    #[test]
    fn unsupported_reasoning_families_are_not_advertised_for_cleanup() {
        assert!(!model_supports_cleanup_reasoning_policy(
            crate::api::ProviderId::Groq,
            "qwen/qwen3-32b"
        ));
        assert!(!model_supports_cleanup_reasoning_policy(
            crate::api::ProviderId::OpenAI,
            "o3-mini"
        ));
        assert!(!model_supports_cleanup_reasoning_policy(
            crate::api::ProviderId::OpenAI,
            "gpt-5"
        ));
        assert!(!model_supports_cleanup_reasoning_policy(
            crate::api::ProviderId::OpenAI,
            "gpt-oss-20b"
        ));
        assert!(model_supports_cleanup_reasoning_policy(
            crate::api::ProviderId::OpenAI,
            "gpt-5.1"
        ));
        assert!(!model_supports_cleanup_reasoning_policy(
            crate::api::ProviderId::AssemblyAi,
            "universal-2"
        ));
    }

    #[test]
    fn anthropic_request_puts_the_prompt_in_system() {
        let body = super::build_anthropic_request("hello", "claude-x", "be brief", 256, None);
        assert_eq!(body["model"], "claude-x");
        assert_eq!(body["system"][0]["text"], "be brief");
        assert_eq!(body["system"][0]["cache_control"]["type"], "ephemeral");
        assert_eq!(body["max_tokens"], 256);
        assert_eq!(body["messages"][0]["role"], "user");
        assert!(body["messages"][0]["content"]
            .as_str()
            .unwrap()
            .contains("hello"));
    }

    #[test]
    fn anthropic_cache_boundary_excludes_changing_evidence_and_transcripts() {
        let first = super::build_anthropic_request(
            "hello",
            "claude-x",
            "Stable instructions\n\n<evidence>Verenu</evidence>",
            256,
            None,
        );
        let second = super::build_anthropic_request(
            "different speech",
            "claude-x",
            "Stable instructions\n\n<evidence>Claude</evidence>",
            256,
            Some("alternate speech"),
        );
        assert_eq!(first["system"][0], second["system"][0]);
        assert!(first["system"][0]["cache_control"].is_object());
        assert!(first["system"][1]["text"]
            .as_str()
            .unwrap()
            .starts_with("\n\n<evidence>"));
        assert!(first["system"][1].get("cache_control").is_none());
        assert_ne!(first["system"][1], second["system"][1]);
        assert_ne!(first["messages"], second["messages"]);
    }

    #[test]
    fn anthropic_evidence_boundary_accepts_whitespace_variants() {
        let prompts = [
            "Shared rules\n\n<cleanup_settings>Light</cleanup_settings>\n\n<evidence>Term</evidence>",
            "Shared rules\n\n<cleanup_settings>Light</cleanup_settings>\n<evidence>Term</evidence>",
            "Shared rules\n\n<cleanup_settings>Light</cleanup_settings>  <evidence>Term</evidence>",
            "Shared rules\r\n\r\n<cleanup_settings>Medium</cleanup_settings>\r\n\r\n<evidence>Term</evidence>",
        ];
        for prompt in prompts {
            let body = super::build_anthropic_request("hello", "claude-x", prompt, 256, None);
            assert_eq!(body["system"][0]["text"], "Shared rules");
            assert!(body["system"][1]["text"]
                .as_str()
                .unwrap()
                .ends_with("</cleanup_settings>"));
            assert!(body["system"][2]["text"]
                .as_str()
                .unwrap()
                .starts_with("\n\n<evidence>"));
            assert!(body["system"][2].get("cache_control").is_none());
        }
    }

    #[test]
    fn malformed_anthropic_evidence_is_never_marked_cacheable() {
        let body = super::build_anthropic_request(
            "hello",
            "claude-x",
            "Stable rules\n<evidence>changing",
            256,
            None,
        );
        assert_eq!(
            body["system"][0]["text"],
            "Stable rules\n<evidence>changing"
        );
        assert!(body["system"][0].get("cache_control").is_none());
    }

    #[test]
    fn anthropic_request_omits_empty_system_blocks() {
        let empty = super::build_anthropic_request("hello", "claude-x", "", 256, None);
        assert!(empty.get("system").is_none());

        let settings = super::build_anthropic_request(
            "hello",
            "claude-x",
            "\n\n<cleanup_settings>Light</cleanup_settings>",
            256,
            None,
        );
        assert_eq!(settings["system"].as_array().unwrap().len(), 1);
        assert!(!settings["system"][0]["text"].as_str().unwrap().is_empty());

        let evidence = super::build_anthropic_request(
            "hello",
            "claude-x",
            "<evidence>Term</evidence>",
            256,
            None,
        );
        assert_eq!(evidence["system"].as_array().unwrap().len(), 1);
        assert!(!evidence["system"][0]["text"].as_str().unwrap().is_empty());
        assert!(evidence["system"][0].get("cache_control").is_none());
    }

    #[test]
    fn cache_routing_key_is_stable_and_only_sent_to_openai() {
        for provider in ["OpenAI", "Groq", "OpenRouter", "xAI", "custom"] {
            let first = super::build_openai_compat_request_with_alternate(
                "hello", "model", "stable", 128, None, provider,
            );
            let second = super::build_openai_compat_request_with_alternate(
                "different",
                "model",
                "stable",
                256,
                Some("alternate"),
                provider,
            );
            let first = serde_json::to_value(first).unwrap();
            let second = serde_json::to_value(second).unwrap();
            assert_eq!(first["prompt_cache_key"], second["prompt_cache_key"]);
            if provider == "OpenAI" {
                assert_eq!(first["prompt_cache_key"], "verenu-cleanup-v2");
            } else {
                assert!(first.get("prompt_cache_key").is_none());
            }
        }
    }

    #[test]
    fn anthropic_shared_cache_boundary_survives_preset_changes() {
        let first = super::build_anthropic_request("hello", "claude-x", "Shared rules\n\n<cleanup_settings>Light</cleanup_settings>\n\n<evidence>Verenu</evidence>", 256, None);
        let second = super::build_anthropic_request("other words", "claude-x", "Shared rules\n\n<cleanup_settings>Strong</cleanup_settings>\n\n<evidence>Claude</evidence>", 256, None);
        assert_eq!(first["system"][0], second["system"][0]);
        assert!(first["system"][0]["cache_control"].is_object());
        assert!(first["system"][1]["cache_control"].is_object());
        assert!(first["system"][2].get("cache_control").is_none());
        assert_ne!(first["system"][1], second["system"][1]);
    }

    #[test]
    fn anthropic_response_joins_text_blocks_only() {
        let body = serde_json::json!({"content": [
            {"type": "thinking", "thinking": "hmm"},
            {"type": "text", "text": "Hello "},
            {"type": "text", "text": "world. "},
        ]});
        assert_eq!(
            super::parse_anthropic_text(&body).as_deref(),
            Some("Hello world.")
        );
        assert!(super::parse_anthropic_text(&serde_json::json!({"content": []})).is_none());
        assert!(super::parse_anthropic_text(&serde_json::json!({})).is_none());
    }

    #[test]
    fn overrides_add_fields_but_a_custom_name_never_borrows_a_builtin_policy() {
        let mut body = serde_json::json!({"model": "m", "temperature": 0.0});
        let mut extra = serde_json::Map::new();
        extra.insert("temperature".into(), serde_json::json!(0.7));
        extra.insert("top_p".into(), serde_json::json!(0.9));
        super::merge_overrides(&mut body, Some(&extra));
        assert_eq!(body["temperature"], 0.7);
        assert_eq!(body["top_p"], 0.9);
        assert_eq!(body["model"], "m");

        let req = super::build_openai_compat_request_with_alternate(
            "t",
            "qwen/qwen3.8-27b",
            "p",
            10,
            None,
            "custom",
        );
        assert!(req.reasoning_effort.is_none());
    }

    #[test]
    fn openrouter_and_xai_cleanup_skip_always_reasoning_models() {
        use crate::api::ProviderId::{OpenRouter, Xai};
        let ok = |p, m| super::model_supports_cleanup_reasoning_policy(p, m);
        assert!(ok(OpenRouter, "openai/gpt-4o-mini"));
        assert!(ok(OpenRouter, "meta-llama/llama-3.3-70b-instruct"));
        assert!(!ok(OpenRouter, "openai/o3-mini"));
        assert!(!ok(OpenRouter, "openai/gpt-oss-20b"));
        assert!(!ok(OpenRouter, "deepseek/deepseek-r1"));
        assert!(!ok(OpenRouter, "qwen/qwen3-235b-a22b:thinking"));
        assert!(ok(Xai, "grok-4-fast-non-reasoning"));
        assert!(!ok(Xai, "grok-4-fast-reasoning"));
        assert!(!ok(Xai, "grok-3-mini"));
        assert!(!ok(Xai, "grok-4"));
    }

    #[test]
    fn transcription_only_and_cleanup_only_providers_are_distinct() {
        use crate::api::{CleanupAdapter, ProviderId, TranscriptionAdapter};
        assert_eq!(
            ProviderId::AssemblyAi.cleanup_adapter(),
            CleanupAdapter::Unsupported
        );
        assert_ne!(
            ProviderId::OpenRouter.transcription_adapter(),
            TranscriptionAdapter::Unsupported
        );
        assert!(matches!(
            ProviderId::Xai.cleanup_adapter(),
            CleanupAdapter::OpenAiChat { .. }
        ));
        assert!(matches!(
            ProviderId::Xai.transcription_adapter(),
            TranscriptionAdapter::XaiStt { .. }
        ));
    }

    #[test]
    fn openai_gpt_51_uses_its_no_reasoning_mode() {
        let body = build_openai_compat_request_with_alternate(
            "hello", "gpt-5.1", "prompt", 128, None, "OpenAI",
        );
        let json = serde_json::to_value(body).unwrap();
        assert_eq!(json["reasoning_effort"], "none");
    }

    #[test]
    fn openai_compat_request_escapes_raw_transcript_xml() {
        let body = build_openai_compat_request("<tag> & text", "gpt-4o-mini", "prompt", 128);
        let json = serde_json::to_value(&body).unwrap();
        assert_eq!(
            json["messages"][1]["content"],
            "<raw_dictation>\n&lt;tag&gt; &amp; text\n</raw_dictation>"
        );
    }

    #[test]
    fn google_cleanup_request_includes_gemini_config() {
        let body = build_google_cleanup_request("hello", "prompt", "gemini-2.5-flash-lite", 256);
        let json = serde_json::to_value(&body).unwrap();
        assert_eq!(
            json["generationConfig"]["thinkingConfig"]["thinkingBudget"],
            0
        );
        assert_eq!(json["generationConfig"]["maxOutputTokens"], 256);
        assert_eq!(json["generationConfig"]["temperature"], 0.0);
    }

    #[test]
    fn gemini_3_5_cleanup_request_uses_minimal_thinking_level() {
        let body = build_google_cleanup_request("hello", "prompt", "gemini-3.5-flash-lite", 256);
        let json = serde_json::to_value(&body).unwrap();
        assert_eq!(
            json["generationConfig"]["thinkingConfig"]["thinkingLevel"],
            "minimal"
        );
        assert!(json["generationConfig"]["thinkingConfig"]
            .get("thinkingBudget")
            .is_none());
        assert!(json["generationConfig"].get("temperature").is_none());
    }

    #[test]
    fn google_cleanup_request_escapes_raw_transcript_xml() {
        let body = build_google_cleanup_request("<tag> & text", "prompt", "gemini-2.5-flash", 128);
        let json = serde_json::to_value(&body).unwrap();
        assert_eq!(
            json["contents"][0]["parts"][0]["text"],
            "<raw_dictation>\n&lt;tag&gt; &amp; text\n</raw_dictation>"
        );
    }

    #[test]
    fn enhanced_cleanup_requests_keep_candidates_in_user_data() {
        let body = build_openai_compat_request_with_alternate(
            "the issue was clawed",
            "gpt-4o-mini",
            "reconcile",
            128,
            Some("the issue was called"),
            "Groq",
        );
        let json = serde_json::to_value(body).unwrap();
        assert_eq!(json["messages"][0]["content"], "reconcile");
        let user = json["messages"][1]["content"].as_str().unwrap();
        assert!(user.contains("<primary_transcript>"));
        assert!(user.contains("<alternate_transcript>"));

        let google = build_google_cleanup_request_with_alternate(
            "primary",
            "reconcile",
            "gemini-2.5-flash",
            128,
            Some("alternate"),
        );
        let google_json = serde_json::to_value(google).unwrap();
        let input = google_json["contents"][0]["parts"][0]["text"]
            .as_str()
            .unwrap();
        assert!(input.contains("<primary_transcript>"));
        assert!(input.contains("<alternate_transcript>"));
    }
}
