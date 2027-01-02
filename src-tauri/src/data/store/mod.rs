use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use tauri::{AppHandle, Manager};

const SETTINGS_FILE: &str = "settings.json";
pub(crate) const STORAGE_FULL_ERROR: &str = "STORAGE_FULL";

static SIMULATE_STORAGE_FULL: AtomicBool = AtomicBool::new(false);
static SETTINGS_FILE_WRITE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

pub(crate) fn set_storage_full_simulation(enabled: bool) {
    SIMULATE_STORAGE_FULL.store(enabled, Ordering::Relaxed);
}

pub(crate) fn storage_full_simulation_enabled() -> bool {
    SIMULATE_STORAGE_FULL.load(Ordering::Relaxed)
}

#[derive(Clone)]
pub struct SettingsHandle {
    path: Arc<PathBuf>,
    values: Arc<RwLock<Arc<Map<String, Value>>>>,
    deletion_locked: Arc<AtomicBool>,
}

#[derive(Clone, Debug, Default)]
pub struct SettingsSnapshot {
    values: Arc<Map<String, Value>>,
}

impl SettingsSnapshot {
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    pub fn get_cloned(&self, key: &str) -> Option<Value> {
        self.values.get(key).cloned()
    }

    #[cfg(test)]
    pub fn from_pairs(pairs: impl IntoIterator<Item = (String, Value)>) -> Self {
        SettingsSnapshot {
            values: Arc::new(pairs.into_iter().collect()),
        }
    }
}

pub fn analytics_feature_breadth(settings: &SettingsSnapshot, context_group_count: i64) -> i64 {
    // Each flag is paired with the value the app uses when it was never saved.
    let flags = [
        (CLEANUP_ENABLED, true),
        (VOICE_COMMANDS_ENABLED, false),
        (DUAL_TRANSCRIPTION_ENABLED, false),
        (NOISE_REDUCTION, true),
        (AUTO_LEARN_ENABLED, false),
        (CONTEXTUAL_FORMATTING, true),
        (PAUSE_MEDIA_DURING_DICTATION, false),
        (MIC_MUTE_BUTTON_DICTATION, false),
        (SYNC_ENABLED, false),
    ];
    let enabled_flags = flags
        .iter()
        .filter(|(key, default)| {
            settings
                .get(key)
                .and_then(|value| value.as_bool())
                .unwrap_or(*default)
        })
        .count() as i64;
    enabled_flags + i64::from(context_group_count > 0)
}

#[cfg(test)]
#[test]
fn deletion_freeze_clears_settings_and_blocks_all_clones() {
    let path = std::env::temp_dir().join(format!("verenu-settings-delete-test-{}.json", uuid::Uuid::new_v4()));
    let settings = SettingsHandle::empty_for_test(path.clone());
    settings.save_value("synthetic_private", Value::String("fixture".into())).unwrap();
    let clone = settings.clone();
    settings.freeze_for_deletion("synthetic-id").unwrap();
    assert!(clone.get("synthetic_private").is_none());
    assert_eq!(clone.get(crate::legal_consent::DELETE_PENDING), Some(Value::Bool(true)));
    assert_eq!(clone.save_value("later", Value::Bool(true)), Err("deletion_pending".into()));
    assert_eq!(clone.set("later", Value::Bool(true)), Err("deletion_pending".into()));
    let _ = std::fs::remove_file(path);
}

impl SettingsHandle {
    pub(crate) fn data_directory(&self) -> Option<&Path> {
        self.path.parent()
    }

