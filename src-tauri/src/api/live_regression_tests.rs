use std::path::PathBuf;
use std::{collections::BTreeMap, path::Path};

use bytes::Bytes;
use serde::Deserialize;

use super::{cleanup, transcription, ProviderId};

#[derive(Deserialize)]
struct FixtureFile {
    live_cases: Vec<LiveCase>,
}

#[derive(Deserialize)]
struct LiveCase {
    id: String,
    input: String,
    #[serde(default)]
    alternate: Option<String>,
    #[serde(default)]
    evidence: String,
    #[serde(default)]
    app_context: Option<String>,
    profile: String,
    intensity: String,
    required_terms: Vec<String>,
    forbidden_terms: Vec<String>,
    max_output_chars: usize,
}

fn settings_path() -> Option<PathBuf> {
    #[cfg(windows)]
    let base = PathBuf::from(std::env::var_os("APPDATA")?);
    #[cfg(target_os = "macos")]
    let base = PathBuf::from(std::env::var_os("HOME")?).join("Library").join("Application Support");
    #[cfg(not(any(windows, target_os = "macos")))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|path| PathBuf::from(path).join(".config")))?;
    let shared = base.join("Verenu").join("settings.json");
    let production = base.join("com.verenu.app").join("settings.json");
    Some(if !shared.exists() && production.exists() { production } else { shared })
}

fn load_settings() -> Option<serde_json::Value> {
    let raw = std::fs::read_to_string(settings_path()?).ok()?;
    serde_json::from_str(&raw).ok()
}

fn environment_credentials_allowed() -> bool {
    std::env::var_os("CI").is_some()
        || std::env::var("VERENU_ALLOW_ENV_CREDENTIALS").is_ok_and(|value| value == "1")
}

fn report_live_skip(reason: &str) {
    println!(
        "VERENU_TEST_RESULT={}",
        serde_json::json!({
            "status": "skipped", "skip_reason": reason, "observed": reason,
            "regression_area": "live provider verification"
        })
    );
}

fn first_environment_provider() -> Option<String> {
    if !environment_credentials_allowed() {
        return None;
    }
    [
        ("groq", "GROQ_API_KEY"),
        ("openai", "OPENAI_API_KEY"),
        ("google", "GOOGLE_API_KEY"),
    ]
    .into_iter()
    .find(|(_, variable)| std::env::var(variable).is_ok_and(|value| !value.trim().is_empty()))
    .map(|(provider, _)| provider.to_string())
}

fn configured(task: &str, default_model: fn(&str) -> &'static str) -> Option<(String, String, serde_json::Value)> {
    let settings = load_settings().unwrap_or_default();
    let provider = settings[format!("{task}_provider")]
        .as_str()
        .map(str::to_string)
        .or_else(first_environment_provider)?;
    let configured_model = settings[format!("{task}_model")].as_str().unwrap_or(default_model(&provider));
    let model = configured_model
        .strip_prefix(&format!("{provider}/"))
        .unwrap_or(configured_model)
        .to_string();
    Some((provider, model, settings))
}

pub(super) fn credential_for(provider: &str) -> String {
    let saved = crate::data::credentials::get(provider);
    if !saved.is_empty() {
        return saved;
    }
    if !environment_credentials_allowed() {
        return String::new();
    }
    let variable = match provider {
        "groq" => "GROQ_API_KEY",
        "openai" => "OPENAI_API_KEY",
        "google" => "GOOGLE_API_KEY",
        "assemblyai" => "ASSEMBLYAI_API_KEY",
        _ => return String::new(),
    };
    std::env::var(variable)
        .unwrap_or_default()
        .trim()
        .to_string()
}

