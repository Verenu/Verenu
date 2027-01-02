use super::*;

mod api_keys;
mod custom_providers;
mod model_catalog;
mod import_export;
mod prompts;

#[cfg(test)]
mod secondary_shortcut_tests {
    use super::*;

    #[test]
    fn secondary_shortcuts_accept_single_keys_and_remain_device_local() {
        for key in [store::LINUX_CANCEL_KEY, store::LINUX_HANDSFREE_KEY] {
            for code in ["Escape", "Space", "F8", "ArrowUp", "KeyK"] {
                assert!(validate_setting(key, &serde_json::json!(code)).is_ok());
            }
            for value in [serde_json::json!("Ctrl+F8"), serde_json::json!("MetaLeft"),
                serde_json::json!(["F8"]), serde_json::Value::Null] {
                assert!(validate_setting(key, &value).is_err());
            }
            assert!(!SETTING_SPECS.iter().find(|spec| spec.key == key).unwrap().exportable);
            assert!(!crate::sync::engine::SYNCABLE_SETTINGS.contains(&key));
        }
    }
}

pub use api_keys::*;
pub use custom_providers::*;
pub use model_catalog::*;
pub use import_export::*;
pub(crate) use import_export::{import_sync_receipt, validate_totals};
pub use prompts::*;

const CLEANUP_PROMPT_OVERRIDE_CHAR_LIMIT: usize = 20_000;

pub(crate) fn github_identity_changed(current: Option<&str>, next: &str) -> bool {
    current.is_none_or(|current| !current.eq_ignore_ascii_case(next))
}

fn check_expected_settings(current: &store::SettingsSnapshot, expected: &serde_json::Map<String, serde_json::Value>) -> Result<(), String> {
    if expected.iter().any(|(key, value)| current.get(key).unwrap_or(&serde_json::Value::Null) != value) {
        return Err("Settings changed while you were editing. Reload them before saving.".into());
    }
    Ok(())
}

fn save_github_username(
    settings: &store::SettingsHandle,
    value: serde_json::Value,
) -> Result<(), String> {
    let current = settings
        .get(store::GITHUB_USERNAME)
        .and_then(|value| value.as_str().map(str::to_owned));
    let changed =
        github_identity_changed(current.as_deref(), value.as_str().unwrap_or_default());
    if changed {
        crate::commands::github::invalidate_github_refresh_owner();
        settings.save_values(std::iter::once((store::GITHUB_USERNAME, value)).chain(crate::github_login::with_new_username(settings)))
    } else {
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum SettingKind {
    Provider,
    CustomProviders,
    TranscriptionLanguage,
    StringOrNull,
    DefaultTone,
    CleanupIntensity,
    HistoryRetention,
    GithubUsername,
    LocalModelMemoryPolicy,
    InterfaceFont,
    ModelSelectionMode,
    ModelPicker,
    ModelMap,
    StringArray,
    CleanupPromptOverride,
    StylePromptInstructions,
    ProviderModelCache,
    AppearanceMode,
    AccentColor,
    CustomTheme,
    CustomThemes,
    PillEdge,
    AndroidPillPosition,
    AndroidPillDockPosition,
    SetupProgress,
    Bool,
    MicGain,
    SoundEffectsVolume,
    DuckTarget,
    DuckFadeMs,
    DuckCurve,
    AppMappings,
    Hotkey,
    ClipboardPhrase,
    SendPhrase,
    SubAppChord,
    ControlKey,
}

#[derive(Clone, Copy)]
pub struct SettingSpec {
    key: &'static str,
    kind: SettingKind,
    readable: bool,
    exportable: bool,
}

macro_rules! setting_specs {
    ($($key:ident: $kind:ident = $exportable:literal),* $(,)?) => {
        const SETTING_SPECS: &[SettingSpec] = &[$(
            SettingSpec { key: store::$key, kind: SettingKind::$kind, readable: true, exportable: $exportable },
        )*];
    };
}

setting_specs! {
    VOICE_COMMANDS_ENABLED: Bool = true,
    CUSTOM_PROVIDERS: CustomProviders = true,
    TRANSCRIPTION_PROVIDER: Provider = true,
    TRANSCRIPTION_LANGUAGE: TranscriptionLanguage = true,
    CLEANUP_PROVIDER: Provider = true,
    MODEL_SELECTION_MODE: ModelSelectionMode = true,
    MODEL_PICKER: ModelPicker = true,
    TRANSCRIPTION_MODEL: StringOrNull = true,
    CLEANUP_MODEL: StringOrNull = true,
    TRANSCRIPTION_MODELS_BY_PROVIDER: ModelMap = true,
    CLEANUP_MODELS_BY_PROVIDER: ModelMap = true,
    TRANSCRIPTION_DEFAULT_MODEL: StringOrNull = true,
    CLEANUP_DEFAULT_MODEL: StringOrNull = true,
    TRANSCRIPTION_FALLBACK_MODELS: StringArray = true,
    DUAL_TRANSCRIPTION_ENABLED: Bool = true,
    CLEANUP_FALLBACK_MODELS: StringArray = true,
    CLEANUP_ENABLED: Bool = true,
    CLEANUP_CACHE_ENABLED: Bool = true,
    HOTKEY: Hotkey = false,
    SUB_APP_CAPTURE_HOTKEY: SubAppChord = false,
    LINUX_CANCEL_KEY: ControlKey = false,
    LINUX_HANDSFREE_KEY: ControlKey = false,
    MICROPHONE_DEVICE: StringOrNull = false,
    DEFAULT_TONE: DefaultTone = true,
    CLEANUP_INTENSITY: CleanupIntensity = true,
    APP_MAPPINGS: AppMappings = true,
    NOISE_REDUCTION: Bool = true,
    NVIDIA_REUSE_ENABLED: Bool = false,
    NVIDIA_REUSE_REALTIME_ENABLED: Bool = false,
    ECHO_CANCELLATION: Bool = true,
    DUCK_AUDIO: Bool = true,
    DUCK_TARGET: DuckTarget = true,
    DUCK_FADE_DOWN_MS: DuckFadeMs = true,
    DUCK_FADE_UP_MS: DuckFadeMs = true,
    DUCK_FADE_DOWN_CURVE: DuckCurve = true,
    DUCK_FADE_UP_CURVE: DuckCurve = true,
    MUTE_AUDIO: Bool = true,
    MIC_MUTE_BUTTON_DICTATION: Bool = true,
    EXCLUSIVE_MIC: Bool = true,
    PAUSE_MEDIA_DURING_DICTATION: Bool = true,
    MIC_GAIN: MicGain = false,
    PLAY_START_STOP_SOUNDS: Bool = true,
    SOUND_EFFECTS_VOLUME: SoundEffectsVolume = true,
    SETUP_COMPLETE: Bool = false,
    SETUP_PROGRESS: SetupProgress = false,
    AUTO_LEARN_ENABLED: Bool = true,
    AUTO_LEARN_EVENT_MODE: Bool = true,
    CONTEXTUAL_CAPS: Bool = true,
    AUTO_SPACING: Bool = true,
    CONTEXTUAL_FORMATTING: Bool = true,
    APPEARANCE_MODE: AppearanceMode = true,
    ACCENT_COLOR: AccentColor = true,
    CUSTOM_THEME: CustomTheme = true,
    CUSTOM_THEMES: CustomThemes = true,
    INTERFACE_FONT: InterfaceFont = true,
    NIGHTLY_ART_ENABLED: Bool = true,
    PILL_EDGE: PillEdge = true,
    WEB_PILL: Bool = true,
    ANDROID_PILL_POSITION: AndroidPillPosition = true,
    ANDROID_PILL_DOCK_POSITION: AndroidPillDockPosition = true,
    ANDROID_PILL_COVER_KEYBOARD_MIC: Bool = true,
    ANDROID_PILL_HIDE_OFFLINE: Bool = true,
    FORCE_SETUP_ON_LAUNCH: Bool = false,
    RUIN_ACCESSIBILITY: Bool = false,
    DEV_MODE_ON_STARTUP: Bool = true,
    DICTATION_ARCHIVE_ENABLED: Bool = false,
    DICTATION_ARCHIVE_AUDIO_ENABLED: Bool = false,
    ADVANCED_MODEL_UI: Bool = true,
    CLEANUP_PROMPT_OVERRIDE: CleanupPromptOverride = true,
    STYLE_PROMPT_INSTRUCTIONS: StylePromptInstructions = true,
    UPDATE_DISMISSED_VERSION: StringOrNull = false,
    UPDATE_NOTIFIED_VERSION: StringOrNull = false,
    LAST_SEEN_VERSION: StringOrNull = false,
    GROUP_SUGGESTION_DONE: Bool = true,
    GROUP_SUGGESTION_SHOWN_AT: StringOrNull = false,
    BETA_UPDATES_ENABLED: Bool = true,
    ANALYTICS_ENABLED: Bool = true,
    VERENU_SERVICE_CHECKS_ENABLED: Bool = true,
    MODEL_DETAILS_ONLINE: Bool = true,
    LOCAL_MODEL_DOWNLOADS_ENABLED: Bool = true,
    HISTORY_RETENTION: HistoryRetention = true,
    GITHUB_USERNAME: GithubUsername = false,
    LOCAL_MODEL_MEMORY_POLICY: LocalModelMemoryPolicy = true,
    AUTOSTART_ENABLED: Bool = false,
    CAPS_LOCK_UPPERCASE: Bool = true,
    CLIPBOARD_PHRASE_ENABLED: Bool = true,
    CLIPBOARD_PHRASE: ClipboardPhrase = true,
    SEND_PHRASE_ENABLED: Bool = true,
    SEND_PHRASE: SendPhrase = true,
    LEGACY_FEATURES_ENABLED: Bool = true,
    SYNC_ENABLED: Bool = false,
    SYNC_MUTING_ENABLED: Bool = false,
    SYNC_MUTE_ALLOWED: Bool = false,
    SYNC_PAUSE_MEDIA: Bool = false,
    PROVIDER_MODEL_CACHE: ProviderModelCache = false,
}

fn spec_for(key: &str) -> Option<&'static SettingSpec> {
    SETTING_SPECS.iter().find(|spec| spec.key == key)
}

pub(crate) fn agent_setting_schema(key: &str) -> Option<serde_json::Value> {
    use serde_json::json;
    let spec = spec_for(key)?;
    Some(match spec.kind {
        SettingKind::Bool => json!({"type": "boolean"}),
        SettingKind::StringOrNull => json!({"type": ["string", "null"]}),
        SettingKind::MicGain => json!({"type": "number", "minimum": 1, "maximum": 8}),
        SettingKind::SoundEffectsVolume => json!({"type": "number", "minimum": 0, "maximum": 100}),
        SettingKind::HistoryRetention => json!({"type": "string", "enum": store::HISTORY_RETENTION_OPTIONS, "description": "Shortening retention immediately prunes older history."}),
        SettingKind::TranscriptionLanguage => json!({"type": "string", "enum": store::TRANSCRIPTION_LANGUAGE_OPTIONS.iter().map(|(code, _)| *code).collect::<Vec<_>>() }),
        SettingKind::CleanupPromptOverride => json!({"type": "string", "maxLength": CLEANUP_PROMPT_OVERRIDE_CHAR_LIMIT}),
        SettingKind::Provider => json!({"type": "string", "description": "A built-in provider or custom:<canonical UUID>", "built_in_values": store::PROVIDERS}),
        SettingKind::SendPhrase => json!({"type": "string", "minLength": 1, "maxLength": 80, "description": "Spoken at the end of a dictation, it is removed and Enter is pressed after the text has landed."}),
        SettingKind::DuckTarget => json!({"type":"integer", "minimum":0, "maximum":100}),
        SettingKind::DuckFadeMs => json!({"type":"integer", "minimum":0, "maximum":5000}),
        SettingKind::DuckCurve => json!({"enum":["linear", "smooth"]}),
        SettingKind::ModelSelectionMode => json!({"enum":["manual", "fastest", "balanced", "quality"]}),
        SettingKind::InterfaceFont => json!({"type":"string", "enum": store::INTERFACE_FONT_OPTIONS, "description": "The typeface used across the main window."}),
        SettingKind::PillEdge => json!({"type":"string", "enum": store::PILL_EDGE_OPTIONS, "description": "The screen edge the desktop dictation pill sits on."}),
        SettingKind::StringArray => json!({"type":"array", "items":{"type":"string", "minLength":1}}),
        SettingKind::ModelMap | SettingKind::StylePromptInstructions => json!({"type":"object", "description":"Validated by the native settings handler."}),
        _ => json!({"description":"Validated by the native settings handler; inspect the current value before editing."}),
    })
}

pub fn is_readable_setting_key(key: &str) -> bool {
    spec_for(key).is_some_and(|spec| spec.readable)
}

pub fn is_exportable_setting_key(key: &str) -> bool {
    spec_for(key).is_some_and(|spec| spec.exportable)
}

fn exportable_setting_keys() -> impl Iterator<Item = &'static str> {
    SETTING_SPECS
        .iter()
        .filter(|spec| spec.exportable)
        .map(|spec| spec.key)
}

