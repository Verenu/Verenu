use super::*;

#[derive(Clone, Debug, Default)]
pub struct PipelineConfig {
    pub t3_skill_catalog: Option<std::sync::Arc<crate::system::t3_skills::Catalog>>,
    pub speech_vocabulary: crate::local_stt::vocabulary::Vocabulary,
    pub transcription_provider: String,
    pub transcription_language: String,
    pub cleanup_provider: String,
    pub transcription_default_model: String,
    pub cleanup_default_model: String,
    pub transcription_fallback_models: Vec<String>,
    pub dual_transcription_enabled: bool,
    pub cleanup_fallback_models: Vec<String>,
    pub cleanup_enabled: bool,
    pub voice_commands_enabled: bool,
    pub cleanup_cache_enabled: bool,
    pub key_groq: String,
    pub key_openai: String,
    pub key_google: String,
    pub key_assemblyai: String,
    pub key_openrouter: String,
    pub key_xai: String,
    pub custom_providers: Vec<crate::api::custom::CustomProvider>,
    pub custom_keys: std::collections::HashMap<String, String>,
    pub allow_native_credential_lookup: bool,
    pub default_tone: String,
    pub cleanup_intensity: String,
    pub auto_learn_enabled: bool,
    pub contextual_formatting_enabled: bool,
    pub paste_in_chunks: bool,
    pub caps_lock_uppercase_enabled: bool,
    pub clipboard_phrase_enabled: bool,
    pub clipboard_phrase: String,
    /// Set per group by `apply_app_style_overrides`. Always off where Enter cannot be pressed safely.
    pub send_phrase_enabled: bool,
    pub send_phrase: String,
    pub advanced_model_ui: bool,
    pub local_model_memory_policy: String,
    pub cleanup_prompt_override: String,
    pub style_prompt_instructions: std::collections::HashMap<String, String>,
}

pub const GROQ: &str = "groq";
pub const OPENAI: &str = "openai";
pub const GOOGLE: &str = "google";
pub const ASSEMBLYAI: &str = "assemblyai";
pub const OPENROUTER: &str = "openrouter";
pub const XAI: &str = "xai";
pub(crate) const LOCAL: &str = "local";
pub const APPLE_INTELLIGENCE: &str = "apple-intelligence";
pub const GROQ_GPT_OSS_20B_MODEL: &str = "openai/gpt-oss-20b";
pub const GROQ_QWEN_3_6_27B_MODEL: &str = "qwen/qwen3.6-27b";
pub const GROQ_QWEN_3_8_27B_MODEL: &str = "qwen/qwen3.8-27b";
pub const GPT_TRANSCRIBE_MODEL: &str = "gpt-transcribe";
pub const ASSEMBLYAI_STT_MODEL: &str = "assemblyai-stt-3-7";
/// Answers in one request through AssemblyAI's Sync API.
pub const ASSEMBLYAI_SYNC_MODEL: &str = "universal-3-6-pro";
pub const DEPRECATED_GROQ_LLAMA_8B_MODEL: &str = "llama-3.1-8b-instant";
pub const DEPRECATED_GROQ_LLAMA_70B_MODEL: &str = "llama-3.3-70b-versatile";
pub const PROVIDERS: [&str; 8] = [
    GROQ,
    OPENAI,
    GOOGLE,
    ASSEMBLYAI,
    OPENROUTER,
    XAI,
    LOCAL,
    APPLE_INTELLIGENCE,
];

pub fn default_transcription_model_for(provider: &str) -> &'static str {
    match provider {
        LOCAL => "parakeet-v3",
        OPENAI => GPT_TRANSCRIBE_MODEL,
        GOOGLE => "gemini-3.5-transcribe",
        // Only for settings that name no model. New picks start with the Sync model, which costs
        // more, so nobody is moved to it here.
        ASSEMBLYAI => ASSEMBLYAI_STT_MODEL,
        OPENROUTER => "openai/whisper-large-v3",
        XAI => "grok-voice-transcribe-2.0",
        _ => "whisper-large-v3-turbo",
    }
}