    #[cfg(test)]
    pub(crate) fn empty_for_test(path: PathBuf) -> Self {
        Self {
            path: Arc::new(path),
            values: Arc::new(RwLock::new(Arc::new(Map::new()))),
            deletion_locked: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn open(app: &AppHandle) -> Result<Self, String> {
        let _ = app;
        #[cfg(target_os = "android")]
        return Self::shared();
        #[cfg(not(target_os = "android"))]
        Self::read()
    }

    /// The process-wide handle. The daily update check can open settings before
    /// the app starts in the same process, and a second handle would later write
    /// the first one's outdated values back.
    #[cfg(target_os = "android")]
    pub(crate) fn shared() -> Result<Self, String> {
        static SHARED: Mutex<Option<SettingsHandle>> = Mutex::new(None);
        let mut shared = SHARED.lock().unwrap_or_else(|error| error.into_inner());
        if shared.is_none() {
            *shared = Some(Self::read()?);
        }
        shared.clone().ok_or_else(|| "Settings are unavailable".to_string())
    }

    fn read() -> Result<Self, String> {
        let path = settings_path()?;
        if !crate::is_dev_session() && matches!(crate::legal_deletion::marker_path(&crate::app_data_dir()).try_exists(), Ok(false)) {
            migrate_legacy_settings_file(&path);
        }
        let values = read_settings_file(&path)?;
        Ok(Self {
            path: Arc::new(path),
            values: Arc::new(RwLock::new(Arc::new(values))),
            deletion_locked: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn snapshot(&self) -> Result<SettingsSnapshot, String> {
        let values = self
            .values
            .read()
            .map_err(|_| "Settings lock was poisoned".to_string())?
            .clone();
        Ok(SettingsSnapshot { values })
    }

    pub(crate) fn with_snapshot<T>(
        &self,
        read: impl FnOnce(&SettingsSnapshot) -> Result<T, String>,
    ) -> Result<T, String> {
        let values = self
            .values
            .read()
            .map_err(|_| "Settings lock was poisoned".to_string())?;
        let result = read(&SettingsSnapshot {
            values: values.clone(),
        });
        drop(values);
        result
    }

    pub fn get(&self, key: &str) -> Option<Value> {
        match self.values.read() {
            Ok(values) => values.get(key).cloned(),
            Err(_) => {
                log::error!("Settings lock was poisoned when reading key: {key}");
                None
            }
        }
    }

    pub fn set(&self, key: impl Into<String>, value: Value) -> Result<(), String> {
        let mut settings = self
            .values
            .write()
            .map_err(|_| "Settings lock was poisoned".to_string())?;
        self.ensure_writable()?;
        Arc::make_mut(&mut *settings).insert(key.into(), value);
        Ok(())
    }

    #[cfg(all(feature = "dev-session", debug_assertions, desktop))]
    pub(crate) fn swap_test_settings(&self, values: &Map<String, Value>) -> Result<Map<String, Value>, String> {
        let mut settings = self.values.write().map_err(|_| "Settings lock was poisoned".to_string())?;
        self.ensure_writable()?;
        let mut next = (**settings).clone();
        let mut previous = Map::new();
        for (key, state) in values {
            previous.insert(key.clone(), match next.get(key) {
                Some(value) => serde_json::json!([true, value]),
                None => serde_json::json!([false, null]),
            });
            let pair = state.as_array().filter(|pair| pair.len() == 2)
                .ok_or_else(|| "Invalid test setting state".to_string())?;
            match pair[0].as_bool() {
                Some(true) => { next.insert(key.clone(), pair[1].clone()); }
                Some(false) if pair[1].is_null() => { next.remove(key); }
                _ => return Err("Invalid test setting state".into()),
            }
        }
        write_settings_file(&self.path, &next)?;
        *settings = Arc::new(next);
        Ok(previous)
    }

    pub fn delete(&self, key: &str) -> Result<Option<Value>, String> {
        let mut settings = self
            .values
            .write()
            .map_err(|_| "Settings lock was poisoned".to_string())?;
        self.ensure_writable()?;
        Ok(Arc::make_mut(&mut *settings).remove(key))
    }

    pub fn save(&self) -> Result<(), String> {
        let values = self
            .values
            .read()
            .map_err(|_| "Settings lock was poisoned".to_string())?;
        self.ensure_writable()?;
        write_settings_file(&self.path, &values)
    }

    pub fn save_value(&self, key: impl Into<String>, value: Value) -> Result<(), String> {
        self.save_values([(key, value)])
    }

    pub fn save_values<I, K>(&self, values: I) -> Result<(), String>
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        self.save_values_if_changed(values).map(|_| ())
    }

    pub fn save_values_if_changed<I, K>(&self, values: I) -> Result<bool, String>
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        let pending: Vec<(String, Value)> = values
            .into_iter()
            .map(|(key, value)| (key.into(), value))
            .collect();
        let mut settings = self
            .values
            .write()
            .map_err(|_| "Settings lock was poisoned".to_string())?;
        self.ensure_writable()?;
        if pending
            .iter()
            .all(|(key, value)| settings.get(key) == Some(value))
        {
            return Ok(false);
        }

        let mut next = (**settings).clone();
        for (key, value) in pending {
            next.insert(key, value);
        }
        write_settings_file(&self.path, &next)?;
        *settings = Arc::new(next);
        Ok(true)
    }

    pub(crate) fn save_values_with_commit<I, K, T>(
        &self,
        values: I,
        prepare: impl FnOnce(&SettingsSnapshot) -> Result<(), String>,
        commit: impl FnOnce() -> Result<T, String>,
    ) -> Result<(bool, T), String>
    where
        I: IntoIterator<Item = (K, Value)>,
        K: Into<String>,
    {
        let pending: Vec<(String, Value)> = values
            .into_iter()
            .map(|(key, value)| (key.into(), value))
            .collect();
        let mut settings = self
            .values
            .write()
            .map_err(|_| "Settings lock was poisoned".to_string())?;
        self.ensure_writable()?;
        prepare(&SettingsSnapshot {
            values: settings.clone(),
        })?;
        if pending
            .iter()
            .all(|(key, value)| settings.get(key) == Some(value))
        {
            return commit().map(|result| (false, result));
        }

        let mut next = (**settings).clone();
        for (key, value) in pending {
            next.insert(key, value);
        }
        let previous = match std::fs::read(&*self.path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(format!("Failed to read settings before commit: {e}")),
        };
        write_settings_file(&self.path, &next)?;
        let result = match commit() {
            Ok(result) => result,
            Err(error) => {
                let restored = match previous {
                    Some(bytes) => write_settings_bytes(&self.path, &bytes),
                    None => std::fs::remove_file(&*self.path)
                        .map_err(|e| format!("Failed to remove uncommitted settings: {e}")),
                };
                if let Err(rollback) = restored {
                    return Err(format!("{error}; settings rollback failed: {rollback}"));
                }
                return Err(error);
            }
        };
        *settings = Arc::new(next);
        Ok((true, result))
    }

    #[cfg(test)]
    pub fn save_value_if_owner_matches(
        &self,
        owner_key: &str,
        owner: &Value,
        key: &str,
        value: Value,
    ) -> Result<bool, String> {
        self.save_value_if_owner_matches_when(owner_key, owner, key, value, || true)
    }

    pub fn save_value_if_owner_matches_when<F>(
        &self,
        owner_key: &str,
        owner: &Value,
        key: &str,
        value: Value,
        should_commit: F,
    ) -> Result<bool, String>
    where
        F: FnOnce() -> bool,
    {
        let mut settings = self
            .values
            .write()
            .map_err(|_| "Settings lock was poisoned".to_string())?;
        self.ensure_writable()?;
        if !should_commit() || settings.get(owner_key) != Some(owner) {
            return Ok(false);
        }
        let mut next = (**settings).clone();
        next.insert(key.to_owned(), value);
        write_settings_file(&self.path, &next)?;
        *settings = Arc::new(next);
        Ok(true)
    }

    fn ensure_writable(&self) -> Result<(), String> {
        if self.deletion_locked.load(Ordering::Acquire) { Err("deletion_pending".into()) } else { Ok(()) }
    }

    #[allow(dead_code)]
    pub(crate) fn freeze_for_deletion(&self, id: &str) -> Result<(), String> {
        let mut values = self.values.write().map_err(|_| "Settings lock was poisoned".to_string())?;
        let mut pending = Map::new();
        pending.insert(crate::legal_consent::INSTALL_ID.into(), Value::String(id.into()));
        pending.insert(crate::legal_consent::DELETE_PENDING.into(), Value::Bool(true));
        self.deletion_locked.store(true, Ordering::Release);
        *values = Arc::new(pending);
        Ok(())
    }
}

fn settings_path() -> Result<PathBuf, String> {
    let dir = crate::app_data_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("create settings dir failed: {e}"))?;
    Ok(dir.join(SETTINGS_FILE))
}

fn migrate_legacy_settings_file(dest: &Path) {
    if dest.exists() {
        return;
    }

    for candidate in legacy_settings_candidates() {
        if !candidate.exists() || candidate == dest {
            continue;
        }
        match std::fs::copy(&candidate, dest) {
            Ok(_) => {
                log::info!(
                    "Migrated settings from {} to {}",
                    candidate.display(),
                    dest.display()
                );
                return;
            }
            Err(err) => {
                log::warn!(
                    "Could not migrate settings from {}: {err}",
                    candidate.display()
                );
            }
        }
    }
}

fn legacy_settings_candidates() -> Vec<PathBuf> {
    #[allow(unused_mut)]
    let mut out = Vec::new();

    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let root = PathBuf::from(appdata);
        out.push(root.join("com.verenu.app").join(SETTINGS_FILE));
        out.push(root.join("com.verenu.app.dev").join(SETTINGS_FILE));
    }

    #[cfg(target_os = "macos")]
    if let Some(home) = std::env::var_os("HOME") {
        let support = PathBuf::from(home).join("Library/Application Support");
        out.push(support.join("com.verenu.app").join(SETTINGS_FILE));
        out.push(support.join("com.verenu.app.dev").join(SETTINGS_FILE));
    }

    out
}

pub fn settings_handle(app: &AppHandle) -> Result<SettingsHandle, String> {
    if let Some(state) = app.try_state::<SettingsHandle>() {
        Ok(state.inner().clone())
    } else {
        SettingsHandle::open(app)
    }
}

pub fn settings_snapshot(app: &AppHandle) -> Result<SettingsSnapshot, String> {
    settings_handle(app)?.snapshot()
}

fn read_settings_file(path: &Path) -> Result<Map<String, Value>, String> {
    if !path.exists() {
        return Ok(Map::new());
    }
    let raw =
        std::fs::read_to_string(path).map_err(|e| format!("Failed to read settings.json: {e}"))?;
    if raw.trim().is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str::<Value>(&raw) {
        Ok(Value::Object(map)) => Ok(map),
        Ok(_) => {
            log::error!("settings.json did not contain a JSON object; backing up and resetting");
            backup_corrupt_settings(path, &raw);
            Ok(Map::new())
        }
        Err(e) => {
            log::error!("Failed to parse settings.json: {e}; backing up and resetting");
            backup_corrupt_settings(path, &raw);
            Ok(Map::new())
        }
    }
}

/// The file without the saved GitHub counts. Those can be private, and a sign-out has to remove
/// them, but it never looks into a backup.
fn without_counts(raw: &str) -> String {
    let key = format!("\"{GITHUB_COMMIT_CACHE}\"");
    let (mut kept, mut rest) = (String::new(), raw);
    while let Some(start) = rest.find(&key) {
        kept.push_str(&rest[..start]);
        rest = &rest[start + key.len()..];
        let mut depth = 0_usize;
        // The counts have no text with braces. If they never end, everything after them goes too.
        let end = rest.char_indices().find_map(|(at, letter)| {
            match letter { '{' => depth += 1, '}' => depth = depth.saturating_sub(1), _ => {} }
            (depth == 0 && matches!(letter, '}' | ',')).then(|| at + usize::from(letter == '}' && at > 0))
        });
        rest = &rest[end.unwrap_or(rest.len())..];
    }
    kept + rest
}

fn backup_corrupt_settings(path: &Path, raw: &str) {
    let backup_path = path.with_extension("json.bak");
    let _ = std::fs::remove_file(&backup_path);
    if let Err(e) = std::fs::write(&backup_path, without_counts(raw)).and_then(|()| std::fs::remove_file(path)) { log::warn!("Failed to back up corrupt settings.json: {e}"); }
}

fn write_settings_file(path: &Path, values: &Map<String, Value>) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(values)
        .map_err(|e| format!("Failed to serialize settings.json: {e}"))?;
    write_settings_bytes(path, &json)
}