fn is_saved_themes(value: &serde_json::Value) -> bool {
    use crate::system::omarchy_theme::{is_custom_theme, is_hex_color};
    let Some(themes) = value.as_array().filter(|themes| themes.len() <= 24) else {
        return false;
    };
    let mut ids = std::collections::HashSet::new();
    let mut names = std::collections::HashSet::new();
    themes.iter().all(|theme| {
        let Some(object) = theme.as_object() else { return false; };
        if object.len() != 4 || !object.keys().all(|key| matches!(key.as_str(), "id" | "name" | "palette" | "accent")) {
            return false;
        }
        let Some(id) = object.get("id").and_then(|v| v.as_str()) else { return false; };
        let Some(name) = object.get("name").and_then(|v| v.as_str()) else { return false; };
        !id.is_empty() && id.len() <= 64
            && id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
            && !name.trim().is_empty() && name.chars().count() <= 40 && name == name.trim()
            && ids.insert(id) && names.insert(name.to_lowercase())
            && object.get("palette").is_some_and(is_custom_theme)
            && object.get("accent").is_some_and(|v| v.is_null() || v.as_str().is_some_and(is_hex_color))
    })
}

pub fn validate_setting(key: &str, value: &serde_json::Value) -> Result<(), String> {
    let is_model_map = |v: &serde_json::Value| {
        let Some(obj) = v.as_object() else {
            return false;
        };
        obj.keys()
            .all(|k| store::PROVIDERS.contains(&k.as_str()) || crate::api::custom::is_custom_id(k))
            && obj.values().all(|val| {
                val.as_array().is_some_and(|arr| {
                    arr.iter()
                        .all(|x| x.as_str().is_some_and(|s| !s.trim().is_empty()))
                })
            })
    };
    let is_non_empty_string_array = |v: &serde_json::Value| {
        v.as_array().is_some_and(|arr| {
            arr.iter()
                .all(|x| x.as_str().is_some_and(|s| !s.trim().is_empty()))
        })
    };
    let is_cleanup_prompt_override = |v: &serde_json::Value| {
        v.as_str()
            .is_some_and(|text| text.chars().count() <= CLEANUP_PROMPT_OVERRIDE_CHAR_LIMIT)
    };
    let is_valid_app_mappings = |v: &serde_json::Value| {
        let Ok(mappings) = serde_json::from_value::<Vec<AppMapping>>(v.clone()) else {
            return false;
        };
        let mut seen = std::collections::HashSet::new();
        mappings.iter().all(|mapping| {
            let exe = mapping.exe.trim().to_lowercase();
            let profile = mapping.profile.trim();
            !exe.is_empty()
                && seen.insert(exe)
                && store::is_supported_default_tone(profile)
                && mapping
                    .cleanup_intensity
                    .as_deref()
                    .map(str::trim)
                    .is_none_or(|value| {
                        value.is_empty() || store::is_supported_cleanup_intensity(value)
                    })
        })
    };
    let is_provider_model_cache = |v: &serde_json::Value| {
        let Some(obj) = v.as_object() else {
            return false;
        };
        obj.iter().all(|(provider, entry)| {
            if !store::PROVIDERS.contains(&provider.as_str()) {
                return false;
            }
            let Some(entry) = entry.as_object() else {
                return false;
            };
            let string_array = |key: &str| {
                entry.get(key).is_some_and(|v| {
                    v.as_array()
                        .is_some_and(|arr| arr.iter().all(serde_json::Value::is_string))
                })
            };
            let finite_timestamp = |key: &str| {
                entry
                    .get(key)
                    .is_some_and(|v| v.as_f64().is_some_and(|n| n.is_finite() && n >= 0.0))
            };
            string_array("ids")
                && entry.get("metadata").is_none_or(|metadata| {
                    metadata.as_object().is_some_and(|models| models.len() <= 10000 && models.values().all(|model| {
                        model.as_object().is_some_and(|model| {
                            model.get("label").and_then(serde_json::Value::as_str).is_some_and(|label| label.len() <= 800)
                                && model.get("tasks").and_then(serde_json::Value::as_array).is_some_and(|tasks| tasks.len() <= 2 && tasks.iter().all(|task| matches!(task.as_str(), Some("transcription" | "cleanup"))))
                        })
                    }))
                })
                && entry.get("warning").is_none_or(|warning| warning.is_null() || warning.is_string())
                && string_array("everSeen")
                && finite_timestamp("lastSuccessAt")
                && finite_timestamp("lastAttemptAt")
                && entry
                    .get("lastError")
                    .is_some_and(|v| v.is_string() || v.is_null())
                && entry.get("missing").is_some_and(|missing| {
                    missing.as_object().is_some_and(|counters| {
                        counters.values().all(|counter| {
                            counter.as_object().is_some_and(|counter| {
                                counter.get("count").is_some_and(|c| c.as_u64().is_some())
                                    && counter.get("lastCountedAt").is_some_and(|t| {
                                        t.as_f64().is_some_and(|n| n.is_finite() && n >= 0.0)
                                    })
                            })
                        })
                    })
                })
        })
    };
    let Some(spec) = spec_for(key) else {
        return Err(format!("Invalid or unsupported setting: {key}"));
    };
    let valid = match spec.kind {
        SettingKind::Provider => value
            .as_str()
            .is_some_and(|v| store::PROVIDERS.contains(&v) || crate::api::custom::is_custom_id(v)),
        SettingKind::CustomProviders => crate::api::custom::normalize_list(value).is_ok(),
        SettingKind::TranscriptionLanguage => value
            .as_str()
            .is_some_and(store::is_supported_transcription_language),
        SettingKind::StringOrNull => value.is_string() || value.is_null(),
        SettingKind::DefaultTone => value.as_str().is_some_and(store::is_supported_default_tone),
        SettingKind::CleanupIntensity => value
            .as_str()
            .is_some_and(store::is_supported_cleanup_intensity),
        SettingKind::HistoryRetention => value
            .as_str()
            .is_some_and(store::is_supported_history_retention),
        SettingKind::GithubUsername => value
            .as_str()
            .is_some_and(|value| value.is_empty() || crate::api::github::valid_username(value)),
        SettingKind::LocalModelMemoryPolicy => value
            .as_str()
            .is_some_and(store::is_supported_local_model_memory_policy),
        SettingKind::InterfaceFont => value.as_str().is_some_and(store::is_supported_interface_font),
        SettingKind::ModelMap => is_model_map(value),
        SettingKind::ModelSelectionMode => value.as_str().is_some_and(|mode| matches!(mode, "manual" | "fastest" | "balanced" | "quality")),
        SettingKind::ModelPicker => is_model_picker(value),
        SettingKind::SubAppChord => value
            .as_str()
            .is_some_and(|v| crate::core::hotkey::chord::Chord::parse(v).is_some()),
        SettingKind::ControlKey => value.as_str().is_some_and(crate::core::hotkey::is_control_key),
        SettingKind::ClipboardPhrase => value
            .as_str()
            .map(store::normalize_clipboard_phrase)
            .is_some_and(|v| store::is_valid_clipboard_phrase(&v)),
        SettingKind::SendPhrase => value
            .as_str()
            .map(store::normalize_clipboard_phrase)
            .is_some_and(|v| store::is_valid_send_phrase(&v)),
        SettingKind::StringArray => is_non_empty_string_array(value),
        SettingKind::CleanupPromptOverride => is_cleanup_prompt_override(value),
        SettingKind::StylePromptInstructions => value.as_object().is_some_and(|map| {
            map.iter().all(|(key, value)| {
                matches!(
                    key.as_str(),
                    "light" | "medium" | "high" | "casual" | "formal" | "very_casual"
                ) && is_cleanup_prompt_override(value)
            })
        }),
        SettingKind::ProviderModelCache => is_provider_model_cache(value),
        SettingKind::AppearanceMode => value
            .as_str()
            .is_some_and(|v| matches!(v, "system" | "light" | "dark" | "omarchy" | "custom")),
        SettingKind::PillEdge => value.as_str().is_some_and(store::is_supported_pill_edge),
        SettingKind::AndroidPillPosition => value
            .as_str()
            .is_some_and(crate::android::is_android_pill_position),
        SettingKind::AndroidPillDockPosition => value
            .as_str()
            .is_some_and(crate::android::is_android_pill_dock_position),
        SettingKind::AccentColor => {
            value.is_null()
                || value
                    .as_str()
                    .is_some_and(crate::system::omarchy_theme::is_hex_color)
        }
        SettingKind::CustomTheme => {
            value.is_null() || crate::system::omarchy_theme::is_custom_theme(value)
        }
        SettingKind::CustomThemes => {
            value.is_null() || is_saved_themes(value)
        }
        SettingKind::SetupProgress => is_setup_progress(value),
        SettingKind::Bool => value.is_boolean(),
        SettingKind::MicGain => value.as_f64().is_some_and(|v| (1.0..=8.0).contains(&v)),
        SettingKind::SoundEffectsVolume => {
            value.as_f64().is_some_and(|v| (0.0..=100.0).contains(&v))
        }
        SettingKind::DuckTarget => value.as_u64().is_some_and(|v| v <= 100),
        SettingKind::DuckFadeMs => value.as_u64().is_some_and(|v| v <= 5000),
        SettingKind::DuckCurve => value.as_str().is_some_and(|v| matches!(v, "linear" | "smooth")),
        SettingKind::AppMappings => is_valid_app_mappings(value),
        SettingKind::Hotkey => value.as_array().is_some_and(|keys| {
            let codes: Option<Vec<String>> = keys
                .iter()
                .map(|key| key.as_str().map(String::from))
                .collect();
            codes.is_some_and(|codes| crate::core::hotkey::normalize_codes(&codes).is_ok())
        }),
    };

    if valid {
        Ok(())
    } else {
        Err(format!("Invalid or unsupported setting: {key}"))
    }
}

fn is_model_picker(value: &serde_json::Value) -> bool {
    if value.is_null() {
        return true;
    }
    let is_task = |name: &str| matches!(name, "transcription" | "cleanup");
    let is_model_list = |value: &serde_json::Value| value.as_array().is_some_and(|ids| {
        ids.len() <= 1000 && ids.iter().all(|id| id.as_str().is_some_and(|id| !id.trim().is_empty() && id.len() <= 300))
    });
    value.as_object().is_some_and(|map| {
        map.len() == 5 && map.iter().all(|(key, value)| match key.as_str() {
            "priority" => value.as_str().is_some_and(|v| matches!(v, "price" | "balanced" | "accuracy")),
            "picked" => value.as_array().is_some_and(|tasks| tasks.len() <= 2 && tasks.iter().all(|task| task.as_str().is_some_and(is_task))),
            "saved" | "on" | "off" => value.as_object().is_some_and(|tasks| {
                tasks.len() == 2 && tasks.iter().all(|(task, ids)| is_task(task) && is_model_list(ids))
            }),
            _ => false,
        })
    })
}

const SETUP_PROGRESS_MAX_STEP: u64 = 12;
/// Steps without a version were saved by the longer setup before it.
const SETUP_PROGRESS_VERSIONS: std::ops::RangeInclusive<u64> = 2..=3;

fn is_setup_progress(value: &serde_json::Value) -> bool {
    if value.is_null() {
        return true;
    }
    let Some(map) = value.as_object() else {
        return false;
    };
    map.iter().all(|(key, value)| match key.as_str() {
        "step" => value
            .as_u64()
            .is_some_and(|step| step <= SETUP_PROGRESS_MAX_STEP),
        "provider" => value.as_str().is_some_and(|v| store::PROVIDERS.contains(&v)),
        "version" => value.as_u64().is_some_and(|version| SETUP_PROGRESS_VERSIONS.contains(&version)),
        // The names of the speech models the user agreed to. Older setups saved only whether there was one.
        "downloading" => value.is_boolean() || value.as_array().is_some_and(|models| {
            models.len() <= 16 && models.iter().all(|model| model.as_str().is_some_and(|id| id.len() <= 64))
        }),
        _ => false,
    }) && map.contains_key("step")
}

