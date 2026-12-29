use std::time::Duration;

use anyhow::{Context, Result};
use bytes::Bytes;
use reqwest::multipart;

use super::gemini_types::GeminiResp;
use super::prompts::{gemini_generation_config, get_transcription_prompt};
use super::upload::{self, Audio};
use super::{Target, TranscriptionAdapter, Wire};
use crate::data::store::{ASSEMBLYAI, ASSEMBLYAI_STT_MODEL, ASSEMBLYAI_SYNC_MODEL, GPT_TRANSCRIBE_MODEL, OPENAI};
use crate::local_stt::vocabulary::Vocabulary;

pub async fn transcribe(
    wav: Bytes,
    provider: impl Into<Target>,
    api_key: &str,
    language: &str,
    model: &str,
    gen: u64,
    vocabulary: &Vocabulary,
) -> Result<String> {
    let target: Target = provider.into();
    #[cfg(any(test, debug_assertions))]
    if let Some(result) =
        crate::testing::resolve_provider_fixture("transcription", target.id_str(), model)
    {
        return result;
    }

    let _consent = crate::legal_consent::network_permit().await?;
    upload::deliver(wav, &target, model, |audio| send(audio, &target, api_key, language, model, gen, vocabulary)).await
}

async fn send(
    audio: Audio,
    target: &Target,
    api_key: &str,
    language: &str,
    model: &str,
    gen: u64,
    vocabulary: &Vocabulary,
) -> Result<String> {
    log::debug!(
        "transcription: start gen={} provider={} language={} format={} audio_bytes={}",
        gen,
        target.id_str(),
        language,
        audio.format.name(),
        audio.len()
    );
    let provider = match target {
        Target::Builtin(provider) => *provider,
        Target::Custom(custom) => {
            return transcribe_custom(audio, custom, api_key, language, model, gen).await;
        }
    };
    let wire = Wire::default();
    match provider.transcription_adapter() {
        TranscriptionAdapter::Gemini => transcribe_gemini(audio, api_key, language, model, gen).await,
        TranscriptionAdapter::AssemblyAi if model == ASSEMBLYAI_SYNC_MODEL => {
            transcribe_assemblyai_sync(audio, api_key, ASSEMBLYAI_SYNC_ORIGIN, language, gen, vocabulary).await
        }
        TranscriptionAdapter::AssemblyAi => {
            transcribe_assemblyai(audio, api_key, language, model, gen, vocabulary).await
        }
        TranscriptionAdapter::Unsupported => {
            anyhow::bail!(
                "{} has no transcription endpoint; choose another transcription provider",
                provider.label()
            )
        }
        TranscriptionAdapter::OpenAiMultipart { url } => {
            transcribe_whisper(
                audio,
                api_key,
                url,
                &wire,
                provider.label(),
                provider.as_str(),
                model,
                language,
                gen,
                vocabulary,
            )
            .await
        }
        TranscriptionAdapter::OpenRouterJson { url } => {
            transcribe_openrouter(audio, api_key, url, provider.label(), model, language, gen).await
        }
        TranscriptionAdapter::XaiStt { url } => {
            transcribe_xai(
                audio,
                api_key,
                url,
                &wire,
                provider.label(),
                model,
                language,
                gen,
            )
            .await
        }
    }
}

async fn transcribe_custom(
    audio: Audio,
    custom: &super::custom::CustomProvider,
    api_key: &str,
    language: &str,
    model: &str,
    gen: u64,
) -> Result<String> {
    use super::custom::CustomProtocol;
    let Some(url) = custom.transcription_url() else {
        anyhow::bail!("{} has no transcription endpoint", custom.name);
    };
    if !custom.supports_transcription {
        anyhow::bail!("Transcription is turned off for {}", custom.name);
    }
    let wire = custom.wire();
    match custom.protocol {
        CustomProtocol::Openai => {
            transcribe_whisper(
                audio,
                api_key,
                &url,
                &wire,
                &custom.name,
                "custom",
                model,
                language,
                gen,
                &Vocabulary::default(),
            )
            .await
        }
        CustomProtocol::Xai => {
            transcribe_xai(
                audio,
                api_key,
                &url,
                &wire,
                &custom.name,
                model,
                language,
                gen,
            )
            .await
        }
        CustomProtocol::Anthropic => anyhow::bail!("Anthropic has no transcription endpoint"),
    }
}

#[allow(clippy::too_many_arguments)]
async fn transcribe_whisper(
    audio: Audio,
    api_key: &str,
    url: &str,
    wire: &Wire,
    provider_label: &str,
    provider_id: &str,
    model: &str,
    language: &str,
    gen: u64,
    vocabulary: &Vocabulary,
) -> Result<String> {
    let language_label = crate::data::store::transcription_language_label(language);
    let prompt = get_transcription_prompt(provider_id, model, language_label);
    let prompt_chars = prompt.chars().count();
    let fields = if provider_id == OPENAI && model == GPT_TRANSCRIBE_MODEL {
        gpt_transcribe_form_fields(language, prompt, vocabulary)
    } else {
        whisper_form_fields(provider_id, model, language, prompt)
    };
    log::debug!(
        "transcription: whisper request gen={} provider={} model={} url={} language={} audio_bytes={} prompt_chars={}",
        gen,
        provider_label,
        model,
        url,
        language,
        audio.len(),
        prompt_chars
    );
    let mut sent: Vec<&'static str> = fields.iter().map(|(name, _)| *name).collect();
    sent.push("file");
    let form = build_whisper_form(audio, fields, provider_id == "custom")?;

    let request_started = std::time::Instant::now();
    crate::legal_consent::require_network()?;
    let resp = wire
        .apply(wire.client().post(url), api_key)
        .timeout(upload::REQUEST_LIMIT)
        .multipart(form)
        .send()
        .await?;
    if wire.hardened && matches!(resp.status().as_u16(), 400 | 422) {
        let status = resp.status().as_u16();
        let named = wire.names_in_error(resp, &sent).await;
        anyhow::bail!("Custom provider request failed status={status} {named}");
    }
    let resp = wire.check_status(resp, provider_label, model)?;
    let status = resp.status();
    let request_id = super::response_request_id(&resp);
    log::debug!(
        "transcription: whisper response gen={} provider={} status={} request_id={} latency_ms={}",
        gen,
        provider_label,
        status,
        request_id,
        request_started.elapsed().as_millis()
    );

    let resp =
        ensure_transcription_response(resp, provider_label, model, gen, "transcription: whisper")
            .await?;

    let body: TextResponse = wire.json(resp).await?;
    log::debug!(
        "transcription: whisper parsed gen={} chars={}",
        gen,
        body.text.trim().chars().count()
    );
    Ok(body.text.trim().to_owned())
}