fn write_settings_bytes(path: &Path, json: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| settings_write_error("Failed to create settings directory", &e))?;
    }
    let _write_guard = SETTINGS_FILE_WRITE_LOCK
        .get_or_init(|| Mutex::new(()))
        .lock()
        .map_err(|_| "Settings write lock was poisoned".to_string())?;
    let tmp_path = path.with_extension("json.tmp");
    if let Err(e) = std::fs::write(&tmp_path, json) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(settings_write_error(
            "Failed to write temporary settings file",
            &e,
        ));
    }
    if let Err(e) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(settings_write_error(
            "Failed to replace settings.json atomically",
            &e,
        ));
    }
    Ok(())
}

fn settings_write_error(operation: &str, error: &impl std::fmt::Display) -> String {
    let detail = error.to_string();
    if is_storage_full_error(&detail) {
        format!("{STORAGE_FULL_ERROR}: {operation}")
    } else {
        format!("{operation}: {detail}")
    }
}

pub(crate) fn is_storage_full_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    lower.contains("storage_full")
        || lower.contains("no space left on device")
        || lower.contains("not enough space")
        || lower.contains("disk is full")
        || lower.contains("disk full")
        || lower.contains("database or disk is full")
        || lower.contains("os error 112")
        || lower.contains("error 112")
}