#[cfg(test)]
mod setting_key_tests {
    use super::*;

    #[test]
    fn style_prompt_instructions_only_accept_editable_styles_and_bounded_text() {
        assert!(validate_setting(
            store::STYLE_PROMPT_INSTRUCTIONS,
            &serde_json::json!({"light": "Custom", "high": "", "formal": "Professional wording"})
        )
        .is_ok());
        for invalid in [
            serde_json::json!({"none": "Custom"}),
            serde_json::json!({"medium": false}),
            serde_json::json!({"medium": "x".repeat(20_001)}),
        ] {
            assert!(validate_setting(store::STYLE_PROMPT_INSTRUCTIONS, &invalid).is_err());
        }
    }

    #[test]
    fn hotkeys_accept_variable_length_and_legacy_single_key_settings() {
        for codes in [
            serde_json::json!(["F5"]),
            serde_json::json!(["F5", ""]),
            serde_json::json!(["ControlLeft", "AltLeft", "ShiftLeft", "MetaLeft", "KeyK"]),
        ] {
            assert!(validate_setting(store::HOTKEY, &codes).is_ok());
        }
        for codes in [
            serde_json::json!([]),
            serde_json::json!([""]),
            serde_json::json!(["ControlLeft", "ControlRight"]),
            serde_json::json!(["KeyK", "KeyK"]),
            serde_json::json!(["ControlLeft", "", "KeyK"]),
            serde_json::json!(["ControlLeft", 3]),
            serde_json::json!(["NoSuchKey"]),
        ] {
            assert!(validate_setting(store::HOTKEY, &codes).is_err());
        }
    }

    #[test]
    fn send_phrase_needs_words() {
        for phrase in ["okay, send it", "abschicken", "送信して", " ship  it "] {
            assert!(validate_setting(store::SEND_PHRASE, &serde_json::json!(phrase)).is_ok(), "{phrase}");
        }
        for phrase in ["", "   ", ",.!", &"x".repeat(81)] {
            assert!(validate_setting(store::SEND_PHRASE, &serde_json::json!(phrase)).is_err(), "{phrase}");
        }
        assert!(validate_setting(store::SEND_PHRASE, &serde_json::Value::Null).is_err());
    }

    #[test]
    fn local_model_maps_accept_all_picker_providers_and_reject_invalid_values() {
        let value = serde_json::json!({
            "groq": [], "openai": [], "google": [], "assemblyai": [],
            "openrouter": [], "xai": [], "local": ["qwen2.5-7b-instruct"]
        });
        for key in [
            store::TRANSCRIPTION_MODELS_BY_PROVIDER,
            store::CLEANUP_MODELS_BY_PROVIDER,
        ] {
            assert!(validate_setting(key, &value).is_ok());
            assert!(validate_setting(key, &serde_json::json!({"local": [""]})).is_err());
            assert!(validate_setting(key, &serde_json::json!({"unknown": ["model"]})).is_err());
        }
    }

    #[test]
    fn readable_settings_exclude_credential_keys() {
        assert!(is_readable_setting_key(store::APPEARANCE_MODE));
        assert!(!is_readable_setting_key(store::KEY_GROQ));
        assert!(!is_readable_setting_key(store::KEY_OPENAI));
        assert!(!is_readable_setting_key(store::KEY_GOOGLE));
    }

    #[test]
    fn exportable_settings_exclude_credential_keys() {
        assert!(is_exportable_setting_key(store::APP_MAPPINGS));
        assert!(!is_exportable_setting_key(store::KEY_GROQ));
        assert!(!is_exportable_setting_key(store::KEY_OPENAI));
        assert!(!is_exportable_setting_key(store::KEY_GOOGLE));
    }

    #[test]
    fn pause_media_during_dictation_is_boolean_setting() {
        assert!(is_readable_setting_key(store::PAUSE_MEDIA_DURING_DICTATION));
        assert!(is_exportable_setting_key(
            store::PAUSE_MEDIA_DURING_DICTATION
        ));
        assert!(validate_setting(
            store::PAUSE_MEDIA_DURING_DICTATION,
            &serde_json::json!(true)
        )
        .is_ok());
        assert!(validate_setting(
            store::PAUSE_MEDIA_DURING_DICTATION,
            &serde_json::json!("yes")
        )
        .is_err());
    }

    #[test]
    fn output_duck_settings_reject_invalid_values() {
        for value in [serde_json::json!(0), serde_json::json!(100)] {
            assert!(validate_setting(store::DUCK_TARGET, &value).is_ok());
        }
        for value in [serde_json::json!(-1), serde_json::json!(101), serde_json::json!(0.5)] {
            assert!(validate_setting(store::DUCK_TARGET, &value).is_err());
        }
        assert!(validate_setting(store::DUCK_FADE_DOWN_MS, &serde_json::json!(5000)).is_ok());
        assert!(validate_setting(store::DUCK_FADE_UP_MS, &serde_json::json!(5001)).is_err());
        assert!(validate_setting(store::DUCK_FADE_DOWN_CURVE, &serde_json::json!("smooth")).is_ok());
        assert!(validate_setting(store::DUCK_FADE_UP_CURVE, &serde_json::json!("unknown")).is_err());
    }

    #[test]
    fn sound_effects_volume_accepts_percent_range_only() {
        assert!(validate_setting(store::SOUND_EFFECTS_VOLUME, &serde_json::json!(0)).is_ok());
        assert!(validate_setting(store::SOUND_EFFECTS_VOLUME, &serde_json::json!(100)).is_ok());
        assert!(validate_setting(store::SOUND_EFFECTS_VOLUME, &serde_json::json!(-1)).is_err());
        assert!(validate_setting(store::SOUND_EFFECTS_VOLUME, &serde_json::json!(101)).is_err());
    }