async fn transcribe_gemini(
    audio: Audio,
    api_key: &str,
    language: &str,
    model: &str,
    gen: u64,
) -> Result<String> {
    let language_label = crate::data::store::transcription_language_label(language);
    let prompt = get_transcription_prompt("google", model, language_label);
    if model == "gemini-3.5-transcribe" {
        return transcribe_gemini_dedicated(audio, api_key, &prompt, model, gen).await;
    }
    transcribe_gemini_with_prompt(audio, api_key, &prompt, model, gen).await
}

async fn transcribe_gemini_dedicated(
    audio: Audio,
    api_key: &str,
    prompt: &str,
    model: &str,
    gen: u64,
) -> Result<String> {
    let body = super::gemini_types::GeminiInteractionTranscribeReq {
        model: model.to_owned(),
        input: vec![
            super::gemini_types::GeminiInteractionInput::Audio {
                data: super::base64_audio::Base64Audio(audio.bytes.clone()),
                mime_type: audio.format.mime().to_owned(),
            },
            super::gemini_types::GeminiInteractionInput::Text {
                text: prompt.to_owned(),
            },
        ],
    };
    log::debug!(
        "transcription: gemini dedicated request gen={} model={} audio_bytes={} prompt_chars={}",
        gen,
        model,
        audio.len(),
        prompt.chars().count()
    );

    let request_started = std::time::Instant::now();
    let request = super::client::get()
        .post("https://generativelanguage.googleapis.com/v1beta/interactions")
        .header("x-goog-api-key", api_key);
    let request =
        upload::json_request(request, &body, audio.len(), prompt.len() + model.len())?;
    drop(body);
    crate::legal_consent::require_network()?;
    let resp = request.send().await?;
    let status = resp.status();
    let request_id = super::response_request_id(&resp);
    log::debug!(
        "transcription: gemini dedicated response gen={} status={} request_id={} latency_ms={}",
        gen,
        status,
        request_id,
        request_started.elapsed().as_millis()
    );
    let resp = super::ensure_provider_success(resp, "Google", Some(("Google", model)))
        .await
        .map_err(|error| error.into_error(None, "", "Gemini Transcribe error"))?;
    let body: serde_json::Value = resp.json().await?;
    parse_gemini_interaction_text(&body)
        .ok_or_else(|| anyhow::anyhow!("Gemini Transcribe returned no transcript"))
}

fn parse_gemini_interaction_text(body: &serde_json::Value) -> Option<String> {
    if let Some(text) = body.get("output_text").and_then(|v| v.as_str()) {
        if !text.trim().is_empty() {
            return Some(text.trim().to_owned());
        }
    }
    let text = body
        .get("steps")
        .and_then(|v| v.as_array())
        .into_iter()
        .flatten()
        .filter(|step| step.get("type").and_then(|v| v.as_str()) == Some("model_output"))
        .flat_map(|step| {
            step.get("content")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten()
        })
        .filter_map(|content| content.get("text").and_then(|v| v.as_str()))
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    (!text.is_empty()).then_some(text)
}

async fn transcribe_gemini_with_prompt(
    audio: Audio,
    api_key: &str,
    prompt: &str,
    model: &str,
    gen: u64,
) -> Result<String> {
    super::prompts::ensure_gemini_generation_model(model)?;
    log::debug!(
        "transcription: gemini request gen={} audio_bytes={} prompt_chars={}",
        gen,
        audio.len(),
        prompt.chars().count()
    );
    let audio_len = audio.len();
    let body = build_gemini_transcription_request(audio, prompt, model);

    super::validate_model_for_url(model)?;
    let url =
        format!("https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent");

    let request_started = std::time::Instant::now();
    let request = super::client::get()
        .post(&url)
        .header("x-goog-api-key", api_key);
    let request = upload::json_request(request, &body, audio_len, prompt.len())?;
    drop(body);
    crate::legal_consent::require_network()?;
    let resp = request.send().await?;

    let status = resp.status();
    let request_id = super::response_request_id(&resp);
    log::debug!(
        "transcription: gemini response gen={} status={} request_id={} latency_ms={}",
        gen,
        status,
        request_id,
        request_started.elapsed().as_millis()
    );
    let resp = super::ensure_provider_success(resp, "Google", Some(("Google", model)))
        .await
        .map_err(|error| {
            error.into_error(
                Some((module_path!(), "transcription: gemini")),
                &format!("gen={gen} model={model}"),
                "Gemini error",
            )
        })?;

    let raw_body = resp.text().await?;
    let data: GeminiResp =
        serde_json::from_str(&raw_body).context("Gemini transcription response parse error")?;

    data.record_usage();

    if let Some(fb) = &data.prompt_feedback {
        if let Some(reason) = fb.get("blockReason").and_then(|v| v.as_str()) {
            anyhow::bail!("Gemini blocked: {reason}");
        }
    }

    let candidates = data.candidates.unwrap_or_default();
    if candidates.is_empty() {
        anyhow::bail!("Gemini returned no candidates (check API key or quota)");
    }

    let candidate = &candidates[0];
    if let Some(reason) = &candidate.finish_reason {
        if reason != "STOP" && reason != "MAX_TOKENS" {
            anyhow::bail!("Gemini finish_reason: {reason}");
        }
    }

    let text = candidate
        .content
        .as_ref()
        .and_then(|c| c.parts.iter().find_map(|p| p.text.as_deref()))
        .unwrap_or("")
        .trim()
        .to_owned();
    log::debug!(
        "transcription: gemini parsed gen={} chars={}",
        gen,
        text.chars().count()
    );

    Ok(text)
}

