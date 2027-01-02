use std::collections::VecDeque;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::fixed_word;

const MAX_RECORDS: usize = 100;

static RECORDS: Mutex<VecDeque<DictationRecord>> = Mutex::new(VecDeque::new());

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct DictationRecord {
    pub started_at_ms: u64,
    pub total_ms: u64,
    #[serde(deserialize_with = "fixed_word::one")]
    pub outcome: fixed_word::Word,
    pub failure: Option<Failure>,
    #[serde(deserialize_with = "fixed_word::maybe")]
    pub delivery: Option<fixed_word::Word>,
    pub history_id: Option<i64>,
    pub audio_ms: Option<u64>,
    pub words: Option<i64>,
    #[serde(deserialize_with = "fixed_word::maybe")]
    pub cleanup: Option<fixed_word::Word>,
    pub stages: Vec<StageTiming>,
    pub provider_problems: Vec<ProviderProblem>,
    #[serde(deserialize_with = "fixed_word::many")]
    pub fallbacks: Vec<fixed_word::Word>,
    #[serde(deserialize_with = "fixed_word::many")]
    pub retries: Vec<fixed_word::Word>,
    pub app: Option<String>,
    pub context_id: Option<i64>,
    pub matched_website: bool,
    pub settings: Option<AppliedSettings>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Failure {
    #[serde(deserialize_with = "fixed_word::one")]
    pub stage: fixed_word::Word,
    #[serde(deserialize_with = "fixed_word::one")]
    pub category: fixed_word::Word,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct StageTiming {
    #[serde(deserialize_with = "fixed_word::one")]
    pub stage: fixed_word::Word,
    pub duration_ms: u64,
    pub model: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ProviderProblem {
    #[serde(deserialize_with = "fixed_word::one")]
    pub stage: fixed_word::Word,
    pub provider: String,
    pub model: String,
    #[serde(deserialize_with = "fixed_word::one")]
    pub category: fixed_word::Word,
    pub called: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct AppliedSettings {
    pub transcription_model: String,
    pub transcription_fallbacks: usize,
    pub transcription_language: String,
    pub dual_transcription: bool,
    pub cleanup_enabled: bool,
    pub cleanup_model: String,
    pub cleanup_fallbacks: usize,
    pub cleanup_intensity: String,
    pub cleanup_cache: bool,
    pub custom_cleanup_prompt: bool,
    pub tone: String,
    pub contextual_formatting: bool,
    pub caps_lock_uppercase: bool,
    pub voice_commands: bool,
    pub clipboard_phrase: bool,
    pub send_phrase: bool,
    pub paste_in_chunks: bool,
    pub auto_learn: bool,
    pub t3_skills: bool,
}

pub fn push(record: DictationRecord) {
    let mut records = RECORDS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if records.len() >= MAX_RECORDS {
        records.pop_front();
    }
    records.push_back(record);
}

pub fn recent() -> Vec<DictationRecord> {
    let records = RECORDS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    records.iter().rev().cloned().collect()
}

pub fn clear() {
    RECORDS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clear();
}

pub fn id(value: &str) -> String {
    if super::public_log::is_identifier(value) { value.to_owned() } else { "custom".to_owned() }
}

/// The executable or window class. Browsers put the site's address in the class of an
/// installed web app, and a site name is private.
pub fn app(process: &str) -> Option<String> {
    let process = process.trim();
    if process.is_empty() || process == "unknown" {
        return None;
    }
    if let Some((browser, site)) = process.split_once('-') {
        if site.contains("__") {
            return Some(format!("{} web app", id(browser)));
        }
    }
    Some(process.chars().filter(|c| !c.is_control()).take(96).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_app_classes_do_not_name_the_site() {
        assert_eq!(app("chrome-private.example__-default").unwrap(), "chrome web app");
        assert_eq!(app("com.t3tools.t3code").unwrap(), "com.t3tools.t3code");
        assert_eq!(app("t3 code (nightly).exe").unwrap(), "t3 code (nightly).exe");
        assert!(app("unknown").is_none());
        assert!(app(" ").is_none());
    }

    #[test]
    fn ids_cannot_carry_a_sentence() {
        assert_eq!(id("groq/whisper-large-v3-turbo"), "groq/whisper-large-v3-turbo");
        assert_eq!(id("velvet otter parade"), "custom");
        assert_eq!(id(""), "custom");
    }
}