pub fn default_cleanup_model_for(provider: &str) -> &'static str {
    match provider {
        APPLE_INTELLIGENCE => crate::api::apple_intelligence::MODEL,
        LOCAL => "gemma-4-e2b",
        OPENAI => "gpt-6-luna",
        GOOGLE => "gemini-3.5-flash-lite",
        OPENROUTER => "openai/gpt-6-luna",
        XAI => "grok-4.3",
        _ => GROQ_QWEN_3_8_27B_MODEL,
    }
}

pub fn migrate_deprecated_cleanup_model_id(id: &str) -> String {
    let migrated = migrate_deprecated_model_id(id);
    let Some((provider, model)) = parse_model_id(&migrated) else {
        return migrated;
    };
    let replacement = match (provider.as_str(), model.as_str()) {
        (
            OPENAI,
            "gpt-4o"
            | "gpt-4o-2024-08-06"
            | "gpt-4o-2024-11-20"
            | "gpt-4o-mini"
            | "gpt-4o-mini-2024-07-18"
            | "gpt-4.1"
            | "gpt-4.1-2025-04-14"
            | "gpt-4.1-mini"
            | "gpt-4.1-mini-2025-04-14",
        ) => "gpt-6-luna",
        (GOOGLE, "gemini-3.5-flash") => "gemini-helium",
        (XAI, "grok-4-fast-non-reasoning" | "grok-4-1-fast-non-reasoning") => "grok-4.3",
        _ => return migrated,
    };
    format!("{provider}/{replacement}")
}

/// `gpt-4o-transcribe`, `gpt-4o-mini-transcribe`, and `whisper-1`, with or
/// without a `-YYYY-MM-DD` date. OpenAI shuts them off on February 26, 2027.
fn is_retired_openai_transcription_model(model: &str) -> bool {
    ["gpt-4o-transcribe", "gpt-4o-mini-transcribe", "whisper-1"]
        .iter()
        .filter_map(|retired| model.strip_prefix(retired))
        .any(|rest| {
            rest.is_empty()
                || (rest.len() == 11
                    && rest.bytes().enumerate().all(|(index, byte)| match index {
                        0 | 5 | 8 => byte == b'-',
                        _ => byte.is_ascii_digit(),
                    }))
        })
}

pub fn migrate_deprecated_transcription_model_id(id: &str) -> String {
    match parse_model_id(id) {
        Some((provider, model))
            if provider == OPENAI && is_retired_openai_transcription_model(&model) =>
        {
            format!("{OPENAI}/{GPT_TRANSCRIBE_MODEL}")
        }
        // AssemblyAI retires these in February and March 2027.
        Some((provider, model))
            if provider == ASSEMBLYAI
                && matches!(model.as_str(), "universal-3-5-pro" | "universal-3-pro") =>
        {
            format!("{ASSEMBLYAI}/{ASSEMBLYAI_STT_MODEL}")
        }
        _ => migrate_deprecated_model_id(id),
    }
}

pub fn migrate_deprecated_model_id(id: &str) -> String {
    let Some((provider, model)) = parse_model_id(id) else {
        return id.trim().to_string();
    };
    if provider == GROQ
        && matches!(
            model.as_str(),
            DEPRECATED_GROQ_LLAMA_8B_MODEL
                | DEPRECATED_GROQ_LLAMA_70B_MODEL
                | GROQ_GPT_OSS_20B_MODEL
                | "openai/gpt-oss-120b"
                | GROQ_QWEN_3_6_27B_MODEL
        )
    {
        format!("{GROQ}/{GROQ_QWEN_3_8_27B_MODEL}")
    } else if provider == GOOGLE && matches!(model.as_str(), "gemini-3.7-flash" | "gemini-2.5-pro" | "gemini-2.5-flash")
    {
        format!("{GOOGLE}/gemini-3.5-flash-lite")
    } else {
        format!("{provider}/{model}")
    }
}