fn is_openrouter_provider_restriction(provider: &str, error: &super::ProviderHttpError) -> bool {
    matches!(error, super::ProviderHttpError::NonSuccess { status, openrouter_provider_restriction: true, .. }
        if provider == "OpenRouter" && status.as_u16() == 404
    )
}

const ASSEMBLYAI_POLL_TIMEOUT_SECS: u64 = 120;

#[derive(serde::Serialize, Clone, Debug, PartialEq)]
struct AssemblyAiSubmitRequest {
    audio_url: String,
    speech_models: Vec<String>,
    language_code: String,
    disfluencies: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    keyterms_prompt: Vec<String>,
}

const ASSEMBLYAI_UNIVERSAL_2: &str = "universal-2";

/// Languages of `assemblyai-stt-3-7` and of the Sync API. Universal-2 does the rest.
const ASSEMBLYAI_STT_LANGUAGES: &[&str] = &[
    "af", "ar", "ca", "da", "de", "en", "es", "et", "fa", "fi", "fr", "gl", "he", "hi", "it",
    "ja", "ko", "mr", "nl", "nn", "no", "pt", "ro", "ru", "sv", "tr", "ur", "vi", "xh", "yue",
    "zh", "zu",
];

/// How long to wait before asking again. Most dictations are ready within three seconds, and a
/// finished one should not lie there unread. A long recording is asked about less often.
fn assemblyai_poll_wait(since_submit: Duration) -> Duration {
    Duration::from_millis(if since_submit < Duration::from_secs(10) { 250 } else { 1000 })
}

pub(crate) const ASSEMBLYAI_SYNC_ORIGIN: &str = "https://sync.assemblyai.com/";
/// The Sync API takes recordings of up to 20 minutes. A little room covers rounding.
const ASSEMBLYAI_SYNC_MAX_MS: i64 = 20 * 60 * 1000 - 1000;

pub(crate) fn uses_sync(provider: &str, model: &str) -> bool {
    provider == ASSEMBLYAI && model == ASSEMBLYAI_SYNC_MODEL
}

pub(crate) fn sync_knows(language: &str) -> bool { ASSEMBLYAI_STT_LANGUAGES.contains(&language) }

/// Whether the Sync API takes this recording. The recorded flow does the others.
pub(crate) fn sync_takes(language: &str, duration_ms: i64) -> bool {
    sync_knows(language) && duration_ms <= ASSEMBLYAI_SYNC_MAX_MS
}

/// The Sync API takes 100 terms with 8,000 characters in all. The words of the current Context
/// come first, so when there are too many, those of Everywhere are left out.
fn sync_keyterms(vocabulary: &Vocabulary) -> Vec<&str> {
    let mut left = 8000;
    vocabulary
        .terms()
        .iter()
        .map(String::as_str)
        .take_while(|term| {
            let length = term.chars().count();
            let fits = length <= left;
            left = left.saturating_sub(length);
            fits
        })
        .collect()
}

fn build_assemblyai_sync_form(audio: Audio, language: &str, vocabulary: &Vocabulary) -> Result<multipart::Form> {
    let mut config = serde_json::json!({ "language_codes": [language] });
    let keyterms = sync_keyterms(vocabulary);
    if !keyterms.is_empty() { config["keyterms_prompt"] = keyterms.into(); }
    let config = multipart::Part::text(config.to_string()).mime_str("application/json")?;
    // With the options first, the server can start while a long recording is still arriving.
    Ok(multipart::Form::new().part("config", config).part("audio", audio.part()?))
}

/// How long to wait before the one retry, or `None` when it would not help. After a 504 the
/// server already worked for 30 seconds, so the recorded flow gets its turn right away.
fn sync_retry_wait(status: u16, retry_after: Option<&str>) -> Option<Duration> {
    if !matches!(status, 429 | 500 | 502 | 503) { return None; }
    let asked = retry_after.map_or(Some(0.25), |seconds| seconds.trim().parse::<f32>().ok())?;
    // Whoever is told to wait longer is faster with the recorded flow.
    (0.0..=2.0).contains(&asked).then(|| Duration::from_secs_f32(asked))
}

/// One request that answers with the transcript.
async fn transcribe_assemblyai_sync(
    audio: Audio,
    api_key: &str,
    origin: &str,
    language: &str,
    gen: u64,
    vocabulary: &Vocabulary,
) -> Result<String> {
    let model = ASSEMBLYAI_SYNC_MODEL;
    let mut retried = false;
    let resp = loop {
        let started = std::time::Instant::now();
        let form = build_assemblyai_sync_form(audio.clone(), language, vocabulary)?;
        crate::legal_consent::require_network()?;
        let resp = super::client::get()
            .post(format!("{origin}v1/transcribe"))
            .header("authorization", api_key)
            .header("x-aai-model", model)
            .timeout(upload::REQUEST_LIMIT)
            .multipart(form)
            .send()
            .await?;
        log::debug!(
            "transcription: assemblyai sync response gen={} status={} retried={} latency_ms={}",
            gen,
            resp.status(),
            retried,
            started.elapsed().as_millis()
        );
        let retry_after = resp.headers().get("retry-after").and_then(|value| value.to_str().ok());
        match sync_retry_wait(resp.status().as_u16(), retry_after) {
            Some(wait) if !retried => {
                retried = true;
                tokio::time::sleep(wait).await;
            }
            _ => break resp,
        }
    };
    let resp = checked_transcription_response(resp, "AssemblyAI", model, gen).await?;
    let body: TextResponse = resp.json().await?;
    Ok(body.text.trim().to_owned())
}

/// AssemblyAI takes phrases of up to six words, and every word counts towards the limit.
fn assemblyai_keyterms(vocabulary: &Vocabulary, mut words_left: usize) -> Vec<String> {
    vocabulary
        .all_terms()
        .iter()
        .filter(|term| {
            let words = term.split_whitespace().count();
            let fits = words <= 6 && words <= words_left;
            if fits {
                words_left -= words;
            }
            fits
        })
        .cloned()
        .collect()
}