#[tokio::test]
#[ignore = "uses the configured provider and may incur API cost"]
async fn live_prompt_regression() {
    let Some((provider, model, _)) = configured("cleanup", |provider| match provider {
        "openai" => "gpt-4o-mini",
        "google" => "gemini-3.5-flash-lite",
        _ => "qwen/qwen3.6-27b",
    }) else {
        report_live_skip("No configured cleanup provider/model was found");
        return;
    };
    if provider == "local" || provider == "assemblyai" {
        report_live_skip("Configured cleanup provider has no supported cloud cleanup path");
        return;
    }
    let api_key = credential_for(&provider);
    if api_key.is_empty() {
        report_live_skip("Configured provider credential is unavailable");
        return;
    }

    let fixtures: FixtureFile = serde_json::from_str(include_str!(
        "../../../tests/fixtures/prompt-regressions.json"
    ))
    .expect("prompt regression fixtures must be valid JSON");
    let provider_id = ProviderId::from_str(&provider);
    let mut failures = Vec::new();
    let mut measurements = BTreeMap::new();

    for (index, case) in fixtures.live_cases.into_iter().enumerate() {
        let output = match cleanup::cleanup_with_alternate_and_evidence(
            &case.input,
            provider_id,
            &api_key,
            &model,
            &case.profile,
            &case.intensity,
            "",
            &case.evidence,
            case.app_context.as_deref(),
            None,
            case.alternate.as_deref(),
            index as u64 + 1,
        )
        .await
        {
            Ok(output) => output,
            Err(error) => {
                failures.push(format!("{} provider request failed: {error}", case.id));
                continue;
            }
        };
        let normalized = output.to_lowercase();
        for required in case.required_terms {
            if !normalized.contains(&required.to_lowercase()) {
                failures.push(format!(
                    "{} missing required meaning token {required:?}",
                    case.id
                ));
            }
        }
        for forbidden in case.forbidden_terms {
            if normalized.contains(&forbidden.to_lowercase()) {
                failures.push(format!(
                    "{} included forbidden behavior token {forbidden:?}",
                    case.id
                ));
            }
        }
        let chars = output.chars().count();
        if chars == 0 || chars > case.max_output_chars {
            failures.push(format!(
                "{} output length {chars} was outside 1..={}",
                case.id, case.max_output_chars
            ));
        }
        measurements.insert(case.id.clone(), chars);
        println!("VERENU_LIVE_CASE: {} chars={chars}", case.id);
    }

    let status = if failures.is_empty() {
        "passed"
    } else {
        "failed"
    };
    println!(
        "VERENU_TEST_RESULT={}",
        serde_json::json!({
            "status": status,
            "expected": "Configured cleanup model obeys meaning, instruction-boundary, language, and length invariants",
            "observed": if failures.is_empty() { "All live prompt cases held".to_string() } else { failures.join("; ") },
            "measurements": measurements,
            "regression_area": "prompt and model behavior",
            "failure_kind": if failures.is_empty() { serde_json::Value::Null } else { serde_json::Value::String("product".to_string()) }
        })
    );
    assert!(failures.is_empty(), "{}", failures.join("; "));
}

#[tokio::test]
#[ignore = "uses the configured provider and may incur API cost"]
async fn live_transcription_regression() {
    let fixture = std::env::var_os("VERENU_LIVE_AUDIO_WAV")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("tests")
                .join("smoke")
                .join("smoke_test.wav")
        });
    if !fixture.is_file() {
        report_live_skip("Optional synthetic WAV fixture is unavailable");
        return;
    }
    let Some((provider, model, settings)) = configured("transcription", |provider| match provider {
        "openai" => "gpt-transcribe",
        "google" => "gemini-3.5-transcribe",
        _ => "whisper-large-v3-turbo",
    }) else {
        report_live_skip("No configured transcription provider/model was found");
        return;
    };
    let language = settings["transcription_language"].as_str().unwrap_or("en");
    if provider == "local" {
        report_live_skip("Local transcription requires the native runtime verification");
        return;
    }
    let api_key = credential_for(&provider);
    if api_key.is_empty() {
        report_live_skip("Configured provider credential is unavailable");
        return;
    }
    let wav = std::fs::read(&fixture).expect("read smoke_test.wav");
    let wav_bytes = wav.len();
    let output = match transcription::transcribe(
        Bytes::from(wav),
        ProviderId::from_str(&provider),
        &api_key,
        language,
        &model,
        1,
        &Default::default(),
    )
    .await
    {
        Ok(output) => output,
        Err(error) => {
            println!(
                "VERENU_TEST_RESULT={}",
                serde_json::json!({
                    "status": "failed",
                    "expected": "Configured provider returns a non-trivial transcription for the known WAV fixture",
                    "observed": format!("Configured transcription request failed: {error}"),
                    "measurements": { "wav_bytes": wav_bytes },
                    "regression_area": "provider transcription pipeline",
                    "failure_kind": "infrastructure"
                })
            );
            panic!("configured transcription request failed: {error}");
        }
    };
    let chars = output.trim().chars().count();
    let words = output.split_whitespace().count();
    let passed = chars >= 10 && words >= 3;
    println!(
        "VERENU_TEST_RESULT={}",
        serde_json::json!({
            "status": if passed { "passed" } else { "failed" },
            "expected": "Configured provider returns a non-trivial transcription for the known WAV fixture",
            "observed": if passed { format!("Transcription returned {words} words") } else { format!("Transcription was too short: {chars} characters, {words} words") },
            "measurements": { "wav_bytes": wav_bytes, "output_chars": chars, "output_words": words },
            "regression_area": "provider transcription pipeline",
            "failure_kind": if passed { serde_json::Value::Null } else { serde_json::Value::String("product".to_string()) }
        })
    );
    assert!(
        passed,
        "configured transcription output was empty or too short"
    );
}