pub const KEY_GROQ: &str = "api_key_groq";
pub const KEY_OPENAI: &str = "api_key_openai";
pub const KEY_GOOGLE: &str = "api_key_google";
pub const KEY_ASSEMBLYAI: &str = "api_key_assemblyai";
pub const KEY_OPENROUTER: &str = "api_key_openrouter";
pub const KEY_XAI: &str = "api_key_xai";
pub const CUSTOM_KEY_PREFIX: &str = "api_key_custom_";

pub const CUSTOM_PROVIDERS: &str = "custom_providers";

pub const TRANSCRIPTION_PROVIDER: &str = "transcription_provider";
pub const TRANSCRIPTION_LANGUAGE: &str = "transcription_language";
pub const CLEANUP_PROVIDER: &str = "cleanup_provider";
pub const TRANSCRIPTION_MODEL: &str = "transcription_model";
pub const CLEANUP_MODEL: &str = "cleanup_model";
pub const TRANSCRIPTION_MODELS_BY_PROVIDER: &str = "transcription_models_by_provider";
pub const CLEANUP_MODELS_BY_PROVIDER: &str = "cleanup_models_by_provider";
pub const TRANSCRIPTION_DEFAULT_MODEL: &str = "transcription_default_model";
pub const CLEANUP_DEFAULT_MODEL: &str = "cleanup_default_model";
pub const TRANSCRIPTION_FALLBACK_MODELS: &str = "transcription_fallback_models";
pub const DUAL_TRANSCRIPTION_ENABLED: &str = "dual_transcription_enabled";
pub const MODEL_SELECTION_MODE: &str = "model_selection_mode";
/// How the automatic picker on the desktop Models & providers page is set. It writes its result into the keys above.
pub const MODEL_PICKER: &str = "model_picker";
pub const CLEANUP_FALLBACK_MODELS: &str = "cleanup_fallback_models";
pub const CLEANUP_ENABLED: &str = "cleanup_enabled";
pub const CLEANUP_CACHE_ENABLED: &str = "cleanup_cache_enabled";
pub const HOTKEY: &str = "hotkey";
pub const LINUX_CANCEL_KEY: &str = "linux_cancel_key";
pub const LINUX_HANDSFREE_KEY: &str = "linux_handsfree_key";
pub const SUB_APP_CAPTURE_HOTKEY: &str = "sub_app_capture_hotkey";
pub const MICROPHONE_DEVICE: &str = "microphone_device";
pub const DEFAULT_TONE: &str = "default_tone";
pub const CLEANUP_INTENSITY: &str = "cleanup_intensity";
pub const VOICE_COMMANDS_ENABLED: &str = "voice_commands_enabled";
pub const APP_MAPPINGS: &str = "app_mappings";
pub const NOISE_REDUCTION: &str = "noise_reduction";
pub const NVIDIA_REUSE_ENABLED: &str = "nvidia_reuse_enabled";
pub const NVIDIA_REUSE_REALTIME_ENABLED: &str = "nvidia_reuse_realtime_enabled";
pub const ECHO_CANCELLATION: &str = "echo_cancellation";
pub const DUCK_AUDIO: &str = "duck_audio";
pub const DUCK_TARGET: &str = "duck_target";
pub const DUCK_FADE_DOWN_MS: &str = "duck_fade_down_ms";
pub const DUCK_FADE_UP_MS: &str = "duck_fade_up_ms";
pub const DUCK_FADE_DOWN_CURVE: &str = "duck_fade_down_curve";
pub const DUCK_FADE_UP_CURVE: &str = "duck_fade_up_curve";
pub const MUTE_AUDIO: &str = "mute_audio";
pub const MIC_MUTE_BUTTON_DICTATION: &str = "mic_mute_button_dictation";
pub const EXCLUSIVE_MIC: &str = "exclusive_mic";
pub const PAUSE_MEDIA_DURING_DICTATION: &str = "pause_media_during_dictation";
pub const MIC_GAIN: &str = "mic_gain";
pub const PLAY_START_STOP_SOUNDS: &str = "play_start_stop_sounds";
pub const SOUND_EFFECTS_VOLUME: &str = "sound_effects_volume";
pub const SETUP_COMPLETE: &str = "setup_complete";
pub const SETUP_PROGRESS: &str = "setup_progress";
pub const TAP_HINTS_SHOWN: &str = "tap_hints_shown";
pub const CLIPBOARD_PHRASE: &str = "clipboard_phrase";
pub const CLIPBOARD_PHRASE_ENABLED: &str = "clipboard_phrase_enabled";
pub const SEND_PHRASE: &str = "send_phrase";
pub const SEND_PHRASE_ENABLED: &str = "send_phrase_enabled";
pub const LEGACY_FEATURES_ENABLED: &str = "legacy_features_enabled";
pub const SYNC_ENABLED: &str = "sync_enabled";
/// Asks the other devices to be silent during a dictation here.
pub const SYNC_MUTING_ENABLED: &str = "sync_muting_enabled";
/// Lets the other devices silence this one.
pub const SYNC_MUTE_ALLOWED: &str = "sync_mute_allowed";
/// Pauses what plays while another device silences this one, instead of only muting it.
pub const SYNC_PAUSE_MEDIA: &str = "sync_pause_media";
pub const SYNC_PEER_ADDRESSES: &str = "sync_peer_addresses";
pub const SYNC_DISCOVERED_ROUTES: &str = "sync_discovered_routes";
pub const AUTO_LEARN_ENABLED: &str = "auto_learn_enabled";
pub const AUTO_LEARN_EVENT_MODE: &str = "auto_learn_event_mode";
pub const CONTEXTUAL_FORMATTING: &str = "contextual_formatting_enabled";
pub const CONTEXTUAL_CAPS: &str = "contextual_caps_enabled";
pub const AUTO_SPACING: &str = "auto_spacing_enabled";
pub const APPEARANCE_MODE: &str = "appearance_mode";
pub const ACCENT_COLOR: &str = "accent_color";
pub const CUSTOM_THEME: &str = "custom_theme";
pub const CUSTOM_THEMES: &str = "custom_themes";
pub const INTERFACE_FONT: &str = "interface_font";
/// The picture behind the logo in nightly builds. On unless it was turned off.
pub const NIGHTLY_ART_ENABLED: &str = "nightly_art_enabled";
pub const PILL_EDGE: &str = "pill_edge";
/// The page instead of the native pill, where there is one.
pub const WEB_PILL: &str = "web_pill";
pub const ANDROID_PILL_POSITION: &str = "android_pill_position";
pub const ANDROID_PILL_DOCK_POSITION: &str = "android_pill_dock_position";
pub const ANDROID_PILL_COVER_KEYBOARD_MIC: &str = "android_pill_cover_keyboard_mic";
pub const ANDROID_PILL_HIDE_OFFLINE: &str = "android_pill_hide_offline";
pub const FORCE_SETUP_ON_LAUNCH: &str = "force_setup_on_launch";
pub const RUIN_ACCESSIBILITY: &str = "ruin_accessibility";
pub const DEV_MODE_ON_STARTUP: &str = "dev_mode_on_startup";
/// Keeps a full local record of every dictation. Off by default. Never synced or backed up.
pub const DICTATION_ARCHIVE_ENABLED: &str = "dictation_archive_enabled";
/// Also keeps the recording. Off by default, and does nothing without the archive.
pub const DICTATION_ARCHIVE_AUDIO_ENABLED: &str = "dictation_archive_audio_enabled";
/// Home offered context groups and got an answer, or the offer ended. Synced, so one answer counts everywhere.
pub const GROUP_SUGGESTION_DONE: &str = "group_suggestion_done";
/// When this device first showed the offer, as an ISO time. It ends a week later.
pub const GROUP_SUGGESTION_SHOWN_AT: &str = "group_suggestion_shown_at";
pub const ADVANCED_MODEL_UI: &str = "advanced_model_ui";
pub const CLEANUP_PROMPT_OVERRIDE: &str = "cleanup_prompt_override";
pub const STYLE_PROMPT_INSTRUCTIONS: &str = "style_prompt_instructions";
pub const CLEANUP_PROMPT_OVERRIDES: &str = "cleanup_prompt_overrides";
pub const PROVIDER_MODEL_CACHE: &str = "provider_model_cache";
pub const CREDENTIALS_MIGRATED: &str = "credentials_migrated_v1";
pub const UPDATE_DISMISSED_VERSION: &str = "update_dismissed_version";
/// The version whose changes the user has already been shown.
pub const LAST_SEEN_VERSION: &str = "last_seen_version";
pub const UPDATE_NOTIFIED_VERSION: &str = "update_notified_version";
/// The newest version of each channel and when that was looked up.
pub(crate) const UPDATE_ANSWERS: &str = "update_answers";
pub const BETA_UPDATES_ENABLED: &str = "beta_updates_enabled";
pub const VERENU_SERVICE_CHECKS_ENABLED: &str = "verenu_service_checks_enabled";
/// Fetches model capability labels from models.dev. Defaults on.
pub const MODEL_DETAILS_ONLINE: &str = "model_details_online";
/// Allows downloads of local speech and cleanup models and their runtimes. Defaults on.
pub const LOCAL_MODEL_DOWNLOADS_ENABLED: &str = "local_model_downloads_enabled";
pub const HISTORY_RETENTION: &str = "history_retention";
pub const GITHUB_USERNAME: &str = "github_username";
pub(crate) const T3_CONNECTION: &str = "t3_connection";
pub(crate) const T3_DICTIONARY_OWNERSHIP: &str = "t3_dictionary_ownership";
pub(crate) const T3_CREDENTIAL_CLEANUP: &str = "t3_credential_cleanup";
pub(crate) const T3_INTEGRATION: &str = "t3_integration";
pub(crate) const KEY_T3_INTEGRATION: &str = "key_t3_integration";
pub(crate) const T3_INTEGRATION_ALTERNATE: &str = "t3_integration_alternate";
pub(crate) const KEY_T3_INTEGRATION_ALTERNATE: &str = "key_t3_integration_alternate";
/// Changed only by `browser_apps_set`, never through `save_setting` or by an agent.
pub(crate) const BROWSER_APPS: &str = "browser_apps";
pub(crate) const GITHUB_COMMIT_CACHE: &str = "github_commit_cache";
/// Whether the secret store has a GitHub login, for whom, and why the last one ended. Never the
/// login itself. Only `github_login` writes it.
pub(crate) const GITHUB_SIGN_IN: &str = "github_sign_in";
pub const AUTOSTART_ENABLED: &str = "autostart_enabled";
pub const CAPS_LOCK_UPPERCASE: &str = "caps_lock_uppercase_enabled";
pub const DEFAULT_CLIPBOARD_PHRASE: &str = "paste clipboard here";
pub(crate) const DEFAULT_SEND_PHRASE: &str = "okay, send it";
pub const LOCAL_MODEL_MEMORY_POLICY: &str = "local_model_memory_policy";
pub const ANALYTICS_ENABLED: &str = "analytics_enabled";
pub(crate) const LEGAL_INSTALL_SECRET: &str = "legal_install_secret";
pub(crate) const KEY_LEGAL_INSTALL_SECRET: &str = "key_legal_install_secret";