fn build_assemblyai_submit_request(
    audio_url: String,
    model: &str,
    language: &str,
    vocabulary: &Vocabulary,
) -> AssemblyAiSubmitRequest {
    let stt = model == ASSEMBLYAI_STT_MODEL;
    let mut speech_models = vec![model.to_owned()];
    if stt {
        speech_models.push(ASSEMBLYAI_UNIVERSAL_2.to_owned());
    }
    let keyterm_words = if stt && ASSEMBLYAI_STT_LANGUAGES.contains(&language) { 1000 } else { 200 };
    AssemblyAiSubmitRequest {
        audio_url,
        speech_models,
        // Cannot be combined with `language_codes` or `language_detection`.
        language_code: language.to_owned(),
        // assemblyai-stt-3-7 keeps "um" and "uh" unless told not to.
        disfluencies: false,
        // Cannot be combined with `prompt`.
        keyterms_prompt: assemblyai_keyterms(vocabulary, keyterm_words),
    }
}

/// AssemblyAI takes any upload and only says later that it could not read the file.
fn assemblyai_job_error(reason: &str) -> anyhow::Error {
    let message = format!("AssemblyAI transcription error: {reason}");
    if ["Transcoding failed", "No audio stream found"].iter().any(|start| reason.starts_with(start)) {
        return upload::UnreadableFile(message).into();
    }
    anyhow::Error::msg(message)
}

async fn transcribe_assemblyai(
    audio: Audio,
    api_key: &str,
    language: &str,
    model: &str,
    gen: u64,
    vocabulary: &Vocabulary,
) -> Result<String> {
    #[derive(serde::Deserialize)]
    struct UploadResponse {
        upload_url: String,
    }
    #[derive(serde::Deserialize)]
    struct SubmitResponse {
        id: String,
    }
    #[derive(serde::Deserialize)]
    struct PollResponse {
        status: String,
        text: Option<String>,
        error: Option<String>,
    }

    async fn handle_provider_error(
        gen: u64,
        result: Result<reqwest::Response, super::ProviderHttpError>,
        stage: &str,
    ) -> Result<reqwest::Response> {
        result.map_err(|error| {
            error.into_error(
                Some((
                    module_path!(),
                    &format!("transcription: assemblyai {stage}"),
                )),
                &format!("gen={gen}"),
                &format!("AssemblyAI {stage} error"),
            )
        })
    }

    log::debug!(
        "transcription: assemblyai upload gen={} audio_bytes={}",
        gen,
        audio.len()
    );

    let request_started = std::time::Instant::now();
    crate::legal_consent::require_network()?;
    let upload_resp = super::client::get()
        .post("https://api.assemblyai.com/v2/upload")
        .header("authorization", api_key)
        .header("content-type", "application/octet-stream")
        .timeout(upload::REQUEST_LIMIT)
        .body(upload::body(audio.bytes))
        .send()
        .await?;
    log::debug!(
        "transcription: assemblyai upload response gen={} status={} latency_ms={}",
        gen,
        upload_resp.status(),
        request_started.elapsed().as_millis()
    );
    let upload_resp = handle_provider_error(
        gen,
        super::ensure_provider_success(upload_resp, model, Some(("AssemblyAI", model))).await,
        "upload",
    )
    .await?;
    let upload: UploadResponse = upload_resp.json().await?;

    let submit_started = std::time::Instant::now();
    crate::legal_consent::require_network()?;
    let submit_body = build_assemblyai_submit_request(upload.upload_url, model, language, vocabulary);
    let submit_resp = super::client::get()
        .post("https://api.assemblyai.com/v2/transcript")
        .header("authorization", api_key)
        .json(&submit_body)
        .send()
        .await?;
    log::debug!(
        "transcription: assemblyai submit response gen={} status={} latency_ms={}",
        gen,
        submit_resp.status(),
        submit_started.elapsed().as_millis()
    );
    let submit_resp = handle_provider_error(
        gen,
        super::ensure_provider_success(submit_resp, model, Some(("AssemblyAI", model))).await,
        "submit",
    )
    .await?;
    let submitted: SubmitResponse = submit_resp.json().await?;
    log::debug!(
        "transcription: assemblyai submitted gen={} job_id={}",
        gen,
        submitted.id
    );

    let poll_url = format!("https://api.assemblyai.com/v2/transcript/{}", submitted.id);
    let deadline = submit_started + Duration::from_secs(ASSEMBLYAI_POLL_TIMEOUT_SECS);
    let mut poll_count: u32 = 0;
    loop {
        crate::legal_consent::require_network()?;
        if std::time::Instant::now() >= deadline {
            log::warn!(
                "transcription: assemblyai poll timed out gen={} job_id={} poll_count={} elapsed_ms={}",
                gen,
                submitted.id,
                poll_count,
                request_started.elapsed().as_millis()
            );
            anyhow::bail!("AssemblyAI transcription timed out waiting for a result");
        }
        let poll_resp = super::client::get()
            .get(&poll_url)
            .header("authorization", api_key)
            .send()
            .await?;
        let poll_resp = handle_provider_error(
            gen,
            super::ensure_provider_success(poll_resp, model, Some(("AssemblyAI", model))).await,
            "poll",
        )
        .await?;
        let poll: PollResponse = poll_resp.json().await?;
        poll_count += 1;
        log::debug!(
            "transcription: assemblyai poll gen={} job_id={} poll_count={} status={} elapsed_ms={}",
            gen,
            submitted.id,
            poll_count,
            poll.status,
            request_started.elapsed().as_millis()
        );

        match poll.status.as_str() {
            "completed" => {
                let text = poll.text.unwrap_or_default().trim().to_owned();
                log::debug!(
                    "transcription: assemblyai parsed chars={}",
                    text.chars().count()
                );
                return Ok(text);
            }
            "error" => {
                return Err(assemblyai_job_error(poll.error.as_deref().unwrap_or("unknown error")));
            }
            _ => {}
        }

        tokio::time::sleep(assemblyai_poll_wait(submit_started.elapsed())).await;
    }
}