    #[test]
    fn model_picker_accepts_only_its_own_shape() {
        let lists = serde_json::json!({"transcription": ["groq/whisper-large-v3"], "cleanup": []});
        let valid = serde_json::json!({"priority": "price", "picked": ["cleanup"], "saved": lists, "on": lists, "off": lists});
        assert!(validate_setting(store::MODEL_PICKER, &valid).is_ok());
        assert!(validate_setting(store::MODEL_PICKER, &serde_json::Value::Null).is_ok());
        for (key, value) in [
            ("priority", serde_json::json!("speed")),
            ("picked", serde_json::json!(["speech"])),
            ("saved", serde_json::json!({"transcription": []})),
            ("on", serde_json::json!({"transcription": [""], "cleanup": []})),
            ("off", serde_json::json!({"transcription": ["x".repeat(301)], "cleanup": []})),
            ("apiKey", serde_json::json!("secret")),
        ] {
            let mut invalid = valid.clone();
            invalid[key] = value;
            assert!(validate_setting(store::MODEL_PICKER, &invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn setup_progress_accepts_a_bounded_step_and_known_provider() {
        for valid in [
            serde_json::Value::Null,
            serde_json::json!({"step": 0}),
            serde_json::json!({"step": 4, "provider": "groq"}),
            serde_json::json!({"step": 12, "provider": "local"}),
            serde_json::json!({"version": 2, "step": 3, "provider": "groq"}),
            serde_json::json!({"version": 3, "step": 7, "provider": "groq"}),
            serde_json::json!({"version": 2, "step": 4, "provider": "local", "downloading": true}),
            serde_json::json!({"version": 2, "step": 4, "provider": "local", "downloading": ["parakeet-v3"]}),
        ] {
            assert!(validate_setting(store::SETUP_PROGRESS, &valid).is_ok(), "{valid}");
        }
        for invalid in [
            serde_json::json!({}),
            serde_json::json!({"provider": "groq"}),
            serde_json::json!({"step": 13}),
            serde_json::json!({"version": 4, "step": 1}),
            serde_json::json!({"version": 2, "step": 1, "downloading": "yes"}),
            serde_json::json!({"version": 2, "step": 1, "downloading": [3]}),
            serde_json::json!({"version": 2, "step": 1, "downloading": ["x".repeat(65)]}),
            serde_json::json!({"step": -1}),
            serde_json::json!({"step": 1.5}),
            serde_json::json!({"step": 2, "provider": "nope"}),
            serde_json::json!({"step": 2, "apiKey": "secret"}),
            serde_json::json!(3),
        ] {
            assert!(validate_setting(store::SETUP_PROGRESS, &invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn android_pill_dock_position_accepts_only_known_placements() {
        for position in crate::android::ANDROID_PILL_SCREEN_POSITIONS {
            assert!(
                validate_setting(store::ANDROID_PILL_DOCK_POSITION, &serde_json::json!(position))
                    .is_ok()
            );
        }
        for invalid in [
            serde_json::json!("keyboard-left"),
            serde_json::json!("floating"),
            serde_json::json!(3),
            serde_json::Value::Null,
        ] {
            assert!(validate_setting(store::ANDROID_PILL_DOCK_POSITION, &invalid).is_err());
        }
    }

    #[test]
    fn android_pill_position_accepts_only_known_placements() {
        for position in crate::android::ANDROID_PILL_POSITIONS {
            assert!(
                validate_setting(store::ANDROID_PILL_POSITION, &serde_json::json!(position)).is_ok()
            );
        }
        assert!(
            validate_setting(store::ANDROID_PILL_POSITION, &serde_json::json!("floating")).is_err()
        );
        assert!(validate_setting(store::ANDROID_PILL_POSITION, &serde_json::Value::Null).is_err());
    }

    #[test]
    fn pill_edge_accepts_only_screen_edges() {
        for edge in store::PILL_EDGE_OPTIONS {
            assert!(validate_setting(store::PILL_EDGE, &serde_json::json!(edge)).is_ok(), "{edge}");
        }
        for invalid in [serde_json::json!("center"), serde_json::Value::Null] {
            assert!(validate_setting(store::PILL_EDGE, &invalid).is_err());
        }
        assert!(is_exportable_setting_key(store::PILL_EDGE));
    }

    #[test]
    fn interface_font_accepts_only_known_typefaces() {
        for font in store::INTERFACE_FONT_OPTIONS {
            assert!(validate_setting(store::INTERFACE_FONT, &serde_json::json!(font)).is_ok(), "{font}");
        }
        assert!(validate_setting(store::INTERFACE_FONT, &serde_json::json!("comic")).is_err());
        assert!(validate_setting(store::INTERFACE_FONT, &serde_json::Value::Null).is_err());
        assert!(is_exportable_setting_key(store::INTERFACE_FONT));
    }

    #[test]
    fn accent_color_accepts_hex_or_default() {
        assert!(validate_setting(store::ACCENT_COLOR, &serde_json::json!("#4F7FD8")).is_ok());
        assert!(validate_setting(store::ACCENT_COLOR, &serde_json::Value::Null).is_ok());
        assert!(validate_setting(store::ACCENT_COLOR, &serde_json::json!("blue")).is_err());
        assert!(validate_setting(store::ACCENT_COLOR, &serde_json::json!("#1234")).is_err());
    }

    #[test]
    fn custom_theme_setting_and_mode_are_accepted() {
        let theme = serde_json::json!({"background": "#101315", "foreground": "#cacccc"});
        assert!(validate_setting(store::CUSTOM_THEME, &theme).is_ok());
        assert!(validate_setting(store::CUSTOM_THEME, &serde_json::Value::Null).is_ok());
        assert!(validate_setting(
            store::CUSTOM_THEME,
            &serde_json::json!({"background": "#101315"})
        )
        .is_err());
        assert!(validate_setting(store::APPEARANCE_MODE, &serde_json::json!("custom")).is_ok());
    }

    #[test]
    fn saved_themes_are_readable_exportable_and_validated() {
        let theme = serde_json::json!({
            "id": "t-night", "name": "Night",
            "palette": {"background": "#101315", "foreground": "#cacccc"},
            "accent": "#4f7fd8"
        });
        assert!(validate_setting(store::CUSTOM_THEMES, &serde_json::json!([theme.clone()])).is_ok());
        assert!(validate_setting(store::CUSTOM_THEMES, &serde_json::Value::Null).is_ok());
        assert!(validate_setting(store::CUSTOM_THEMES, &serde_json::json!([])).is_ok());
        assert!(validate_setting(store::CUSTOM_THEMES, &serde_json::json!([theme.clone(), theme.clone()])).is_err());
        assert!(validate_setting(store::CUSTOM_THEMES, &serde_json::json!(vec![theme.clone(); 25])).is_err());
        for (key, invalid) in [
            ("name", serde_json::json!(" ")),
            ("name", serde_json::json!("n".repeat(41))),
            ("id", serde_json::json!("invalid id")),
            ("accent", serde_json::json!("blue")),
            ("palette", serde_json::json!({"background": "#101315"})),
            ("extra", serde_json::json!(true)),
        ] {
            let mut next = theme.clone();
            next[key] = invalid;
            assert!(validate_setting(store::CUSTOM_THEMES, &serde_json::json!([next])).is_err(), "{key}");
        }
        let spec = SETTING_SPECS.iter().find(|spec| spec.key == store::CUSTOM_THEMES).unwrap();
        assert!(spec.readable && spec.exportable);
        assert!(!crate::sync::engine::SYNCABLE_SETTINGS.contains(&store::CUSTOM_THEMES));
    }
}

#[tauri::command]
pub fn set_storage_full_simulation(enabled: bool) -> Result<(), String> {
    store::set_storage_full_simulation(enabled);
    Ok(())
}

#[tauri::command]
pub fn get_storage_full_simulation() -> bool {
    store::storage_full_simulation_enabled()
}

const MODEL_KEYS: &[&str] = &[
        store::TRANSCRIPTION_MODELS_BY_PROVIDER, store::CLEANUP_MODELS_BY_PROVIDER,
        store::TRANSCRIPTION_DEFAULT_MODEL, store::CLEANUP_DEFAULT_MODEL,
        store::TRANSCRIPTION_FALLBACK_MODELS, store::CLEANUP_FALLBACK_MODELS,
        store::DUAL_TRANSCRIPTION_ENABLED, store::MODEL_SELECTION_MODE,
        store::TRANSCRIPTION_MODEL, store::CLEANUP_MODEL,
        store::TRANSCRIPTION_PROVIDER, store::CLEANUP_PROVIDER,
        store::CLEANUP_ENABLED,
];

const SETUP_KEYS: &[&str] = &[
    store::CLEANUP_INTENSITY, store::DEFAULT_TONE, store::CLEANUP_ENABLED,
    store::TRANSCRIPTION_PROVIDER, store::TRANSCRIPTION_MODEL, store::TRANSCRIPTION_DEFAULT_MODEL,
    store::TRANSCRIPTION_MODELS_BY_PROVIDER, store::TRANSCRIPTION_FALLBACK_MODELS,
    store::DUAL_TRANSCRIPTION_ENABLED, store::TRANSCRIPTION_LANGUAGE, store::CLEANUP_PROVIDER,
    store::CLEANUP_MODEL, store::CLEANUP_DEFAULT_MODEL, store::CLEANUP_MODELS_BY_PROVIDER,
    store::CLEANUP_FALLBACK_MODELS, store::APPEARANCE_MODE, store::MUTE_AUDIO,
    store::PAUSE_MEDIA_DURING_DICTATION, store::NOISE_REDUCTION, store::CONTEXTUAL_FORMATTING,
    store::CONTEXTUAL_CAPS, store::AUTO_SPACING, store::CAPS_LOCK_UPPERCASE, store::AUTO_LEARN_ENABLED,
];

const APPEARANCE_KEYS: &[&str] = &[
    store::APPEARANCE_MODE, store::ACCENT_COLOR, store::CUSTOM_THEME, store::CUSTOM_THEMES,
];

fn commit_model_settings(
    settings: &store::SettingsHandle,
    expected: serde_json::Map<String, serde_json::Value>,
    values: serde_json::Map<String, serde_json::Value>,
) -> Result<(), String> {
    let has_exactly = |keys: &[&str], and: &[&str]| {
        let count = keys.len() + and.len();
        values.len() == count && expected.len() == count
            && keys.iter().chain(and).all(|key| values.contains_key(*key) && expected.contains_key(*key))
    };
    // Only the desktop page knows the picker. The phone and a finished download save the models without it.
    let valid_keys = has_exactly(MODEL_KEYS, &[store::MODEL_PICKER])
        || [MODEL_KEYS, SETUP_KEYS, APPEARANCE_KEYS].iter().any(|keys| has_exactly(keys, &[]));
    if !valid_keys
    {
        return Err("Invalid model settings snapshot".into());
    }
    for (key, value) in &values {
        if expected.get(key) != Some(value) {
            validate_setting(key, value)?;
        }
    }
    if store::storage_full_simulation_enabled() {
        return Err(format!("{}: simulated settings write failure", store::STORAGE_FULL_ERROR));
    }
    settings.save_values_with_commit(values, |current| {
            if expected.iter().any(|(key, value)| {
                current.get(key).unwrap_or(&serde_json::Value::Null) != value
            }) {
                return Err("Settings changed while you were editing. Reload them before saving.".into());
            }
            Ok(())
    }, || Ok(())).map(|_| ())
}

#[cfg(test)]
mod model_settings_conflict_tests {
    use super::*;
    use serde_json::{json, Map, Value};

    #[test]
    fn appearance_batch_rejects_stale_library_without_partial_writes() {
        let path = std::env::temp_dir().join(format!("verenu-appearance-conflict-{}.json", uuid::Uuid::new_v4()));
        let settings = store::SettingsHandle::empty_for_test(path.clone());
        let expected: Map<String, Value> = APPEARANCE_KEYS.iter().map(|key| ((*key).into(), Value::Null)).collect();
        settings.save_values_with_commit([(store::CUSTOM_THEMES, json!([]))], |_| Ok(()), || Ok(())).unwrap();
        let mut values = expected.clone();
        values.insert(store::APPEARANCE_MODE.into(), json!("dark"));
        assert!(commit_model_settings(&settings, expected, values).is_err());
        assert_eq!(settings.get(store::APPEARANCE_MODE).unwrap_or(Value::Null), Value::Null);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn stale_agent_setting_snapshot_rejects_the_entire_coupled_write() {
        let path = std::env::temp_dir().join(format!("verenu-agent-setting-conflict-{}.json", uuid::Uuid::new_v4()));
        let settings = store::SettingsHandle::empty_for_test(path.clone());
        let keys = [store::CONTEXTUAL_FORMATTING, store::CONTEXTUAL_CAPS, store::AUTO_SPACING];
        let expected: Map<String, Value> = keys.iter().map(|key| ((*key).into(), Value::Null)).collect();
        settings.save_value(store::AUTO_SPACING, json!(false)).unwrap();
        let values = keys.iter().map(|key| ((*key).to_string(), json!(true)));
        assert!(settings.save_values_with_commit(values, |current| check_expected_settings(current, &expected), || Ok(())).is_err());
        assert_eq!(settings.get(store::CONTEXTUAL_FORMATTING), None);
        assert_eq!(settings.get(store::CONTEXTUAL_CAPS), None);
        assert_eq!(settings.get(store::AUTO_SPACING), Some(json!(false)));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn stale_model_snapshot_cannot_overwrite_a_concurrent_change() {
        let path = std::env::temp_dir().join(format!("verenu-model-conflict-{}.json", uuid::Uuid::new_v4()));
        let settings = store::SettingsHandle::empty_for_test(path.clone());
        let expected: Map<String, Value> = MODEL_KEYS.iter().map(|key| ((*key).into(), Value::Null)).collect();
        let values = json!({
            "transcription_models_by_provider": {}, "cleanup_models_by_provider": {},
            "transcription_default_model": "groq/whisper", "cleanup_default_model": "groq/model",
            "transcription_fallback_models": [], "cleanup_fallback_models": [],
            "dual_transcription_enabled": false, "model_selection_mode": "manual",
            "transcription_model": "groq/whisper", "cleanup_model": "groq/model",
            "transcription_provider": "groq", "cleanup_provider": "groq", "cleanup_enabled": true
        }).as_object().unwrap().clone();
        settings.save_value(store::TRANSCRIPTION_DEFAULT_MODEL, json!("openai/new-model")).unwrap();
        assert!(commit_model_settings(&settings, expected.clone(), values.clone()).is_err());
        assert_eq!(settings.get(store::TRANSCRIPTION_DEFAULT_MODEL), Some(json!("openai/new-model")));
        assert_eq!(settings.get(store::CLEANUP_DEFAULT_MODEL), None);
        let mut current = expected;
        current.insert(store::TRANSCRIPTION_DEFAULT_MODEL.into(), json!("openai/new-model"));
        settings.save_value(store::CLEANUP_ENABLED, json!(false)).unwrap();
        assert!(commit_model_settings(&settings, current.clone(), values.clone()).is_err());
        assert_eq!(settings.get(store::CLEANUP_ENABLED), Some(json!(false)));
        assert_eq!(settings.get(store::CLEANUP_DEFAULT_MODEL), None);
        current.insert(store::CLEANUP_ENABLED.into(), json!(false));
        commit_model_settings(&settings, current, values.clone()).unwrap();
        assert_eq!(settings.get(store::CLEANUP_DEFAULT_MODEL), Some(json!("groq/model")));

        // The desktop page saves its picker with the models it chose, or not at all.
        let picker = json!({
            "priority": "balanced", "picked": [], "saved": {"transcription": ["groq/whisper"], "cleanup": ["groq/model"]},
            "on": {"transcription": [], "cleanup": []}, "off": {"transcription": [], "cleanup": []}
        });
        let mut before = values.clone();
        before.insert(store::MODEL_PICKER.into(), Value::Null);
        let mut after = values;
        after.insert(store::MODEL_PICKER.into(), picker.clone());
        commit_model_settings(&settings, before.clone(), after.clone()).unwrap();
        assert_eq!(settings.get(store::MODEL_PICKER), Some(picker));
        after.insert(store::TRANSCRIPTION_DEFAULT_MODEL.into(), json!("groq/other"));
        assert!(commit_model_settings(&settings, before, after).is_err());
        assert_eq!(settings.get(store::TRANSCRIPTION_DEFAULT_MODEL), Some(json!("groq/whisper")));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn stale_setup_snapshot_preserves_concurrent_changes_and_never_partially_saves() {
        let path = std::env::temp_dir().join(format!("verenu-setup-conflict-{}.json", uuid::Uuid::new_v4()));
        let settings = store::SettingsHandle::empty_for_test(path.clone());
        let expected: Map<String, Value> = SETUP_KEYS.iter().map(|key| ((*key).into(), Value::Null)).collect();
        let values = json!({
            "cleanup_intensity": "rules", "default_tone": "casual", "cleanup_enabled": true,
            "transcription_provider": "groq", "transcription_model": "groq/whisper",
            "transcription_default_model": "groq/whisper", "transcription_models_by_provider": {},
            "transcription_fallback_models": [], "dual_transcription_enabled": false,
            "transcription_language": "en", "cleanup_provider": "groq", "cleanup_model": "groq/model",
            "cleanup_default_model": "groq/model", "cleanup_models_by_provider": {},
            "cleanup_fallback_models": [], "appearance_mode": "dark", "mute_audio": false,
            "pause_media_during_dictation": false, "noise_reduction": true,
            "contextual_formatting_enabled": true, "contextual_caps_enabled": true,
            "auto_spacing_enabled": true, "caps_lock_uppercase_enabled": true, "auto_learn_enabled": true
        }).as_object().unwrap().clone();
        settings.save_value(store::CLEANUP_ENABLED, json!(false)).unwrap();
        settings.save_value(store::TRANSCRIPTION_DEFAULT_MODEL, json!("openai/new-model")).unwrap();
        assert!(commit_model_settings(&settings, expected.clone(), values.clone()).is_err());
        assert_eq!(settings.get(store::CLEANUP_ENABLED), Some(json!(false)));
        assert_eq!(settings.get(store::TRANSCRIPTION_DEFAULT_MODEL), Some(json!("openai/new-model")));
        assert_eq!(settings.get(store::DEFAULT_TONE), None);
        let mut current = expected;
        current.insert(store::CLEANUP_ENABLED.into(), json!(false));
        current.insert(store::TRANSCRIPTION_DEFAULT_MODEL.into(), json!("openai/new-model"));
        commit_model_settings(&settings, current, values).unwrap();
        assert_eq!(settings.get(store::CLEANUP_INTENSITY), Some(json!("rules")));
        assert_eq!(settings.get(store::CONTEXTUAL_CAPS), Some(json!(true)));
        let _ = std::fs::remove_file(path);
    }
}

#[tauri::command]
pub async fn save_model_settings_if_unchanged(
    app: AppHandle,
    expected: serde_json::Map<String, serde_json::Value>,
    values: serde_json::Map<String, serde_json::Value>,
) -> Result<(), String> {
    let settings = store::settings_handle(&app)?;
    let keys: Vec<String> = values.keys().cloned().collect();
    let refresh_icons = keys.iter().any(|key| crate::app_tray::setting_updates_runtime_icons(key));
    #[cfg(target_os = "windows")]
    let refresh_titlebar = keys.iter().any(|key| key == store::APPEARANCE_MODE || key == store::CUSTOM_THEME);
    let settings_before = settings.snapshot().ok();
    run_blocking("save_model_settings_if_unchanged", move || {
        commit_model_settings(&settings, expected, values)
    }).await?;
    crate::analytics::settings_changed(&app, settings_before);
    let db = app.state::<DbHandle>().inner().clone();
    let stamped = run_blocking("save_model_settings_stamp", move || {
        let conn = db.lock().map_err(|_| "database lock poisoned".to_string())?;
        for key in keys {
            if crate::sync::engine::SYNCABLE_SETTINGS.contains(&key.as_str()) {
                if let Err(err) = crate::sync::engine::record_local_setting_change(&conn, &key) {
                    log::warn!("sync: failed to stamp setting change: {err}");
                }
            }
        }
        Ok(())
    }).await;
    if let Err(err) = stamped { log::warn!("sync: failed to stamp model settings: {err}"); }
    if let Some(manager) = app.try_state::<crate::sync::SyncManager>() { manager.mark_dirty(); }
    if refresh_icons { crate::apply_runtime_icons(&app, None); }
    #[cfg(target_os = "windows")]
    if refresh_titlebar { crate::system::windows_titlebar::refresh_for_app(&app); }
    Ok(())
}

#[tauri::command]
pub async fn save_setting(
    app: AppHandle,
    key: String,
    value: serde_json::Value,
) -> Result<(), String> {
    if key == store::SUB_APP_CAPTURE_HOTKEY {
        return save_sub_app_shortcut(app, value, None, false).await;
    }
    save_setting_inner(app, key, value, None).await
}

#[tauri::command]
pub async fn save_setting_if_unchanged(
    app: AppHandle,
    key: String,
    value: serde_json::Value,
    expected: serde_json::Map<String, serde_json::Value>,
) -> Result<(), String> {
    if key == store::SUB_APP_CAPTURE_HOTKEY {
        return save_sub_app_shortcut(app, value, Some(expected), false).await;
    }
    save_setting_inner(app, key, value, Some(expected)).await
}

pub(crate) async fn save_sub_app_shortcut_for_agent(app: AppHandle, value: serde_json::Value, expected: serde_json::Map<String, serde_json::Value>) -> Result<(), String> {
    save_sub_app_shortcut(app, value, Some(expected), true).await
}

async fn save_sub_app_shortcut(
    app: AppHandle,
    value: serde_json::Value,
    expected: Option<serde_json::Map<String, serde_json::Value>>,
    notify_agent: bool,
) -> Result<(), String> {
    tokio::spawn(async move {
        let _guard = super::system::HOTKEY_SETTINGS_LOCK.lock().await;
        validate_setting(store::SUB_APP_CAPTURE_HOTKEY, &value)?;
        if let Some(ref expected) = expected {
            if expected.len() != 1 || !expected.contains_key(store::SUB_APP_CAPTURE_HOTKEY) {
                return Err("Expected values must include every affected setting; use describe".into());
            }
        }
        let chord = value.as_str().and_then(crate::core::hotkey::chord::Chord::parse)
            .ok_or("Invalid sub-app shortcut")?;
        let settings = store::settings_handle(&app)?;
        run_blocking("save_sub_app_shortcut", move || {
            crate::core::hotkey::with_capture_transition_lock(|| {
                if crate::core::hotkey::capture_active() {
                    return Err("Finish recording the shortcut before changing the sub-app shortcut".into());
                }
                crate::core::hotkey::with_sub_app_shortcut_lock(|| commit_sub_app_shortcut(&settings, value, expected,
                || if crate::is_dev_session() { Ok(()) } else { crate::core::hotkey::set_sub_app_capture_chord(chord) },
            ))
            })
        }).await?;
        if notify_agent { let _ = app.emit("verenu:agent-settings-changed", vec![store::SUB_APP_CAPTURE_HOTKEY]); }
        Ok(())
    }).await.map_err(|e| format!("Sub-app shortcut transaction failed: {e}"))?
}

fn commit_sub_app_shortcut(
    settings: &store::SettingsHandle,
    value: serde_json::Value,
    expected: Option<serde_json::Map<String, serde_json::Value>>,
    apply: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    let chord = value.as_str().and_then(crate::core::hotkey::chord::Chord::parse)
        .ok_or("Invalid sub-app shortcut")?;
    if crate::core::hotkey::copy_last_conflicts(chord, cfg!(windows), cfg!(target_os = "macos")) {
        return Err("That shortcut is already assigned to copy last dictation. Choose another combination.".into());
    }
    settings.save_values_with_commit(
        [(store::SUB_APP_CAPTURE_HOTKEY, value)],
        |current| {
            let hotkey = current.get_cloned(store::HOTKEY)
                .and_then(|v| serde_json::from_value::<Vec<String>>(v).ok())
                .unwrap_or_else(|| if cfg!(target_os = "macos") {
                    vec!["AltLeft".into(), "Space".into()]
                } else {
                    vec!["ControlLeft".into(), "MetaLeft".into()]
                });
            if crate::core::hotkey::shortcut_conflicts(&hotkey, chord, cfg!(windows)) {
                return Err("That shortcut is already assigned to dictation. Choose another combination.".into());
            }
            if let Some(expected) = expected {
                if current.get_cloned(store::SUB_APP_CAPTURE_HOTKEY).unwrap_or(serde_json::Value::Null)
                    != expected[store::SUB_APP_CAPTURE_HOTKEY] {
                    return Err("Settings changed while you were editing. Reload them before saving.".into());
                }
            }
            Ok(())
        },
        apply,
    ).map(|_| ())
}

#[cfg(test)]
mod sub_app_shortcut_transaction_tests {
    use super::*;
    use serde_json::{json, Map, Value};

    #[test]
    fn stale_write_and_native_failure_preserve_saved_shortcut() {
        let path = std::env::temp_dir().join(format!("verenu-shortcut-{}.json", uuid::Uuid::new_v4()));
        let settings = store::SettingsHandle::empty_for_test(path.clone());
        settings.save_value(store::SUB_APP_CAPTURE_HOTKEY, json!("Ctrl+Alt+A")).unwrap();
        let expected: Map<String, Value> = [(store::SUB_APP_CAPTURE_HOTKEY.into(), json!("Ctrl+Alt+A"))].into_iter().collect();
        settings.save_value(store::SUB_APP_CAPTURE_HOTKEY, json!("Ctrl+Alt+B")).unwrap();
        let called = std::cell::Cell::new(false);
        assert!(commit_sub_app_shortcut(&settings, json!("Ctrl+Alt+D"), Some(expected), || {
            called.set(true);
            Ok(())
        }).is_err());
        assert!(!called.get());
        let current: Map<String, Value> = [(store::SUB_APP_CAPTURE_HOTKEY.into(), json!("Ctrl+Alt+B"))].into_iter().collect();
        assert!(commit_sub_app_shortcut(&settings, json!("Ctrl+Alt+D"), Some(current), || Err("registration failed".into())).is_err());
        assert_eq!(settings.get(store::SUB_APP_CAPTURE_HOTKEY), Some(json!("Ctrl+Alt+B")));
        let persisted: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(persisted[store::SUB_APP_CAPTURE_HOTKEY], json!("Ctrl+Alt+B"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn rejects_sub_app_shortcut_matching_dictation_before_native_change() {
        let path = std::env::temp_dir().join(format!("verenu-shortcut-{}.json", uuid::Uuid::new_v4()));
        let settings = store::SettingsHandle::empty_for_test(path.clone());
        settings.save_value(store::HOTKEY, json!(["ControlLeft", "AltRight", "KeyA"])).unwrap();
        let called = std::cell::Cell::new(false);
        assert!(commit_sub_app_shortcut(&settings, json!("Ctrl+Alt+A"), None, || {
            called.set(true);
            Ok(())
        }).is_err());
        assert!(!called.get());
        assert_eq!(settings.get(store::SUB_APP_CAPTURE_HOTKEY), None);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn rejects_copy_last_shortcut_before_native_change() {
        let path = std::env::temp_dir().join(format!("verenu-shortcut-{}.json", uuid::Uuid::new_v4()));
        let settings = store::SettingsHandle::empty_for_test(path.clone());
        let chord = if cfg!(target_os = "macos") { "Alt+Super+C" } else { "Ctrl+Alt+C" };
        let called = std::cell::Cell::new(false);
        assert!(commit_sub_app_shortcut(&settings, json!(chord), None, || {
            called.set(true);
            Ok(())
        }).is_err());
        assert!(!called.get());
        let _ = std::fs::remove_file(path);
    }
}

async fn save_setting_inner(
    app: AppHandle,
    key: String,
    mut value: serde_json::Value,
    expected: Option<serde_json::Map<String, serde_json::Value>>,
) -> Result<(), String> {
    validate_setting(&key, &value)?;
    let _consent = if needs_accepted_terms(&key, &value) {
        Some(crate::legal_consent::verenu_permit().await.map_err(|error| error.to_string())?)
    } else { None };
    if key == store::HOTKEY {
        let keys: Vec<String> = serde_json::from_value(value).map_err(|_| "Invalid hotkey value")?;
        return match expected {
            Some(expected) => {
                if expected.len() != 1 || !expected.contains_key(&key) {
                    return Err("Expected values must include every affected setting; use describe".into());
                }
                super::save_hotkey_if_unchanged(app, keys, expected[&key].clone()).await
            }
            None => super::save_hotkey(app, keys).await,
        };
    }
    if key == store::AUTOSTART_ENABLED {
        let enabled = value.as_bool().ok_or("Invalid autostart value")?;
        return match expected {
            Some(expected) => {
                if expected.len() != 1 || !expected.contains_key(&key) {
                    return Err("Expected values must include every affected setting; use describe".into());
                }
                super::set_autostart_if_unchanged(app, enabled, expected[&key].clone()).await
            }
            None => super::set_autostart(app, enabled).await,
        };
    }
    let disable_cleanup_cache = key == store::CLEANUP_CACHE_ENABLED && value == false;
    let enable_cleanup_cache = key == store::CLEANUP_CACHE_ENABLED && value == true;
    if key == store::CUSTOM_PROVIDERS {
        let providers = crate::api::custom::normalize_list(&value)?;
        value = serde_json::to_value(&providers)
            .map_err(|_| "Could not encode custom providers.".to_string())?;
    }
    let history_prune_days = if key == store::HISTORY_RETENTION {
        value.as_str().and_then(store::history_retention_days)
    } else {
        None
    };
    let sound_effects_volume = if key == store::SOUND_EFFECTS_VOLUME {
        value.as_f64().map(|volume| (volume as f32) / 100.0)
    } else {
        None
    };
    let ruin_accessibility = if key == store::RUIN_ACCESSIBILITY {
        value.as_bool()
    } else {
        None
    };
    let settings = store::settings_handle(&app)?;
    let settings_before = settings.snapshot().ok();
    let _cache_send_guard = if disable_cleanup_cache || enable_cleanup_cache {
        Some(crate::sync::engine::cleanup_cache_send_gate().write().await)
    } else {
        None
    };
    let credential_app = app.clone();
    let key_clone = key.clone();
    let archive_text_off = (value == false).then_some(key.as_str()).and_then(|key| match key {
        store::DICTATION_ARCHIVE_ENABLED => Some(true),
        store::DICTATION_ARCHIVE_AUDIO_ENABLED => Some(false),
        _ => None,
    });
    let local_downloads_setting = (key == store::LOCAL_MODEL_DOWNLOADS_ENABLED)
        .then(|| value.as_bool().unwrap_or(true));
    let save_result = run_blocking("save_setting", move || {
        if store::storage_full_simulation_enabled() {
            return Err(format!(
                "{}: simulated settings write failure",
                store::STORAGE_FULL_ERROR
            ));
        }
        if let Some(expected) = expected {
            let affected = if key_clone == store::CONTEXTUAL_FORMATTING {
                vec![store::CONTEXTUAL_FORMATTING, store::CONTEXTUAL_CAPS, store::AUTO_SPACING]
            } else if cfg!(target_os = "linux") && key_clone == store::DUCK_TARGET {
                vec![store::DUCK_TARGET, store::DUCK_AUDIO, store::MUTE_AUDIO]
            } else if cfg!(target_os = "linux") && key_clone == store::DUCK_AUDIO {
                vec![store::DUCK_AUDIO, store::MUTE_AUDIO]
            } else { vec![key_clone.as_str()] };
            if expected.len() != affected.len() || affected.iter().any(|key| !expected.contains_key(*key)) {
                return Err("Expected values must include every affected setting; use describe".into());
            }
            let providers = if key_clone == store::CUSTOM_PROVIDERS {
                Some(crate::api::custom::normalize_list(&value)?)
            } else { None };
            let github_changed = key_clone == store::GITHUB_USERNAME && github_identity_changed(
                expected.get(&key_clone).and_then(|v| v.as_str()), value.as_str().unwrap_or_default());
            let mut values: Vec<(String, serde_json::Value)> = affected.iter()
                .map(|key| ((*key).to_string(), if cfg!(target_os = "linux") && key_clone == store::DUCK_TARGET && *key == store::DUCK_AUDIO {
                    true.into()
                } else if cfg!(target_os = "linux") && (key_clone == store::DUCK_TARGET || key_clone == store::DUCK_AUDIO) && *key == store::MUTE_AUDIO {
                    false.into()
                } else { value.clone() })).collect();
            if github_changed { values.extend(crate::github_login::with_new_username(&settings).into_iter().map(|(key, value)| (key.to_owned(), value))); }
            let snapshot = settings.snapshot()?;
            let repairs = providers.as_ref().map(|providers| repairs_for_edited_providers(&snapshot, providers)).unwrap_or_default();
            values.extend(repairs.iter().cloned());
            settings.save_values_with_commit(values, |current| {
                check_expected_settings(current, &expected)?;
                check_repairs_current(&snapshot, current, &repairs)?;
                if let Some(providers) = &providers {
                    let before = crate::api::custom::parse_stored(current.get(store::CUSTOM_PROVIDERS));
                    if before.iter().any(|old| !providers.iter().any(|new| new.id == old.id)) {
                        return Err("Remove providers with delete_custom_provider so model selections are repaired".into());
                    }
                    clear_changed_custom_provider_keys(&credential_app, current, providers)?;
                }
                if github_changed { crate::commands::github::invalidate_github_refresh_owner(); }
                Ok(())
            }, || Ok(())).map(|_| ())?;
            Ok(())
        } else if key_clone == store::CUSTOM_PROVIDERS {
            let providers = crate::api::custom::normalize_list(&value)?;
            let snapshot = settings.snapshot()?;
            let repairs = repairs_for_edited_providers(&snapshot, &providers);
            let mut values = vec![(key_clone, value)];
            values.extend(repairs.iter().cloned());
            settings
                .save_values_with_commit(
                    values,
                    |previous| {
                        check_repairs_current(&snapshot, previous, &repairs)?;
                        clear_changed_custom_provider_keys(&credential_app, previous, &providers)
                    },
                    || Ok(()),
                )
                .map(|_| ())
        } else if cfg!(target_os = "linux") && key_clone == store::DUCK_TARGET {
            settings.save_values([
                (key_clone, value),
                (store::DUCK_AUDIO.to_string(), true.into()),
                (store::MUTE_AUDIO.to_string(), false.into()),
            ])
        } else if cfg!(target_os = "linux") && key_clone == store::DUCK_AUDIO {
            // Changing the combined volume control replaces any legacy local mute.
            settings.save_values([
                (key_clone, value),
                (store::MUTE_AUDIO.to_string(), false.into()),
            ])
        } else if key_clone == store::GITHUB_USERNAME {
            save_github_username(&settings, value)
        } else if key_clone == store::CONTEXTUAL_FORMATTING {
            settings.save_values([
                (store::CONTEXTUAL_FORMATTING, value.clone()),
                (store::CONTEXTUAL_CAPS, value.clone()),
                (store::AUTO_SPACING, value),
            ])
        } else {
            settings.save_value(key_clone, value)
        }
    })
    .await;
    save_result?;
    if key == store::GITHUB_USERNAME { crate::github_login::username_changed(&app); }
    if let Some(text) = archive_text_off {
        crate::data::archive::stop_pending(&crate::data::archive::root(), text);
    }
    if let Some(allowed) = local_downloads_setting {
        crate::legal_consent::set_local_downloads_allowed(allowed);
    }
    if key == store::ANALYTICS_ENABLED {
        crate::analytics::refresh(&app);
    }
    crate::analytics::settings_changed(&app, settings_before);
    if key == store::PILL_EDGE {
        let app = app.clone();
        run_blocking("preview_pill_edge", move || {
            crate::pipeline::preview_pill_edge(&app);
            Ok(())
        })
        .await?;
    }
    #[cfg(native_pill)]
    if key == store::WEB_PILL {
        let app = app.clone();
        run_blocking("replace_pill", move || {
            crate::pipeline::replace_pill(&app);
            Ok(())
        })
        .await?;
    }
    if disable_cleanup_cache || enable_cleanup_cache {
        let db = db_state(&app);
        run_blocking("set_cleanup_cache_enabled", move || {
            db::cleanup_cache_set_enabled(&db, enable_cleanup_cache).map_err(|e| e.to_string())
        })
        .await?;
    }

    if crate::sync::engine::SYNCABLE_SETTINGS.contains(&key.as_str()) {
        let db = app.state::<DbHandle>().inner().clone();
        let key_for_stamp = key.clone();
        let stamped = run_blocking("save_setting_stamp", move || {
            let conn = db
                .lock()
                .map_err(|_| "database lock poisoned".to_string())?;
            crate::sync::engine::record_local_setting_change(&conn, &key_for_stamp)
                .map_err(|e| e.to_string())
        })
        .await;
        if let Err(err) = stamped {
            log::warn!("sync: failed to stamp setting change: {err}");
        }
        if let Some(manager) = app.try_state::<crate::sync::SyncManager>() {
            manager.mark_dirty();
        }
    }

    if crate::app_tray::setting_updates_runtime_icons(&key) {
        crate::apply_runtime_icons(&app, None);
    }
    if key == store::APPEARANCE_MODE {
        if let Some(mode) = store::settings_handle(&app)?
            .get(&key)
            .and_then(|value| value.as_str().map(str::to_owned))
        {
            let _ = app.emit("verenu:appearance-mode-changed", mode);
        }
    }
    #[cfg(target_os = "windows")]
    if key == store::APPEARANCE_MODE || key == store::CUSTOM_THEME {
        crate::system::windows_titlebar::refresh_for_app(&app);
    }
    if let Some(volume) = sound_effects_volume {
        crate::media::sound::set_volume(volume);
    }

    #[cfg(target_os = "linux")]
    if key == store::LINUX_CANCEL_KEY || key == store::LINUX_HANDSFREE_KEY {
        apply_linux_control_keys(&app)?;
    }

    if key == store::MIC_MUTE_BUTTON_DICTATION || key == store::MICROPHONE_DEVICE {
        crate::media::mic_mute_trigger::reload(&app);
    }

    if let Some(enabled) = ruin_accessibility {
        let _ = app.emit("verenu:ruin-accessibility-changed", enabled);
    }

    if let Some(days) = history_prune_days {
        let db = app.state::<DbHandle>().inner().clone();
        let settings = store::settings_handle(&app)?;
        let deleted = tokio::task::spawn_blocking(move || {
            db::prune_transcriptions_for_retention(&db, &settings, days)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
        if deleted > 0 {
            let _ = app.emit("verenu:history-pruned", ());
        }
    }

    Ok(())
}

/// A Settings > Privacy toggle. Missing or non-boolean values count as on, which is the default.
pub(crate) fn privacy_toggle_enabled(value: Option<serde_json::Value>) -> bool {
    value.and_then(|value| value.as_bool()).unwrap_or(true)
}

/// Settings > Privacy toggle. Defaults on, and consent still applies.
pub(crate) fn model_details_online(app: &AppHandle) -> bool {
    privacy_toggle_enabled(store::settings_handle(app).ok().and_then(|handle| handle.get(store::MODEL_DETAILS_ONLINE)))
}

/// Settings > Privacy toggle covering speech, cleanup, and runtime downloads. Defaults on.
pub(crate) fn local_model_downloads_allowed(app: &AppHandle) -> bool {
    privacy_toggle_enabled(store::settings_handle(app).ok().and_then(|handle| handle.get(store::LOCAL_MODEL_DOWNLOADS_ENABLED)))
}

pub(crate) fn ensure_local_model_downloads_enabled(app: &AppHandle) -> anyhow::Result<()> {
    if !local_model_downloads_allowed(app) {
        log::info!("local-models: download refused; local model downloads are off in Settings > Privacy");
        anyhow::bail!("Local model downloads are turned off. Turn them on in Settings > Privacy.");
    }
    Ok(())
}

/// Turning these on starts analytics or requests to Verenu's service, which the terms cover.
fn needs_accepted_terms(key: &str, value: &serde_json::Value) -> bool {
    matches!(key, store::ANALYTICS_ENABLED | store::VERENU_SERVICE_CHECKS_ENABLED) && value == true
}

#[cfg(test)]
#[test]
fn only_analytics_and_verenu_service_settings_need_accepted_terms() {
    assert_eq!(read_all_settings(&store::SettingsSnapshot::from_pairs([])).analytics_enabled, Some(true));
    for key in [store::ANALYTICS_ENABLED, store::VERENU_SERVICE_CHECKS_ENABLED] {
        assert!(needs_accepted_terms(key, &serde_json::json!(true)));
        assert!(!needs_accepted_terms(key, &serde_json::json!(false)));
    }
    for (key, value) in [
        (store::SYNC_ENABLED, serde_json::json!(true)),
        (store::MODEL_DETAILS_ONLINE, serde_json::json!(true)),
        (store::LOCAL_MODEL_DOWNLOADS_ENABLED, serde_json::json!(true)),
        (store::BETA_UPDATES_ENABLED, serde_json::json!(true)),
        (store::CLEANUP_ENABLED, serde_json::json!(true)),
        (store::TRANSCRIPTION_PROVIDER, serde_json::json!("groq")),
        (store::CLEANUP_DEFAULT_MODEL, serde_json::json!("openai/model")),
        (store::GITHUB_USERNAME, serde_json::json!("fixture")),
        (store::CUSTOM_PROVIDERS, serde_json::json!([{}])),
    ] {
        assert!(!needs_accepted_terms(key, &value));
    }
}

#[tauri::command]
pub async fn get_setting(app: AppHandle, key: String) -> Result<Option<serde_json::Value>, String> {
    if !is_readable_setting_key(&key) {
        return Err(format!("Unsupported setting key: {key}"));
    }
    Ok(store::settings_handle(&app)?.get(&key))
}

#[derive(serde::Serialize)]
pub struct AllSettings {
    pub default_tone: Option<String>,
    pub cleanup_intensity: Option<String>,
    pub clipboard_phrase: Option<String>,
    pub clipboard_phrase_enabled: Option<bool>,
    pub send_phrase: Option<String>,
    pub send_phrase_enabled: Option<bool>,
    pub legacy_features_enabled: Option<bool>,
    pub sync_enabled: Option<bool>,
    pub sync_muting_enabled: Option<bool>,
    pub sync_mute_allowed: Option<bool>,
    pub sync_pause_media: Option<bool>,
    pub sync_peer_addresses: Option<serde_json::Value>,
    pub sync_discovered_routes: Option<serde_json::Value>,
    pub ruin_accessibility: Option<bool>,
    pub dev_mode_on_startup: Option<bool>,
    pub dictation_archive_enabled: Option<bool>,
    pub dictation_archive_audio_enabled: Option<bool>,
    pub transcription_provider: Option<String>,
    pub transcription_model: Option<String>,
    pub transcription_language: Option<String>,
    pub cleanup_provider: Option<String>,
    pub cleanup_model: Option<String>,
    pub transcription_models_by_provider: Option<serde_json::Value>,
    pub cleanup_models_by_provider: Option<serde_json::Value>,
    pub transcription_default_model: Option<String>,
    pub cleanup_default_model: Option<String>,
    pub transcription_fallback_models: Option<Vec<String>>,
    pub dual_transcription_enabled: Option<bool>,
    pub model_selection_mode: Option<String>,
    pub model_picker: Option<serde_json::Value>,
    pub cleanup_fallback_models: Option<Vec<String>>,
    pub advanced_model_ui: Option<bool>,
    pub cleanup_enabled: Option<bool>,
    pub voice_commands_enabled: Option<bool>,
    pub cleanup_cache_enabled: Option<bool>,
    pub noise_reduction: Option<bool>,
    pub nvidia_reuse_enabled: Option<bool>,
    pub nvidia_reuse_realtime_enabled: Option<bool>,
    pub echo_cancellation: Option<bool>,
    pub duck_audio: Option<bool>,
    pub duck_target: Option<u64>,
    pub duck_fade_down_ms: Option<u64>,
    pub duck_fade_up_ms: Option<u64>,
    pub duck_fade_down_curve: Option<String>,
    pub duck_fade_up_curve: Option<String>,
    pub mute_audio: Option<bool>,
    pub mic_mute_button_dictation: Option<bool>,
    pub exclusive_mic: Option<bool>,
    pub pause_media_during_dictation: Option<bool>,
    pub play_start_stop_sounds: Option<bool>,
    pub sound_effects_volume: Option<f64>,
    pub setup_progress: Option<serde_json::Value>,
    pub autostart_enabled: Option<bool>,
    pub auto_learn_enabled: Option<bool>,
    pub analytics_enabled: Option<bool>,
    pub force_setup_on_launch: Option<bool>,
    pub contextual_caps_enabled: Option<bool>,
    pub auto_spacing_enabled: Option<bool>,
    pub contextual_formatting_enabled: Option<bool>,
    pub caps_lock_uppercase_enabled: Option<bool>,
    pub mic_gain: Option<f64>,
    pub history_retention: Option<String>,
    pub github_username: Option<String>,
    pub local_model_memory_policy: Option<String>,
    pub microphone_device: Option<String>,
    pub update_dismissed_version: Option<String>,
    pub update_notified_version: Option<String>,
    pub group_suggestion_done: Option<bool>,
    pub group_suggestion_shown_at: Option<String>,
    pub beta_updates_enabled: Option<bool>,
    pub verenu_service_checks_enabled: Option<bool>,
    pub model_details_online: Option<bool>,
    pub local_model_downloads_enabled: Option<bool>,
    pub hotkey: Option<Vec<String>>,
    pub sub_app_capture_hotkey: Option<String>,
    pub linux_cancel_key: Option<String>,
    pub linux_handsfree_key: Option<String>,
    pub appearance_mode: Option<String>,
    pub accent_color: Option<String>,
    pub custom_theme: Option<serde_json::Value>,
    pub custom_themes: Option<serde_json::Value>,
    pub interface_font: Option<String>,
    pub nightly_art_enabled: Option<bool>,
    pub pill_edge: Option<String>,
    pub web_pill: Option<bool>,
    pub android_pill_position: Option<String>,
    pub android_pill_dock_position: Option<String>,
    pub android_pill_cover_keyboard_mic: Option<bool>,
    pub android_pill_hide_offline: Option<bool>,
    pub cleanup_prompt_override: Option<String>,
    pub style_prompt_instructions: Option<serde_json::Value>,
    pub provider_model_cache: Option<serde_json::Value>,
    pub custom_providers: Vec<crate::api::custom::CustomProvider>,
}

macro_rules! all_settings {
    ($($field:ident = $reader:ident($key:path)),* $(,)?) => {
        fn read_all_settings(s: &store::SettingsSnapshot) -> AllSettings {
            AllSettings { $($field: snapshot_value!(s, $reader, $key),)* }
        }
    };
}

macro_rules! snapshot_value {
    ($s:ident, bool_val, $key:path) => { $s.get($key).and_then(serde_json::Value::as_bool) };
    ($s:ident, bool_default_on, $key:path) => { Some($s.get($key).and_then(serde_json::Value::as_bool).unwrap_or(true)) };
    ($s:ident, str_val, $key:path) => { $s.get($key).and_then(|v| v.as_str().map(String::from)) };
    ($s:ident, f64_val, $key:path) => { $s.get($key).and_then(serde_json::Value::as_f64) };
    ($s:ident, u64_val, $key:path) => { $s.get($key).and_then(serde_json::Value::as_u64) };
    ($s:ident, json_val, $key:path) => { $s.get_cloned($key) };
    ($s:ident, str_array_val, $key:path) => {
        $s.get($key).and_then(|v| v.as_array().map(|arr| {
            arr.iter().filter_map(|x| x.as_str().map(String::from)).collect()
        }))
    };
    ($s:ident, custom, $key:path) => { crate::api::custom::parse_stored($s.get($key)) };
}

all_settings! {
    default_tone = str_val(store::DEFAULT_TONE),
    cleanup_intensity = str_val(store::CLEANUP_INTENSITY),
    clipboard_phrase = str_val(store::CLIPBOARD_PHRASE),
    clipboard_phrase_enabled = bool_val(store::CLIPBOARD_PHRASE_ENABLED),
    send_phrase = str_val(store::SEND_PHRASE),
    send_phrase_enabled = bool_val(store::SEND_PHRASE_ENABLED),
    legacy_features_enabled = bool_val(store::LEGACY_FEATURES_ENABLED),
    sync_enabled = bool_val(store::SYNC_ENABLED),
    sync_muting_enabled = bool_val(store::SYNC_MUTING_ENABLED),
    sync_mute_allowed = bool_val(store::SYNC_MUTE_ALLOWED),
    sync_pause_media = bool_val(store::SYNC_PAUSE_MEDIA),
    sync_peer_addresses = json_val(store::SYNC_PEER_ADDRESSES),
    sync_discovered_routes = json_val(store::SYNC_DISCOVERED_ROUTES),
    ruin_accessibility = bool_val(store::RUIN_ACCESSIBILITY),
    dev_mode_on_startup = bool_val(store::DEV_MODE_ON_STARTUP),
    dictation_archive_enabled = bool_val(store::DICTATION_ARCHIVE_ENABLED),
    dictation_archive_audio_enabled = bool_val(store::DICTATION_ARCHIVE_AUDIO_ENABLED),
    transcription_provider = str_val(store::TRANSCRIPTION_PROVIDER),
    transcription_model = str_val(store::TRANSCRIPTION_MODEL),
    transcription_language = str_val(store::TRANSCRIPTION_LANGUAGE),
    cleanup_provider = str_val(store::CLEANUP_PROVIDER),
    cleanup_model = str_val(store::CLEANUP_MODEL),
    transcription_models_by_provider = json_val(store::TRANSCRIPTION_MODELS_BY_PROVIDER),
    cleanup_models_by_provider = json_val(store::CLEANUP_MODELS_BY_PROVIDER),
    transcription_default_model = str_val(store::TRANSCRIPTION_DEFAULT_MODEL),
    cleanup_default_model = str_val(store::CLEANUP_DEFAULT_MODEL),
    transcription_fallback_models = str_array_val(store::TRANSCRIPTION_FALLBACK_MODELS),
    dual_transcription_enabled = bool_val(store::DUAL_TRANSCRIPTION_ENABLED),
    model_selection_mode = str_val(store::MODEL_SELECTION_MODE),
    model_picker = json_val(store::MODEL_PICKER),
    cleanup_fallback_models = str_array_val(store::CLEANUP_FALLBACK_MODELS),
    advanced_model_ui = bool_val(store::ADVANCED_MODEL_UI),
    cleanup_enabled = bool_val(store::CLEANUP_ENABLED),
    voice_commands_enabled = bool_val(store::VOICE_COMMANDS_ENABLED),
    cleanup_cache_enabled = bool_val(store::CLEANUP_CACHE_ENABLED),
    noise_reduction = bool_val(store::NOISE_REDUCTION),
    nvidia_reuse_enabled = bool_val(store::NVIDIA_REUSE_ENABLED),
    nvidia_reuse_realtime_enabled = bool_val(store::NVIDIA_REUSE_REALTIME_ENABLED),
    echo_cancellation = bool_val(store::ECHO_CANCELLATION),
    duck_audio = bool_val(store::DUCK_AUDIO),
    duck_target = u64_val(store::DUCK_TARGET),
    duck_fade_down_ms = u64_val(store::DUCK_FADE_DOWN_MS),
    duck_fade_up_ms = u64_val(store::DUCK_FADE_UP_MS),
    duck_fade_down_curve = str_val(store::DUCK_FADE_DOWN_CURVE),
    duck_fade_up_curve = str_val(store::DUCK_FADE_UP_CURVE),
    mute_audio = bool_val(store::MUTE_AUDIO),
    mic_mute_button_dictation = bool_val(store::MIC_MUTE_BUTTON_DICTATION),
    exclusive_mic = bool_val(store::EXCLUSIVE_MIC),
    pause_media_during_dictation = bool_val(store::PAUSE_MEDIA_DURING_DICTATION),
    play_start_stop_sounds = bool_val(store::PLAY_START_STOP_SOUNDS),
    sound_effects_volume = f64_val(store::SOUND_EFFECTS_VOLUME),
    setup_progress = json_val(store::SETUP_PROGRESS),
    autostart_enabled = bool_val(store::AUTOSTART_ENABLED),
    auto_learn_enabled = bool_val(store::AUTO_LEARN_ENABLED),
    analytics_enabled = bool_default_on(store::ANALYTICS_ENABLED),
    force_setup_on_launch = bool_val(store::FORCE_SETUP_ON_LAUNCH),
    contextual_caps_enabled = bool_val(store::CONTEXTUAL_CAPS),
    auto_spacing_enabled = bool_val(store::AUTO_SPACING),
    contextual_formatting_enabled = bool_val(store::CONTEXTUAL_FORMATTING),
    caps_lock_uppercase_enabled = bool_val(store::CAPS_LOCK_UPPERCASE),
    mic_gain = f64_val(store::MIC_GAIN),
    history_retention = str_val(store::HISTORY_RETENTION),
    github_username = str_val(store::GITHUB_USERNAME),
    local_model_memory_policy = str_val(store::LOCAL_MODEL_MEMORY_POLICY),
    microphone_device = str_val(store::MICROPHONE_DEVICE),
    update_dismissed_version = str_val(store::UPDATE_DISMISSED_VERSION),
    update_notified_version = str_val(store::UPDATE_NOTIFIED_VERSION),
    group_suggestion_done = bool_val(store::GROUP_SUGGESTION_DONE),
    group_suggestion_shown_at = str_val(store::GROUP_SUGGESTION_SHOWN_AT),
    beta_updates_enabled = bool_val(store::BETA_UPDATES_ENABLED),
    verenu_service_checks_enabled = bool_val(store::VERENU_SERVICE_CHECKS_ENABLED),
    model_details_online = bool_val(store::MODEL_DETAILS_ONLINE),
    local_model_downloads_enabled = bool_val(store::LOCAL_MODEL_DOWNLOADS_ENABLED),
    hotkey = str_array_val(store::HOTKEY),
    sub_app_capture_hotkey = str_val(store::SUB_APP_CAPTURE_HOTKEY),
    linux_cancel_key = str_val(store::LINUX_CANCEL_KEY),
    linux_handsfree_key = str_val(store::LINUX_HANDSFREE_KEY),
    appearance_mode = str_val(store::APPEARANCE_MODE),
    accent_color = str_val(store::ACCENT_COLOR),
    custom_theme = json_val(store::CUSTOM_THEME),
    custom_themes = json_val(store::CUSTOM_THEMES),
    interface_font = str_val(store::INTERFACE_FONT),
    nightly_art_enabled = bool_val(store::NIGHTLY_ART_ENABLED),
    pill_edge = str_val(store::PILL_EDGE),
    web_pill = bool_val(store::WEB_PILL),
    android_pill_position = str_val(store::ANDROID_PILL_POSITION),
    android_pill_dock_position = str_val(store::ANDROID_PILL_DOCK_POSITION),
    android_pill_cover_keyboard_mic = bool_val(store::ANDROID_PILL_COVER_KEYBOARD_MIC),
    android_pill_hide_offline = bool_val(store::ANDROID_PILL_HIDE_OFFLINE),
    cleanup_prompt_override = str_val(store::CLEANUP_PROMPT_OVERRIDE),
    style_prompt_instructions = json_val(store::STYLE_PROMPT_INSTRUCTIONS),
    provider_model_cache = json_val(store::PROVIDER_MODEL_CACHE),
    custom_providers = custom(store::CUSTOM_PROVIDERS),
}

#[derive(serde::Serialize)]
pub struct CleanupCacheStatus {
    pub entry_count: i64,
    pub payload_bytes: i64,
    pub session: crate::pipeline::cache::CleanupCacheMetrics,
}

#[tauri::command]
pub async fn get_all_settings(app: AppHandle) -> Result<AllSettings, String> {
    Ok(read_all_settings(&store::settings_snapshot(&app)?))
}

#[tauri::command]
pub fn get_effective_transcription_model(app: AppHandle) -> Result<String, String> {
    Ok(store::load_pipeline_config(&store::settings_snapshot(&app)?).transcription_default_model)
}

#[cfg(test)]
mod github_setting_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn github_username_is_synced_but_not_exported() {
        assert!(validate_setting(store::GITHUB_USERNAME, &json!("octocat")).is_ok());
        assert!(validate_setting(store::GITHUB_USERNAME, &json!("")).is_ok());
        assert!(validate_setting(store::GITHUB_USERNAME, &json!("a repo:private")).is_err());
        assert!(validate_setting(store::GITHUB_COMMIT_CACHE, &json!({})).is_err());
        assert!(is_readable_setting_key(store::GITHUB_USERNAME));
        assert!(!is_exportable_setting_key(store::GITHUB_USERNAME));
        assert!(crate::sync::engine::SYNCABLE_SETTINGS.contains(&store::GITHUB_USERNAME));
        // A login or a token is no setting, and nothing of GitHub but the username is one that syncs.
        assert_eq!(crate::sync::engine::SYNCABLE_SETTINGS.iter().filter(|key| key.contains("github")).count(), 1);
        assert!(!is_readable_setting_key(store::GITHUB_COMMIT_CACHE));
        assert!(!is_exportable_setting_key(store::GITHUB_COMMIT_CACHE));
    }

    #[test]
    fn same_account_save_preserves_cache_and_disconnect_clears_it() {
        let path = std::env::temp_dir().join(format!(
            "verenu_github_username_{}.json",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let settings = store::SettingsHandle::empty_for_test(path.clone());
        settings
            .save_values([
                (store::GITHUB_USERNAME, json!("octocat")),
                (store::GITHUB_COMMIT_CACHE, json!({"counts": [3]})),
            ])
            .unwrap();

        save_github_username(&settings, json!("OCTOCAT")).unwrap();
        assert_eq!(settings.get(store::GITHUB_USERNAME), Some(json!("octocat")));
        assert_eq!(
            settings.get(store::GITHUB_COMMIT_CACHE),
            Some(json!({"counts": [3]}))
        );

        save_github_username(&settings, json!("")).unwrap();
        assert_eq!(
            settings.get(store::GITHUB_COMMIT_CACHE),
            Some(serde_json::Value::Null)
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn explicit_disconnect_materializes_empty_username_when_none_was_saved() {
        let path = std::env::temp_dir().join(format!(
            "verenu_github_empty_username_{}.json",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let settings = store::SettingsHandle::empty_for_test(path.clone());
        assert_eq!(settings.get(store::GITHUB_USERNAME), None);

        save_github_username(&settings, json!("")).unwrap();

        assert_eq!(settings.get(store::GITHUB_USERNAME), Some(json!("")));
        assert_eq!(
            settings.get(store::GITHUB_COMMIT_CACHE),
            Some(serde_json::Value::Null)
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn case_only_save_keeps_in_flight_cache_owner_valid_without_existing_cache() {
        let path = std::env::temp_dir().join(format!(
            "verenu_github_inflight_{}.json",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_nanos())
                .unwrap_or(0)
        ));
        let settings = store::SettingsHandle::empty_for_test(path.clone());
        settings
            .save_value(store::GITHUB_USERNAME, json!("octocat"))
            .unwrap();

        save_github_username(&settings, json!("OCTOCAT")).unwrap();
        assert_eq!(settings.get(store::GITHUB_USERNAME), Some(json!("octocat")));
        assert_eq!(settings.get(store::GITHUB_COMMIT_CACHE), None);

        assert!(settings
            .save_value_if_owner_matches_when(
                store::GITHUB_USERNAME,
                &json!("octocat"),
                store::GITHUB_COMMIT_CACHE,
                json!({"counts": [1]}),
                || true,
            )
            .unwrap());
        assert_eq!(
            settings.get(store::GITHUB_COMMIT_CACHE),
            Some(json!({"counts": [1]}))
        );

        save_github_username(&settings, json!("other-account")).unwrap();
        assert!(!settings
            .save_value_if_owner_matches_when(
                store::GITHUB_USERNAME,
                &json!("octocat"),
                store::GITHUB_COMMIT_CACHE,
                json!({"counts": [2]}),
                || true,
            )
            .unwrap());
        assert_eq!(
            settings.get(store::GITHUB_COMMIT_CACHE),
            Some(serde_json::Value::Null)
        );
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod snapshot_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn preserves_nullable_typed_fields_and_additive_flags() {
        let snapshot = store::SettingsSnapshot::from_pairs([
            (store::ANALYTICS_ENABLED.into(), json!(false)),
            (store::FORCE_SETUP_ON_LAUNCH.into(), json!(true)),
            (store::CLEANUP_ENABLED.into(), json!("invalid")),
            (store::MIC_GAIN.into(), json!(3.5)),
            (store::HOTKEY.into(), json!(["Ctrl", 42, "Super"])),
            (store::TRANSCRIPTION_MODELS_BY_PROVIDER.into(), json!({"groq": ["speech"]})),
            (store::SETUP_PROGRESS.into(), json!({"step": 4, "provider": "groq"})),
            (store::ANDROID_PILL_DOCK_POSITION.into(), json!("bottom")),
        ]);
        let output = serde_json::to_value(read_all_settings(&snapshot)).unwrap();
        assert_eq!(output["analytics_enabled"], false);
        assert_eq!(output["force_setup_on_launch"], true);
        assert_eq!(output["cleanup_enabled"], serde_json::Value::Null);
        assert_eq!(output["mic_gain"], 3.5);
        assert_eq!(output["hotkey"], json!(["Ctrl", "Super"]));
        assert_eq!(output["transcription_models_by_provider"], json!({"groq": ["speech"]}));
        assert_eq!(output["setup_progress"], json!({"step": 4, "provider": "groq"}));
        assert_eq!(output["android_pill_dock_position"], "bottom");
        assert_eq!(output["custom_providers"], json!([]));
        assert_eq!(output["transcription_provider"], serde_json::Value::Null);
    }
}

#[cfg(test)]
mod provider_model_cache_tests {
    use super::*;
    use serde_json::json;

    fn well_formed() -> serde_json::Value {
        json!({
            "groq": {
                "ids": ["whisper-large-v3"],
                "everSeen": ["whisper-large-v3", "llama-3.3-70b-versatile"],
                "lastSuccessAt": 1_700_000_000_000u64,
                "lastAttemptAt": 1_700_000_000_000u64,
                "lastError": null,
                "missing": {
                    "groq/llama-3.3-70b-versatile": {
                        "count": 1,
                        "lastCountedAt": 1_700_000_000_000u64
                    }
                }
            }
        })
    }

    fn check(value: &serde_json::Value) -> Result<(), String> {
        validate_setting(store::PROVIDER_MODEL_CACHE, value)
    }

    #[test]
    fn accepts_a_well_formed_cache() {
        check(&well_formed()).expect("well-formed cache should validate");
    }

    #[test]
    fn validates_persisted_capabilities_for_new_providers() {
        let mut value = well_formed();
        value["openrouter"] = value["groq"].clone();
        value["openrouter"]["metadata"] = json!({"org/new:free":{"label":"New model","tasks":["cleanup"]}});
        value["openrouter"]["warning"] = json!(null);
        assert!(check(&value).is_ok());
        value["openrouter"]["metadata"]["org/new:free"]["tasks"] = json!(["unknown"]);
        assert!(check(&value).is_err());
    }

    #[test]
    fn accepts_an_empty_cache_and_an_error_string() {
        check(&json!({})).expect("empty cache should validate");
        let mut value = well_formed();
        value["groq"]["lastError"] = json!("offline");
        check(&value).expect("a recorded error should validate");
    }

    #[test]
    fn rejects_unknown_provider_keys() {
        let mut value = well_formed();
        value["not-a-provider"] = value["groq"].clone();
        assert!(check(&value).is_err());
    }

    #[test]
    fn rejects_non_string_ids() {
        let mut value = well_formed();
        value["groq"]["ids"] = json!([1, 2]);
        assert!(check(&value).is_err());
        value["groq"]["ids"] = json!("whisper-large-v3");
        assert!(check(&value).is_err());
    }

    #[test]
    fn rejects_missing_and_non_finite_timestamps() {
        let mut value = well_formed();
        value["groq"]["lastSuccessAt"] = json!(-1);
        assert!(check(&value).is_err());

        let mut value = well_formed();
        value["groq"]
            .as_object_mut()
            .unwrap()
            .remove("lastAttemptAt");
        assert!(check(&value).is_err());
    }

    #[test]
    fn rejects_malformed_missing_counters() {
        let mut value = well_formed();
        value["groq"]["missing"] = json!({ "groq/x": 2 });
        assert!(check(&value).is_err());

        let mut value = well_formed();
        value["groq"]["missing"] = json!({ "groq/x": { "count": -1, "lastCountedAt": 0 } });
        assert!(check(&value).is_err());
    }

    #[test]
    fn is_readable_but_not_exportable() {
        assert!(is_readable_setting_key(store::PROVIDER_MODEL_CACHE));
        assert!(!is_exportable_setting_key(store::PROVIDER_MODEL_CACHE));
        assert!(is_readable_setting_key(store::SETUP_PROGRESS));
        assert!(!is_exportable_setting_key(store::SETUP_PROGRESS));
    }
}

#[cfg(target_os = "linux")]
pub fn apply_linux_control_keys(app: &AppHandle) -> Result<(), String> {
    let settings = store::settings_handle(app)?;
    let key = |name, default: &str| settings.get(name)
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| default.into());
    crate::core::hotkey::update_control_keys(
        &key(store::LINUX_CANCEL_KEY, "Escape"),
        &key(store::LINUX_HANDSFREE_KEY, "Space"),
    )
}

pub fn apply_sub_app_capture_hotkey(app: &AppHandle) {
    let result = crate::core::hotkey::with_capture_transition_lock(|| crate::core::hotkey::with_sub_app_shortcut_lock(|| {
        let chord = store::settings_handle(app)
            .ok()
            .and_then(|settings| settings.get(store::SUB_APP_CAPTURE_HOTKEY))
            .and_then(|value| value.as_str().and_then(crate::core::hotkey::chord::Chord::parse))
            .unwrap_or_else(crate::core::hotkey::chord::Chord::default_for_platform);
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let result = crate::core::hotkey::initialize_sub_app_capture_chord(chord);
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        let result = crate::core::hotkey::set_sub_app_capture_chord(chord);
        #[cfg(target_os = "linux")]
        if crate::core::hotkey::capture_active() {
            crate::core::hotkey::suspend_shortcuts(true)?;
        }
        result
    }));
    if let Err(error) = result {
        log::warn!("Could not apply sub-app shortcut: {error}");
    }
}

#[cfg(test)]
mod privacy_toggle_tests {
    use super::privacy_toggle_enabled;

    #[test]
    fn privacy_toggles_default_on_and_respect_an_explicit_off() {
        assert!(privacy_toggle_enabled(None));
        assert!(privacy_toggle_enabled(Some(serde_json::json!(true))));
        assert!(!privacy_toggle_enabled(Some(serde_json::json!(false))));
        assert!(privacy_toggle_enabled(Some(serde_json::json!("off"))));
    }
}