pub const TRANSCRIPTION_LANGUAGE_OPTIONS: &[(&str, &str)] = &[
    ("af", "Afrikaans"),
    ("ar", "Arabic"),
    ("hy", "Armenian"),
    ("az", "Azerbaijani"),
    ("be", "Belarusian"),
    ("bs", "Bosnian"),
    ("bg", "Bulgarian"),
    ("ca", "Catalan"),
    ("zh", "Chinese"),
    ("hr", "Croatian"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("en", "English"),
    ("et", "Estonian"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("gl", "Galician"),
    ("de", "German"),
    ("el", "Greek"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hu", "Hungarian"),
    ("is", "Icelandic"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("kn", "Kannada"),
    ("kk", "Kazakh"),
    ("ko", "Korean"),
    ("lv", "Latvian"),
    ("lt", "Lithuanian"),
    ("mk", "Macedonian"),
    ("ms", "Malay"),
    ("mr", "Marathi"),
    ("mi", "Maori"),
    ("ne", "Nepali"),
    ("no", "Norwegian"),
    ("fa", "Persian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sr", "Serbian"),
    ("sk", "Slovak"),
    ("sl", "Slovenian"),
    ("es", "Spanish"),
    ("sw", "Swahili"),
    ("sv", "Swedish"),
    ("tl", "Tagalog"),
    ("ta", "Tamil"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("ur", "Urdu"),
    ("vi", "Vietnamese"),
    ("cy", "Welsh"),
];

pub fn is_supported_transcription_language(code: &str) -> bool {
    TRANSCRIPTION_LANGUAGE_OPTIONS
        .iter()
        .any(|(candidate, _)| *candidate == code)
}

pub fn transcription_language_label(code: &str) -> &'static str {
    TRANSCRIPTION_LANGUAGE_OPTIONS
        .iter()
        .find_map(|(candidate, label)| (*candidate == code).then_some(*label))
        .unwrap_or("English")
}

impl PipelineConfig {
    pub fn key_for(&self, provider: &str) -> &str {
        if crate::api::custom::is_custom_id(provider) {
            return self
                .custom_keys
                .get(provider)
                .map(String::as_str)
                .unwrap_or("");
        }
        match provider {
            "openai" => &self.key_openai,
            "google" => &self.key_google,
            "assemblyai" => &self.key_assemblyai,
            "openrouter" => &self.key_openrouter,
            "xai" => &self.key_xai,
            "local" | APPLE_INTELLIGENCE => "",
            _ => &self.key_groq,
        }
    }

    pub fn key_for_request(&self, provider: &str) -> String {
        self.key_for_request_with(provider, crate::data::credentials::get)
    }

    fn key_for_request_with(
        &self,
        provider: &str,
        read_key: impl FnOnce(&str) -> String,
    ) -> String {
        let key = self.key_for(provider);
        if !key.is_empty() {
            return key.to_owned();
        }
        if provider == LOCAL || provider == APPLE_INTELLIGENCE {
            return String::new();
        }
        if self.custom_providers.iter().any(|p| p.id == provider && !p.requires_key) {
            return String::new();
        }
        if crate::api::custom::is_custom_id(provider)
            && !crate::api::custom::native_credentials_available()
        {
            return String::new();
        }
        read_key(provider)
    }

    pub fn provider_has_auth(&self, provider: &str) -> bool {
        self.provider_has_auth_with(provider, crate::data::credentials::has)
    }

    fn provider_has_auth_with(
        &self,
        provider: &str,
        credential_exists: impl FnOnce(&str) -> bool,
    ) -> bool {
        !self.key_for(provider).is_empty()
            || self
                .custom_providers
                .iter()
                .any(|p| p.id == provider && !p.requires_key)
            || (provider != LOCAL
                && provider != APPLE_INTELLIGENCE
                && self.allow_native_credential_lookup
                && (!crate::api::custom::is_custom_id(provider)
                    || crate::api::custom::native_credentials_available())
                && credential_exists(provider))
    }

    pub fn has_style_instructions(&self, profile: &str) -> bool {
        self.cleanup_intensity != "none"
            && [self.cleanup_intensity.as_str(), profile]
                .iter()
                .any(|key| {
                    self.style_prompt_instructions
                        .get(*key)
                        .is_some_and(|text| !text.trim().is_empty())
                })
    }

    pub fn cleanup_override(&self, profile: &str) -> Option<String> {
        let shared = self
            .advanced_model_ui
            .then_some(self.cleanup_prompt_override.as_str())
            .filter(|s| !s.trim().is_empty());
        let instruction = |key: &str| {
            self.style_prompt_instructions
                .get(key)
                .map(String::as_str)
                .filter(|s| !s.trim().is_empty())
        };
        if self.cleanup_intensity == "none" {
            return shared.map(str::to_string);
        }
        let cleanup = instruction(&self.cleanup_intensity);
        let tone = instruction(profile);
        if cleanup.is_none() && tone.is_none() {
            return shared.map(str::to_string);
        }
        Some(crate::api::prompts::with_style_instructions(
            shared, cleanup, tone,
        ))
    }
}

fn legacy_cleanup_prompt_override(store: &SettingsSnapshot) -> Option<String> {
    let mut entries: Vec<(String, String)> = store
        .get(CLEANUP_PROMPT_OVERRIDES)?
        .as_object()?
        .iter()
        .filter_map(|(key, value)| {
            let text = value.as_str()?;
            (!text.trim().is_empty()).then(|| (key.clone(), text.to_string()))
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    entries.into_iter().next().map(|(_, text)| text)
}

pub fn parse_model_id(id: &str) -> Option<(String, String)> {
    let mut parts = id.splitn(2, '/');
    let provider = parts.next()?.trim().to_lowercase();
    let model = parts.next()?.trim().to_string();
    if (PROVIDERS.contains(&provider.as_str()) || crate::api::custom::is_custom_id(&provider))
        && !model.is_empty()
    {
        Some((provider, model))
    } else {
        None
    }
}

pub fn load_pipeline_config(store: &SettingsSnapshot) -> PipelineConfig {
    let str_val = |key: &str| -> String {
        store
            .get(key)
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default()
    };
    let str_or = |key: &str, default: &str| -> String {
        let v = str_val(key);
        if v.is_empty() {
            default.into()
        } else {
            v
        }
    };
    let supported_or_default = |key: &str, default: &str, is_supported: fn(&str) -> bool| {
        let v = str_or(key, default);
        if is_supported(&v) {
            v
        } else {
            default.into()
        }
    };
    let language_or_default = |key: &str, default: &str| -> String {
        let v = str_or(key, default);
        if is_supported_transcription_language(&v) {
            v
        } else {
            default.into()
        }
    };
    let parse_string_array = |key: &str| -> Vec<String> {
        store
            .get(key)
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
            .into_iter()
            .filter_map(|v| v.as_str().map(str::trim).map(String::from))
            .filter(|v| !v.is_empty())
            .collect()
    };
    let transcription_provider = str_or(TRANSCRIPTION_PROVIDER, GROQ);
    let cleanup_provider = str_or(CLEANUP_PROVIDER, GROQ);
    let legacy_transcription_model = str_or(
        TRANSCRIPTION_MODEL,
        &format!("{}/{}", GROQ, default_transcription_model_for(GROQ)),
    );
    let legacy_cleanup_model = str_or(
        CLEANUP_MODEL,
        &format!("{}/{}", GROQ, default_cleanup_model_for(GROQ)),
    );

    let transcription_default_from_new = str_val(TRANSCRIPTION_DEFAULT_MODEL);
    let cleanup_default_from_new = str_val(CLEANUP_DEFAULT_MODEL);

    let resolve_default =
        |new_val: &str, legacy_val: &str, provider: &str, default_fn: fn(&str) -> &'static str| {
            parse_model_id(new_val)
                .or_else(|| parse_model_id(legacy_val))
                .map(|(p, m)| migrate_deprecated_model_id(&format!("{p}/{m}")))
                .unwrap_or_else(|| format!("{provider}/{}", default_fn(provider)))
        };

    let transcription_default_model = migrate_deprecated_transcription_model_id(&resolve_default(
        &transcription_default_from_new,
        &legacy_transcription_model,
        &transcription_provider,
        default_transcription_model_for,
    ));

    let cleanup_default_model = migrate_deprecated_cleanup_model_id(&resolve_default(
        &cleanup_default_from_new,
        &legacy_cleanup_model,
        &cleanup_provider,
        default_cleanup_model_for,
    ));

    let saved_transcription_fallbacks = parse_string_array(TRANSCRIPTION_FALLBACK_MODELS);
    let mut transcription_fallback_models = Vec::<String>::new();
    for id in &saved_transcription_fallbacks {
        let id = migrate_deprecated_transcription_model_id(id);
        if id != transcription_default_model && !transcription_fallback_models.contains(&id) {
            transcription_fallback_models.push(id);
        }
    }
    // Comparing needs two different models. When both picks became the same one,
    // it is off, so dictation does not report a missing second model every time.
    let only_duplicates =
        !saved_transcription_fallbacks.is_empty() && transcription_fallback_models.is_empty();
    let dual_transcription_enabled = !only_duplicates
        && store
            .get(DUAL_TRANSCRIPTION_ENABLED)
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
    let cleanup_fallback_models = parse_string_array(CLEANUP_FALLBACK_MODELS)
        .into_iter()
        .map(|id| migrate_deprecated_cleanup_model_id(&id))
        .collect();
    let cleanup_prompt_override = store
        .get(CLEANUP_PROMPT_OVERRIDE)
        .and_then(|v| v.as_str().map(String::from))
        .or_else(|| legacy_cleanup_prompt_override(store))
        .unwrap_or_default();

    let custom_providers = crate::api::custom::parse_stored(store.get(CUSTOM_PROVIDERS));
    PipelineConfig {
        speech_vocabulary: Default::default(),
        transcription_provider,
        transcription_language: language_or_default(TRANSCRIPTION_LANGUAGE, "en"),
        cleanup_provider,
        transcription_default_model,
        cleanup_default_model,
        transcription_fallback_models,
        dual_transcription_enabled,
        cleanup_fallback_models,
        cleanup_enabled: store
            .get(CLEANUP_ENABLED)
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        cleanup_cache_enabled: store
            .get(CLEANUP_CACHE_ENABLED)
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        voice_commands_enabled: store
            .get(VOICE_COMMANDS_ENABLED)
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        key_groq: String::new(),
        key_openai: String::new(),
        key_google: String::new(),
        key_assemblyai: String::new(),
        key_openrouter: String::new(),
        key_xai: String::new(),
        custom_providers,
        custom_keys: Default::default(),
        allow_native_credential_lookup: true,
        default_tone: supported_or_default(DEFAULT_TONE, "casual", is_supported_default_tone),
        cleanup_intensity: supported_or_default(
            CLEANUP_INTENSITY,
            "medium",
            is_supported_cleanup_intensity,
        ),
        auto_learn_enabled: store
            .get(AUTO_LEARN_ENABLED)
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        contextual_formatting_enabled: store
            .get(CONTEXTUAL_FORMATTING)
            .and_then(|v| v.as_bool())
            .unwrap_or(true),
        paste_in_chunks: false,
        t3_skill_catalog: None,
        caps_lock_uppercase_enabled: store
            .get(CAPS_LOCK_UPPERCASE)
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        clipboard_phrase_enabled: store
            .get(CLIPBOARD_PHRASE_ENABLED)
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        clipboard_phrase: store
            .get(CLIPBOARD_PHRASE)
            .and_then(|v| v.as_str())
            .map(normalize_clipboard_phrase)
            .filter(|v| is_valid_clipboard_phrase(v))
            .unwrap_or_else(|| DEFAULT_CLIPBOARD_PHRASE.to_string()),
        send_phrase_enabled: SEND_PHRASE_SUPPORTED
            && store
                .get(SEND_PHRASE_ENABLED)
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        send_phrase: store
            .get(SEND_PHRASE)
            .and_then(|v| v.as_str())
            .map(normalize_clipboard_phrase)
            .filter(|v| is_valid_send_phrase(v))
            .unwrap_or_else(|| DEFAULT_SEND_PHRASE.to_string()),
        advanced_model_ui: store
            .get(ADVANCED_MODEL_UI)
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
        cleanup_prompt_override,
        style_prompt_instructions: store
            .get(STYLE_PROMPT_INSTRUCTIONS)
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default(),
        local_model_memory_policy: supported_or_default(
            LOCAL_MODEL_MEMORY_POLICY,
            "unload_after_5m",
            is_supported_local_model_memory_policy,
        ),
    }
}

#[cfg(test)]
mod credential_access_tests {
    use super::*;

    #[test]
    fn locked_provider_is_available_without_reading_its_secret_until_request() {
        let mut config = PipelineConfig::default();
        config.allow_native_credential_lookup = true;
        let mut status_provider = String::new();
        assert!(config.provider_has_auth_with("openai", |provider| {
            status_provider = provider.to_owned();
            true
        }));
        assert_eq!(status_provider, "openai");

        let mut requested_provider = String::new();
        let key = config.key_for_request_with("openai", |provider| {
            requested_provider = provider.to_owned();
            "synthetic-key".to_owned()
        });
        assert_eq!(key, "synthetic-key");
        assert_eq!(requested_provider, "openai");
    }

    #[test]
    fn local_provider_does_not_read_a_credential() {
        let config = PipelineConfig::default();
        let key = config.key_for_request_with(LOCAL, |_| panic!("local provider has no key"));
        assert!(key.is_empty());
    }

    #[test]
    fn settings_config_contains_no_provider_secrets() {
        let config = load_pipeline_config(&SettingsSnapshot::from_pairs([]));
        assert!(config.key_groq.is_empty());
        assert!(config.key_openai.is_empty());
        assert!(config.key_google.is_empty());
        assert!(config.key_assemblyai.is_empty());
        assert!(config.key_openrouter.is_empty());
        assert!(config.key_xai.is_empty());
        assert!(config.custom_keys.is_empty());
    }
}

pub fn normalize_clipboard_phrase(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn is_valid_clipboard_phrase(value: &str) -> bool {
    let count = value.chars().count();
    (5..=80).contains(&count) && value.chars().any(char::is_alphanumeric)
}

/// Android has no Enter that every app reads as Enter, so the phrase is ordinary text there.
pub const SEND_PHRASE_SUPPORTED: bool = cfg!(desktop);

pub fn is_valid_send_phrase(value: &str) -> bool {
    value.chars().count() <= 80 && value.chars().any(char::is_alphanumeric)
}

pub const DEFAULT_MIC_GAIN: f32 = 3.5;
pub const DEFAULT_ANDROID_MIC_GAIN: f32 = 4.5;

pub const fn default_mic_gain() -> f32 {
    if cfg!(target_os = "android") {
        DEFAULT_ANDROID_MIC_GAIN
    } else {
        DEFAULT_MIC_GAIN
    }
}
pub const MIN_MIC_GAIN: f32 = 1.0;
pub const MAX_MIC_GAIN: f32 = 8.0;
pub const DEFAULT_SOUND_EFFECTS_VOLUME: f32 = 1.0;

pub struct AudioConfig {
    pub device: Option<String>,
    pub noise_reduction: bool,
    pub nvidia_reuse_enabled: bool,
    pub nvidia_reuse_realtime_enabled: bool,
    pub echo_cancellation: bool,
    #[cfg(target_os = "linux")]
    pub duck_audio: bool,
    #[cfg(target_os = "linux")]
    pub duck_target: u8,
    #[cfg(target_os = "linux")]
    pub duck_fade_down_ms: u64,
    #[cfg(target_os = "linux")]
    pub duck_fade_up_ms: u64,
    #[cfg(target_os = "linux")]
    pub duck_fade_up_smooth: bool,
    pub mic_gain: f32,
    pub mute_audio: bool,
    pub exclusive_mic: bool,
    pub pause_media_during_dictation: bool,
    pub sound_effects_volume: f32,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            device: None,
            noise_reduction: true,
            nvidia_reuse_enabled: false,
            nvidia_reuse_realtime_enabled: false,
            echo_cancellation: false,
            #[cfg(target_os = "linux")]
            duck_audio: false,
            #[cfg(target_os = "linux")]
            duck_target: 25,
            #[cfg(target_os = "linux")]
            duck_fade_down_ms: 250,
            #[cfg(target_os = "linux")]
            duck_fade_up_ms: 150,
            #[cfg(target_os = "linux")]
            duck_fade_up_smooth: true,
            mic_gain: default_mic_gain(),
            mute_audio: false,
            exclusive_mic: false,
            pause_media_during_dictation: false,
            sound_effects_volume: DEFAULT_SOUND_EFFECTS_VOLUME,
        }
    }
}

pub fn load_audio_config(store: &SettingsSnapshot) -> AudioConfig {
    let device = store
        .get(MICROPHONE_DEVICE)
        .and_then(|v| v.as_str().map(String::from));
    let noise_reduction = store
        .get(NOISE_REDUCTION)
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let echo_cancellation = store.get(ECHO_CANCELLATION)
        .and_then(|v| v.as_bool()).unwrap_or(false);
    #[cfg(target_os = "linux")]
    let duck_audio = store.get(DUCK_AUDIO).and_then(|v| v.as_bool()).unwrap_or(false);
    #[cfg(target_os = "linux")]
    let duck_target = store.get(DUCK_TARGET).and_then(|v| v.as_u64()).unwrap_or(25).min(100) as u8;
    #[cfg(target_os = "linux")]
    let duck_fade_down_ms = store.get(DUCK_FADE_DOWN_MS).and_then(|v| v.as_u64()).unwrap_or(250).min(5000);
    #[cfg(target_os = "linux")]
    let duck_fade_up_ms = store.get(DUCK_FADE_UP_MS).and_then(|v| v.as_u64()).unwrap_or(150).min(5000);
    #[cfg(target_os = "linux")]
    let duck_fade_up_smooth = store.get(DUCK_FADE_UP_CURVE).and_then(|v| v.as_str()).unwrap_or("smooth") != "linear";
    let mic_gain = store
        .get(MIC_GAIN)
        .and_then(|v| v.as_f64())
        .map(|v| v as f32)
        .unwrap_or(default_mic_gain())
        .clamp(MIN_MIC_GAIN, MAX_MIC_GAIN);
    let mute_audio = store
        .get(MUTE_AUDIO)
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let exclusive_mic = store
        .get(EXCLUSIVE_MIC)
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let pause_media_during_dictation = store
        .get(PAUSE_MEDIA_DURING_DICTATION)
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let sound_effects_volume = store
        .get(SOUND_EFFECTS_VOLUME)
        .and_then(|v| v.as_f64())
        .map(|v| (v as f32 / 100.0).clamp(0.0, 1.0))
        .or_else(|| {
            store
                .get(PLAY_START_STOP_SOUNDS)
                .and_then(|v| v.as_bool())
                .map(|enabled| if enabled { 1.0 } else { 0.0 })
        })
        .unwrap_or(DEFAULT_SOUND_EFFECTS_VOLUME);

    AudioConfig {
        device,
        noise_reduction,
        nvidia_reuse_enabled: store.get(NVIDIA_REUSE_ENABLED).and_then(|v| v.as_bool()).unwrap_or(false),
        nvidia_reuse_realtime_enabled: store.get(NVIDIA_REUSE_REALTIME_ENABLED).and_then(|v| v.as_bool()).unwrap_or(false),
        echo_cancellation,
        #[cfg(target_os = "linux")]
        duck_audio,
        #[cfg(target_os = "linux")]
        duck_target,
        #[cfg(target_os = "linux")]
        duck_fade_down_ms,
        #[cfg(target_os = "linux")]
        duck_fade_up_ms,
        #[cfg(target_os = "linux")]
        duck_fade_up_smooth,
        mic_gain,
        mute_audio,
        exclusive_mic,
        pause_media_during_dictation,
        sound_effects_volume,
    }
}