pub const DEFAULT_TONES: &[&str] = &["casual", "formal", "very_casual"];
pub const CLEANUP_INTENSITIES: &[&str] = &["none", "rules", "light", "medium", "high"];
pub const HISTORY_RETENTION_OPTIONS: &[&str] = &["7 days", "30 days", "90 days", "Forever"];
pub const LOCAL_MODEL_MEMORY_POLICY_OPTIONS: &[&str] = &[
    "keep_loaded",
    "unload_after_5m",
    "unload_after_15m",
    "unload_immediately",
];

pub fn is_supported_default_tone(value: &str) -> bool {
    DEFAULT_TONES.contains(&value)
}

pub fn is_supported_cleanup_intensity(value: &str) -> bool {
    CLEANUP_INTENSITIES.contains(&value)
}

pub fn is_supported_history_retention(value: &str) -> bool {
    HISTORY_RETENTION_OPTIONS.contains(&value)
}

pub fn is_supported_local_model_memory_policy(value: &str) -> bool {
    LOCAL_MODEL_MEMORY_POLICY_OPTIONS.contains(&value)
}

/// Screen edges the desktop dictation pill can sit on. The first is the default.
pub const PILL_EDGE_OPTIONS: &[&str] = &["bottom", "top", "left", "right"];

pub fn is_supported_pill_edge(value: &str) -> bool {
    PILL_EDGE_OPTIONS.contains(&value)
}