async fn checked_transcription_response(
    resp: reqwest::Response,
    provider_label: &str,
    model: &str,
    gen: u64,
) -> Result<reqwest::Response> {
    let status = resp.status();
    let request_id = super::response_request_id(&resp);
    log::debug!(
        "transcription: response gen={} provider={} status={} request_id={}",
        gen,
        provider_label,
        status,
        request_id
    );
    ensure_transcription_response(resp, provider_label, model, gen, "transcription:").await
}

async fn ensure_transcription_response(
    resp: reqwest::Response,
    provider_label: &str,
    model: &str,
    gen: u64,
    trace: &str,
) -> Result<reqwest::Response> {
    super::ensure_provider_success(resp, model, Some((provider_label, model)))
        .await
        .map_err(|error| {
            if is_openrouter_provider_restriction(provider_label, &error) {
                return anyhow::anyhow!("OpenRouter has no allowed provider available for this transcription model. Update your allowed provider settings in your OpenRouter account, or choose another transcription model in Settings > Models & providers.");
            }
            error.into_error(
                Some((module_path!(), trace)),
                &format!("gen={gen} provider={provider_label} model={model}"),
                &format!("Transcription API error provider={provider_label} model={model}"),
            )
        })
}

#[derive(serde::Deserialize)]
struct TextResponse {
    text: String,
}

#[derive(serde::Serialize)]
struct OpenRouterTranscriptionRequest<'a> {
    model: &'a str,
    language: &'a str,
    input_audio: OpenRouterInputAudio,
}

#[derive(serde::Serialize)]
struct OpenRouterInputAudio {
    data: super::base64_audio::Base64Audio,
    format: &'static str,
}

fn build_openrouter_transcription_request<'a>(
    audio: Audio,
    model: &'a str,
    language: &'a str,
) -> OpenRouterTranscriptionRequest<'a> {
    OpenRouterTranscriptionRequest {
        model,
        language,
        input_audio: OpenRouterInputAudio {
            format: audio.format.name(),
            data: super::base64_audio::Base64Audio(audio.bytes),
        },
    }
}

async fn transcribe_openrouter(
    audio: Audio,
    api_key: &str,
    url: &str,
    provider_label: &str,
    model: &str,
    language: &str,
    gen: u64,
) -> Result<String> {
    log::debug!(
        "transcription: openrouter request gen={} model={} language={} audio_bytes={}",
        gen,
        model,
        language,
        audio.len()
    );
    let audio_len = audio.len();
    let body = build_openrouter_transcription_request(audio, model, language);
    let request = super::client::get().post(url).bearer_auth(api_key);
    let request =
        upload::json_request(request, &body, audio_len, model.len() + language.len())?;
    drop(body);
    crate::legal_consent::require_network()?;
    let resp = request.send().await?;
    let resp = checked_transcription_response(resp, provider_label, model, gen).await?;
    let body: TextResponse = resp.json().await?;
    Ok(body.text.trim().to_owned())
}

fn build_xai_form(audio: Audio, model: &str, language: &str) -> Result<multipart::Form> {
    let part = audio.part()?;
    Ok(multipart::Form::new()
        .text("model", model.to_owned())
        .text("language", language.to_owned())
        .text("format", "true")
        .part("file", part))
}

#[allow(clippy::too_many_arguments)]
async fn transcribe_xai(
    audio: Audio,
    api_key: &str,
    url: &str,
    wire: &Wire,
    provider_label: &str,
    model: &str,
    language: &str,
    gen: u64,
) -> Result<String> {
    log::debug!(
        "transcription: xai request gen={} model={} language={} audio_bytes={}",
        gen,
        model,
        language,
        audio.len()
    );
    let form = build_xai_form(audio, model, language)?;
    crate::legal_consent::require_network()?;
    let resp = wire
        .apply(wire.client().post(url), api_key)
        .timeout(upload::REQUEST_LIMIT)
        .multipart(form)
        .send()
        .await?;
    let resp = wire.check_status(resp, provider_label, model)?;
    let resp = checked_transcription_response(resp, provider_label, model, gen).await?;
    let body: TextResponse = wire.json(resp).await?;
    Ok(body.text.trim().to_owned())
}

type FormFields = Vec<(&'static str, String)>;

fn whisper_form_fields(
    provider_id: &str,
    model: &str,
    language: &str,
    prompt: String,
) -> FormFields {
    let mut fields = vec![
        ("model", model.to_owned()),
        ("response_format", "json".to_owned()),
        ("language", language.to_owned()),
    ];
    // Some custom services, such as Cohere, do not document a prompt field and
    // could reject it. Built-in providers keep the request they always had.
    if provider_id != "custom" || !prompt.is_empty() {
        fields.push(("prompt", prompt));
    }
    fields
}

/// gpt-transcribe takes a `languages` list instead of `language`. OpenAI rejects
/// a request that has both, or a keyword with an angle bracket or a line break.
/// `Vocabulary` already removes line breaks.
fn gpt_transcribe_form_fields(
    language: &str,
    prompt: String,
    vocabulary: &Vocabulary,
) -> FormFields {
    let mut fields = vec![
        ("model", GPT_TRANSCRIBE_MODEL.to_owned()),
        ("response_format", "json".to_owned()),
    ];
    // Without the field, the model detects the language itself.
    if !matches!(language, "" | "auto") {
        fields.push(("languages[]", language.to_owned()));
    }
    if !prompt.is_empty() {
        fields.push(("prompt", prompt));
    }
    fields.extend(
        vocabulary
            .terms()
            .iter()
            .filter(|term| !term.contains(['<', '>']))
            .map(|term| ("keywords[]", term.clone())),
    );
    fields
}

/// Some custom services, such as Cohere, read the parts in order and need the
/// fields before the audio. Built-in providers keep the order they always had.
fn build_whisper_form(audio: Audio, fields: FormFields, file_last: bool) -> Result<multipart::Form> {
    let part = audio.part()?;
    let add_fields = |form: multipart::Form| {
        fields.into_iter().fold(form, |form, (name, value)| form.text(name, value))
    };
    Ok(if file_last {
        add_fields(multipart::Form::new()).part("file", part)
    } else {
        add_fields(multipart::Form::new().part("file", part))
    })
}

fn build_gemini_transcription_request(
    audio: Audio,
    prompt: &str,
    model: &str,
) -> super::gemini_types::GeminiTranscribeReq {
    super::gemini_types::GeminiTranscribeReq {
        contents: vec![super::gemini_types::GeminiReqContent {
            parts: vec![
                super::gemini_types::GeminiReqPart {
                    inline_data: Some(super::gemini_types::GeminiInlineData {
                        mime_type: audio.format.mime().to_string(),
                        data: super::base64_audio::Base64Audio(audio.bytes),
                    }),
                    text: None,
                },
                super::gemini_types::GeminiReqPart {
                    inline_data: None,
                    text: Some(prompt.to_string()),
                },
            ],
        }],
        generation_config: Some(gemini_generation_config(model, 2048)),
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn openrouter_provider_restriction_is_specific_and_private() {
        use std::io::{Read, Write};
        let body = "No allowed providers are available for the selected model. Providers serving example: private-account-detail";
        let json_body = r#"{"error":{"message":"No allowed providers are available for the selected model. private-account-detail","code":404}}"#;
        let unrelated_json = r#"{"error":{"message":"Model not found","details":"No allowed providers are available for the selected model. private-account-detail"}}"#;
        let long_json = format!(
            r#"{{"padding":"{}","error":{{"message":"No allowed providers are available for the selected model. private-account-detail"}}}}"#,
            "x".repeat(240)
        );
        for (provider, status, response, specific) in [
            ("OpenRouter", 404, body, true),
            ("OpenRouter", 404, json_body, true),
            ("OpenRouter", 404, long_json.as_str(), true),
            ("OpenRouter", 404, unrelated_json, false),
            ("OpenRouter", 404, "model not found private-account-detail", false),
            ("OpenRouter", 500, body, false),
            ("Other", 404, body, false),
        ] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let response = response.to_owned();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut buffer = [0; 4096];
                stream.read(&mut buffer).unwrap();
                write!(stream, "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}", response.len()).unwrap();
            });
            let resp = super::super::client::get().get(url).send().await.unwrap();
            let error = super::ensure_transcription_response(resp, provider, "fixture", 1, "test").await.unwrap_err();
            server.join().unwrap();
            let message = super::super::user_facing_error(&error);
            assert_eq!(message.contains("allowed provider settings"), specific);
            assert!(!message.contains("private-account-detail"));
            if specific {
                assert!(!format!("{error:#}").contains("private-account-detail"));
            }
            if !specific && status == 404 {
                assert!(message.contains("requested model or download was not found"));
            }
        }
    }
    use super::{
        build_assemblyai_submit_request, build_gemini_transcription_request, transcribe_whisper,
        Audio, Vocabulary, Wire,
    };

    /// Sends one request to a local server and returns it.
    async fn sent_request(provider: &str, model: &str, language: &str) -> String {
        let (url, request) = crate::api::custom::tests::server("200 OK", r#"{"text":" Hello. ","languages":[]}"#);
        let vocabulary = Vocabulary::from_terms(["Verenu", "Vec<T>", "a > b", "AC-42", "two\nlines"]);
        let text = transcribe_whisper(
            Audio::wav(bytes::Bytes::from_static(b"RIFF")), "test-key", &url, &Wire::default(), "Test", provider,
            model, language, 0, &vocabulary,
        )
        .await
        .unwrap();
        assert_eq!(text, "Hello.");
        request.join().unwrap()
    }

    /// The text fields of that request in order.
    async fn sent_fields(provider: &str, model: &str, language: &str) -> Vec<(String, String)> {
        sent_request(provider, model, language)
            .await
            .split("Content-Disposition: form-data; name=\"")
            .skip(1)
            .filter(|part| !part.starts_with("file\""))
            .map(|part| {
                let (name, rest) = part.split_once('"').unwrap();
                let value = rest.split_once("\r\n\r\n").unwrap().1;
                (name.to_string(), value.split_once("\r\n--").unwrap().0.to_string())
            })
            .collect()
    }

    fn owned(fields: &[(&str, &str)]) -> Vec<(String, String)> {
        fields.iter().map(|(name, value)| (name.to_string(), value.to_string())).collect()
    }

    #[tokio::test]
    async fn gpt_transcribe_sends_languages_and_only_valid_keywords() {
        assert_eq!(sent_fields("openai", "gpt-transcribe", "fr").await, owned(&[
            ("model", "gpt-transcribe"), ("response_format", "json"), ("languages[]", "fr"),
            ("keywords[]", "Verenu"), ("keywords[]", "AC-42"), ("keywords[]", "twolines"),
        ]));
    }

    #[tokio::test]
    async fn gpt_transcribe_detects_the_language_when_none_is_chosen() {
        for language in ["auto", ""] {
            let fields = sent_fields("openai", "gpt-transcribe", language).await;
            assert!(fields.iter().all(|(name, _)| !name.starts_with("language")), "{fields:?}");
        }
    }

    #[tokio::test]
    async fn other_multipart_requests_keep_their_fields() {
        for (provider, model) in [("groq", "whisper-large-v3-turbo"), ("openai", "whisper-1")] {
            assert_eq!(sent_fields(provider, model, "en").await, owned(&[
                ("model", model), ("response_format", "json"), ("language", "en"), ("prompt", ""),
            ]), "{provider}/{model}");
        }
    }

    #[tokio::test]
    async fn custom_multipart_requests_leave_out_the_empty_prompt() {
        for model in ["cohere-transcribe-2.0", "whisper-1", "gpt-transcribe"] {
            assert_eq!(sent_fields("custom", model, "en").await, owned(&[
                ("model", model), ("response_format", "json"), ("language", "en"),
            ]), "{model}");
        }
    }

    #[tokio::test]
    async fn only_custom_requests_send_the_audio_after_the_fields() {
        for (provider, order) in [
            ("groq", vec!["file", "model", "response_format", "language", "prompt"]),
            ("openai", vec!["file", "model", "response_format", "language", "prompt"]),
            ("custom", vec!["model", "response_format", "language", "file"]),
        ] {
            let request = sent_request(provider, "speech-model", "en").await;
            let names: Vec<&str> = request
                .split("Content-Disposition: form-data; name=\"")
                .skip(1)
                .map(|part| part.split_once('"').unwrap().0)
                .collect();
            assert_eq!(names, order, "{provider}");
        }
    }

    /// Answers each request with the next of `answers` and returns the requests.
    async fn sync_request(answers: &'static [(&str, &str)], vocabulary: Vocabulary) -> (anyhow::Result<String>, Vec<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        crate::legal_consent::enable_test_consent();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}/", listener.local_addr().unwrap());
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let requests = seen.clone();
        let server = tokio::spawn(async move {
            for (head, body) in answers {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                // The last boundary of a form ends with two dashes.
                while !request.ends_with(b"--\r\n") {
                    let mut buffer = [0; 4096];
                    let size = stream.read(&mut buffer).await.unwrap();
                    assert!(size > 0);
                    request.extend_from_slice(&buffer[..size]);
                }
                requests.lock().unwrap().push(String::from_utf8_lossy(&request).into_owned());
                let answer = format!("HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                stream.write_all(answer.as_bytes()).await.unwrap();
            }
        });
        let audio = Audio { bytes: bytes::Bytes::from_static(b"fLaC-fixture"), format: super::upload::Format::Flac };
        let result = super::transcribe_assemblyai_sync(audio, "test-key", &origin, "en", 0, &vocabulary).await;
        server.abort();
        let requests = seen.lock().unwrap().clone();
        (result, requests)
    }

    #[tokio::test]
    async fn sync_sends_one_request_with_the_options_first() {
        let (text, requests) = sync_request(&[("200 OK", r#"{"text":" Hello. ","words":[],"request_time_ms":243.7}"#)], Vocabulary::from_terms(["Verenu", "Kelly \"KB\" Byrne"])).await;
        assert_eq!(text.unwrap(), "Hello.");
        let [request] = &requests[..] else { panic!("{} requests", requests.len()) };
        assert!(request.starts_with("POST /v1/transcribe HTTP/1.1\r\n"));
        let (head, body) = request.split_once("\r\n\r\n").unwrap();
        let head = head.to_ascii_lowercase();
        assert!(head.contains("authorization: test-key") && head.contains("x-aai-model: universal-3-6-pro"));
        assert!(body.find("name=\"config\"").unwrap() < body.find("name=\"audio\"").unwrap());
        assert!(body.contains("Content-Type: audio/flac") && body.contains("fLaC-fixture"));
        let config = body.split_once("application/json\r\n\r\n").unwrap().1.split_once("\r\n--").unwrap().0;
        assert_eq!(serde_json::from_str::<serde_json::Value>(config).unwrap(), serde_json::json!({
            "language_codes": ["en"], "keyterms_prompt": ["Verenu", "Kelly \"KB\" Byrne"],
        }));
        let (_, requests) = sync_request(&[("200 OK", r#"{"text":""}"#)], Vocabulary::default()).await;
        assert!(!requests[0].contains("keyterms_prompt"));
    }

    #[tokio::test]
    async fn sync_retries_a_busy_server_once_and_a_wrong_key_never() {
        const OK: (&str, &str) = ("200 OK", r#"{"text":"Hello."}"#);
        let (text, requests) = sync_request(&[("503 Service Unavailable\r\nRetry-After: 0", "{}"), OK], Vocabulary::default()).await;
        assert_eq!((text.unwrap().as_str(), requests.len()), ("Hello.", 2));
        assert_eq!(requests[0].matches("fLaC-fixture").count() + requests[1].matches("fLaC-fixture").count(), 2);

        let (error, requests) = sync_request(&[("500 Error", "{}"), ("500 Error", "{}"), OK], Vocabulary::default()).await;
        assert!(crate::api::is_retryable_provider_error(&error.unwrap_err()));
        assert_eq!(requests.len(), 2);

        let (error, requests) = sync_request(&[("401 Unauthorized", r#"{"title":"Unauthorized"}"#), OK], Vocabulary::default()).await;
        let error = error.unwrap_err();
        assert!(crate::api::is_wrong_key_error(&error), "{error}");
        assert!(crate::api::user_facing_error(&error).contains("AssemblyAI API key"));
        assert_eq!(requests.len(), 1);
    }

    #[test]
    fn sync_waits_only_when_a_retry_can_be_quick() {
        let wait = |status, after| super::sync_retry_wait(status, after).map(|wait| wait.as_millis());
        assert_eq!([wait(503, Some("1")), wait(429, None), wait(502, None)], [Some(1000), Some(250), Some(250)]);
        assert_eq!([wait(429, Some("30")), wait(503, Some("soon")), wait(503, Some("-1")), wait(504, None), wait(400, None), wait(401, None), wait(200, None)], [None; 7]);
    }

    #[test]
    fn sync_gets_the_first_hundred_words_that_fit() {
        let sent = |terms: Vec<String>| {
            let vocabulary = Vocabulary::from_terms(terms.iter().map(String::as_str));
            super::sync_keyterms(&vocabulary).into_iter().map(str::to_owned).collect::<Vec<_>>()
        };
        let many: Vec<String> = (0..300).map(|i| format!("Term{i}")).collect();
        assert_eq!(sent(many.clone()), many[..100]);
        // A hundred of the longest would be 10,000 characters.
        let long = sent((0..100).map(|i| format!("{i:é>100}")).collect());
        assert_eq!((long.len(), long.iter().map(|term| term.chars().count()).sum::<usize>()), (80, 8000));
    }

    #[test]
    fn sync_takes_the_recordings_and_languages_it_documents() {
        assert!(super::sync_takes("en", 3000) && super::sync_takes("yue", 19 * 60_000));
        for (language, duration) in [("en", 20 * 60_000), ("pl", 3000), ("auto", 3000)] {
            assert!(!super::sync_takes(language, duration), "{language} {duration}");
        }
    }

    #[test]
    fn a_finished_transcript_is_picked_up_quickly() {
        let wait = |ms| super::assemblyai_poll_wait(std::time::Duration::from_millis(ms)).as_millis();
        assert_eq!([0, 3000, 9999, 10_000, 60_000].map(wait), [250, 250, 250, 1000, 1000]);
    }

    #[test]
    fn only_a_file_assemblyai_could_not_read_is_worth_sending_again() {
        for (reason, unreadable) in [
            ("Transcoding failed. File type application/octet-stream (data) may be unsupported or an unexpected error occurred.", true),
            ("No audio stream found in the file. File type is audio/flac (FLAC audio).", true),
            ("language_detection cannot be performed on files with no spoken audio.", false),
            ("Audio duration is too short.", false),
        ] {
            let error = super::assemblyai_job_error(reason);
            assert_eq!(error.is::<super::upload::UnreadableFile>(), unreadable, "{reason}");
            assert_eq!(error.to_string(), format!("AssemblyAI transcription error: {reason}"));
        }
    }

    fn assemblyai_request(model: &str, language: &str, vocabulary: &Vocabulary) -> serde_json::Value {
        let url = "https://cdn.assemblyai.com/upload/fake".to_string();
        serde_json::to_value(build_assemblyai_submit_request(url, model, language, vocabulary)).unwrap()
    }

    #[test]
    fn assemblyai_requests_hold_only_fields_that_go_together() {
        let vocabulary = Vocabulary::from_terms(["Verenu", "Kelly Byrne-Donoghue"]);
        assert_eq!(assemblyai_request("assemblyai-stt-3-7", "en", &vocabulary), serde_json::json!({
            "audio_url": "https://cdn.assemblyai.com/upload/fake",
            "speech_models": ["assemblyai-stt-3-7", "universal-2"],
            "language_code": "en",
            "disfluencies": false,
            "keyterms_prompt": ["Verenu", "Kelly Byrne-Donoghue"],
        }));
        assert_eq!(assemblyai_request("universal-2", "pl", &Vocabulary::default()), serde_json::json!({
            "audio_url": "https://cdn.assemblyai.com/upload/fake",
            "speech_models": ["universal-2"],
            "language_code": "pl",
            "disfluencies": false,
        }));
    }

    #[test]
    fn assemblyai_gets_as_much_vocabulary_as_the_model_that_listens_takes() {
        let mut terms = vec!["one two three four five six seven".to_string(), "New York".into()];
        terms.extend((0..1200).map(|i| format!("Term{i}")));
        let vocabulary = Vocabulary::from_terms(terms.iter().map(String::as_str));
        for (model, language, words) in [
            ("assemblyai-stt-3-7", "en", 1000),
            // Universal-2 does Polish, also when the newer model is chosen.
            ("assemblyai-stt-3-7", "pl", 200),
            ("universal-2", "en", 200),
        ] {
            let request = assemblyai_request(model, language, &vocabulary);
            let sent: Vec<&str> = request["keyterms_prompt"].as_array().unwrap().iter().map(|term| term.as_str().unwrap()).collect();
            // `Vocabulary` holds 1000 terms, and the first one here is too long to send.
            assert_eq!(sent.iter().flat_map(|term| term.split_whitespace()).count(), words, "{model} {language}");
            assert_eq!(sent[..2], ["New York", "Term0"]);
        }
    }

    #[test]
    fn openrouter_transcription_request_embeds_base64_wav() {
        let body = super::build_openrouter_transcription_request(
            Audio::wav(bytes::Bytes::from_static(b"RIFF")),
            "openai/whisper-large-v3",
            "en",
        );
        let body = serde_json::to_value(body).unwrap();
        assert_eq!(body.as_object().unwrap().len(), 3);
        assert_eq!(body["model"], "openai/whisper-large-v3");
        assert_eq!(body["language"], "en");
        assert_eq!(body["input_audio"]["format"], "wav");
        assert_eq!(body["input_audio"]["data"], "UklGRg==");
    }

    #[test]
    fn xai_form_builds_with_file_present() {
        let form = super::build_xai_form(
            Audio::wav(bytes::Bytes::from_static(b"RIFF")),
            "grok-voice-transcribe-2.0",
            "en",
        );
        assert!(form.is_ok());
    }

    #[test]
    fn gemini_transcription_request_includes_generation_config() {
        let body = build_gemini_transcription_request(
            Audio::wav(bytes::Bytes::from_static(b"fake")),
            "prompt text",
            "gemini-2.5-flash-lite",
        );
        let json = serde_json::to_value(&body).unwrap();
        assert_eq!(
            json["generationConfig"]["thinkingConfig"]["thinkingBudget"],
            0
        );
        assert_eq!(json["generationConfig"]["maxOutputTokens"], 2048);
        assert_eq!(json["generationConfig"]["temperature"], 0.0);
    }

    #[test]
    fn gemini_3_transcription_request_uses_minimal_thinking_level() {
        let body = build_gemini_transcription_request(
            Audio::wav(bytes::Bytes::from_static(b"fake")),
            "prompt text",
            "gemini-3.5-flash-lite",
        );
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
    fn dedicated_gemini_interaction_request_uses_audio_input() {
        let body = super::super::gemini_types::GeminiInteractionTranscribeReq {
            model: "gemini-3.5-transcribe".to_string(),
            input: vec![
                super::super::gemini_types::GeminiInteractionInput::Audio {
                    data: super::super::base64_audio::Base64Audio(bytes::Bytes::from_static(
                        b"fake",
                    )),
                    mime_type: "audio/wav".to_string(),
                },
                super::super::gemini_types::GeminiInteractionInput::Text {
                    text: "transcribe this".to_string(),
                },
            ],
        };
        let json = serde_json::to_value(body).unwrap();
        assert_eq!(json["model"], "gemini-3.5-transcribe");
        assert_eq!(json["input"][0]["type"], "audio");
        assert_eq!(json["input"][0]["mime_type"], "audio/wav");
        assert_eq!(json["input"][1]["type"], "text");
    }

    #[test]
    fn dedicated_gemini_interaction_parser_reads_output_text_and_steps() {
        assert_eq!(
            super::parse_gemini_interaction_text(&serde_json::json!({"output_text":" hello "})),
            Some("hello".to_string())
        );
        assert_eq!(
            super::parse_gemini_interaction_text(&serde_json::json!({
                "steps": [{"type":"model_output", "content":[{"type":"text", "text":"hello"}, {"type":"text", "text":"world"}]}]
            })),
            Some("hello world".to_string())
        );
    }
}