pub const INTERFACE_FONT_OPTIONS: &[&str] = &["default", "system", "mono"];

pub fn is_supported_interface_font(value: &str) -> bool {
    INTERFACE_FONT_OPTIONS.contains(&value)
}

pub fn history_retention_days(value: &str) -> Option<i64> {
    match value {
        "7 days" => Some(7),
        "30 days" => Some(30),
        "90 days" => Some(90),
        _ => None,
    }
}

mod config;
#[cfg(test)]
mod tests;

pub use config::*;

/// One setting used to stand for both directions. This writes the second one even when it is off,
/// or a later start would copy what someone turns on in the meantime.
pub fn split_sync_muting(settings: &SettingsHandle) -> Result<(), String> {
    if settings.get(SYNC_MUTE_ALLOWED).is_some() {
        return Ok(());
    }
    let both = settings.get(SYNC_MUTING_ENABLED).and_then(|v| v.as_bool()) == Some(true);
    settings.save_value(SYNC_MUTE_ALLOWED, Value::Bool(both))
}

pub fn migrate_contextual_formatting(settings: &SettingsHandle) -> Result<(), String> {
    if settings.get(CONTEXTUAL_FORMATTING).is_some() {
        return Ok(());
    }

    let legacy = |key: &str| settings.get(key).and_then(|v| v.as_bool());
    let (caps, spacing) = (legacy(CONTEXTUAL_CAPS), legacy(AUTO_SPACING));
    if caps.is_none() && spacing.is_none() {
        return Ok(());
    }

    let merged = caps.unwrap_or(true) && spacing.unwrap_or(true);
    settings.set(CONTEXTUAL_FORMATTING, Value::Bool(merged))?;
    settings.save()
}
