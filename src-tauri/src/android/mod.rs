#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
mod app_dictation;

#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
pub mod bridge;

#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
pub mod local_ai;

#[cfg(target_os = "android")]
pub mod updater;

#[cfg(target_os = "android")]
pub mod permissions_plugin {
    use serde::de::DeserializeOwned;
    use serde_json::Value;
    use tauri::{plugin::PluginHandle, AppHandle, Manager, Runtime};

    const PLUGIN_IDENTIFIER: &str = "com.verenu.app";
    const PLUGIN_CLASS: &str = "VerenuPermissionPlugin";

    pub fn init<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
        tauri::plugin::Builder::new("verenu-permissions")
            .setup(|app, api| {
                let handle = api.register_android_plugin(PLUGIN_IDENTIFIER, PLUGIN_CLASS)?;
                app.manage(handle);
                Ok(())
            })
            .build()
    }

    pub async fn run<R: Runtime, T: DeserializeOwned>(
        app: &AppHandle<R>,
        command: &str,
        payload: impl serde::Serialize,
    ) -> Result<T, String> {
        let handle = app.state::<PluginHandle<R>>();
        handle
            .run_mobile_plugin_async(command, payload)
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn snapshot<R: Runtime>(app: &AppHandle<R>) -> Result<Value, String> {
        // Android's generated plugin dispatcher expects an object payload even
        // for commands with no arguments. Passing unit serializes to `null`,
        // which is rejected before the Kotlin command is invoked on some
        // Tauri Android versions. Keep the no-argument call JSON-shaped.
        run(app, "snapshot", serde_json::json!({})).await
    }
}

/// The GitHub login is only for Rust. Tauri hands a page's command on to Kotlin when nothing in
/// Rust takes it, so these are refused before that. The plugin's permissions leave them out too.
#[cfg(any(target_os = "android", test))]
fn is_for_rust_only(command: &str) -> bool {
    command.replace(['_', '-'], "").to_ascii_lowercase().contains("githublogin")
}

#[cfg(test)]
#[test]
fn a_page_cannot_reach_the_github_login_on_android() {
    let kotlin = include_str!("../../android/kotlin/com/verenu/app/VerenuSecurityPlugin.kt");
    for command in ["readGithubLogin", "saveGithubLogin", "deleteGithubLogin"] {
        assert!(kotlin.contains(&format!("fun {command}(")) && is_for_rust_only(command), "{command}");
    }
    assert!(is_for_rust_only("read_github_login") && !is_for_rust_only("getCredentialStatus") && !is_for_rust_only("saveCredential"));
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("permissions/verenu-security");
    for file in std::fs::read_dir(directory).unwrap() {
        assert!(!std::fs::read_to_string(file.unwrap().path()).unwrap().to_lowercase().contains("github"));
    }
    // The bridge for other parts of Android, and everything that hands out keys, know nothing of it.
    let keystore = include_str!("../../android/kotlin/com/verenu/app/VerenuKeystore.kt");
    let providers = keystore.split("KNOWN_PROVIDERS = listOf(").nth(1).unwrap().split(')').next().unwrap();
    assert!(!providers.contains("github"));
    assert!(!include_str!("bridge.rs").to_lowercase().contains("github") && !include_str!("../../android/kotlin/com/verenu/app/VerenuBridge.kt").to_lowercase().contains("github"));
}

#[cfg(target_os = "android")]
pub mod security_plugin {
    use tauri::{plugin::PluginHandle, AppHandle, Manager, Runtime};

    struct SecurityHandle<R: Runtime>(PluginHandle<R>);

    #[derive(serde::Deserialize)]
    pub struct LegalIdentity {
        pub id: String,
        pub secret: String,
    }

    const PLUGIN_IDENTIFIER: &str = "com.verenu.app";
    const PLUGIN_CLASS: &str = "VerenuSecurityPlugin";

    pub fn init<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
        tauri::plugin::Builder::new("verenu-security")
            .invoke_handler(|invoke| {
                let refused = super::is_for_rust_only(invoke.message.command());
                if refused { invoke.resolver.reject("Not available"); }
                refused
            })
            .setup(|app, api| {
                let handle = api.register_android_plugin(PLUGIN_IDENTIFIER, PLUGIN_CLASS)?;
                app.manage(SecurityHandle(handle));
                Ok(())
            })
            .build()
    }

    async fn run<R: Runtime, T: serde::de::DeserializeOwned>(app: &AppHandle<R>, command: &str) -> Result<T, String> {
        app.state::<SecurityHandle<R>>()
            .0
            .run_mobile_plugin_async(command, serde_json::json!({}))
            .await
            .map_err(|error| error.to_string())
    }

    pub async fn legal_identity<R: Runtime>(app: &AppHandle<R>) -> Result<LegalIdentity, String> {
        run(app, "legalIdentity").await
    }

    pub async fn delete_provider_credentials<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        run::<R, serde_json::Value>(app, "deleteProviderCredentials").await.map(|_| ())
    }

    pub async fn delete_legal_identity<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        run::<R, serde_json::Value>(app, "deleteLegalIdentity").await.map(|_| ())
    }

    /// The GitHub login in the Android Keystore. These block, and go to Kotlin without passing
    /// through the page or the local bridge. Errors carry no details.
    pub(crate) fn save_github_login(app: &AppHandle, name: &str, value: &str) -> Result<(), ()> {
        app.state::<SecurityHandle<tauri::Wry>>().0
            .run_mobile_plugin::<serde_json::Value>("saveGithubLogin", serde_json::json!({ "name": name, "value": value }))
            .map(|_| ()).map_err(|_| ())
    }

    pub(crate) fn read_github_login(app: &AppHandle, name: &str) -> Result<Option<crate::github_login::Secret>, ()> {
        #[derive(serde::Deserialize)]
        struct Answer { value: Option<crate::github_login::Secret> }
        app.state::<SecurityHandle<tauri::Wry>>().0
            .run_mobile_plugin::<Answer>("readGithubLogin", serde_json::json!({ "name": name }))
            .map(|answer| answer.value).map_err(|_| ())
    }

    pub(crate) fn delete_github_login(app: &AppHandle, name: &str) -> Result<(), ()> {
        app.state::<SecurityHandle<tauri::Wry>>().0
            .run_mobile_plugin::<serde_json::Value>("deleteGithubLogin", serde_json::json!({ "name": name }))
            .map(|_| ()).map_err(|_| ())
    }

    pub async fn restart_for_deletion<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        run::<R, serde_json::Value>(app, "restartForDeletion").await.map(|_| ())
    }
}

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

pub const ANDROID_PILL_SCREEN_POSITIONS: [&str; 9] = [
    "screen-top-left",
    "screen-top",
    "screen-top-right",
    "screen-left",
    "screen-right",
    "screen-bottom-left",
    "screen-bottom",
    "screen-bottom-right",
    "punch-hole",
];

pub const ANDROID_PILL_POSITIONS: [&str; 12] = [
    "field",
    "keyboard-left",
    "keyboard-right",
    "screen-top-left",
    "screen-top",
    "screen-top-right",
    "screen-left",
    "screen-right",
    "screen-bottom-left",
    "screen-bottom",
    "screen-bottom-right",
    "punch-hole",
];
pub const DEFAULT_ANDROID_PILL_POSITION: &str = "field";

pub const DEFAULT_ANDROID_PILL_DOCK_POSITION: &str = "screen-bottom";

fn is_free_pill_position(value: &str) -> bool {
    let fraction = |part: &str| {
        part.len() <= 8
            && part.starts_with(['0', '1'])
            && part.parse::<f32>().is_ok_and(|at| (0.0..=1.0).contains(&at))
    };
    value
        .strip_prefix("free:")
        .and_then(|spot| spot.split_once(','))
        .is_some_and(|(x, y)| fraction(x) && fraction(y))
}

pub fn is_android_pill_position(value: &str) -> bool {
    ANDROID_PILL_POSITIONS.contains(&value) || is_free_pill_position(value)
}

pub fn is_android_pill_dock_position(value: &str) -> bool {
    ANDROID_PILL_SCREEN_POSITIONS.contains(&value) || is_free_pill_position(value)
}

pub const ANDROID_MIN_SDK: u32 = 26;

pub const ANDROID_TARGET_SDK: u32 = 36;

pub const ANDROID_SUPPORTED_ABI: &str = "arm64-v8a";

pub const LOCAL_AI_ANDROID_UNSUPPORTED_REASON: &str = "Local AI needs Android 9 or newer and a build with bundled inference runtimes. Update Android or reinstall a build with local AI support. Cloud providers are still available.";

pub fn local_ai_supported_on_android() -> bool {
    local_ai::supported()
}

pub fn should_show_overlay(keyboard_visible: bool, has_editable_focus: bool) -> bool {
    keyboard_visible && has_editable_focus
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayState {
    Hidden,
    VisibleIdle,
    Recording,
    Transcribing,
    Cleaning,
    Inserting,
    Error,
    Cancelled,
}

impl OverlayState {
    pub fn is_visible(self) -> bool {
        !matches!(self, OverlayState::Hidden)
    }

    pub fn is_dictation_active(self) -> bool {
        matches!(
            self,
            OverlayState::Recording
                | OverlayState::Transcribing
                | OverlayState::Cleaning
                | OverlayState::Inserting
        )
    }

    pub fn on_keyboard_hidden(self) -> OverlayState {
        if self.is_dictation_active() {
            self
        } else {
            OverlayState::Hidden
        }
    }

    pub fn on_keyboard_shown(self) -> OverlayState {
        match self {
            OverlayState::Hidden => OverlayState::VisibleIdle,
            other => other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AndroidPermission {
    Microphone,
    AccessibilityService,
    BatteryExemption,
    Notifications,
}

pub fn permission_rationale(permission: AndroidPermission) -> &'static str {
    match permission {
        AndroidPermission::Microphone => {
            "Verenu needs microphone access to record your dictation. Audio is transcribed and then discarded; recordings never leave the device except as an encrypted transcription request to the provider you configured."
        }
        AndroidPermission::AccessibilityService => {
            "Verenu uses an Accessibility Service to see when the keyboard is open, show the dictation pill, read which app you're typing in (for per-app Contexts), and insert the dictated text into the focused field. It never reads passwords, never clicks for you, and never runs when the keyboard is closed."
        }
        AndroidPermission::BatteryExemption => {
            "Some manufacturers aggressively kill background audio. Exempting Verenu from battery optimization keeps recordings from being cut off mid-sentence. Verenu only records after you tap the pill, and stops when you tap Stop."
        }
        AndroidPermission::Notifications => {
            "Verenu posts a status notification while recording so Android keeps the microphone alive and you can see — and stop — a dictation from anywhere."
        }
    }
}

pub fn permission_is_required(permission: AndroidPermission) -> bool {
    matches!(
        permission,
        AndroidPermission::Microphone | AndroidPermission::AccessibilityService
    )
}

#[cfg(target_os = "android")]
pub fn is_browser_package(package: &str) -> bool {
    matches!(
        package.trim().to_ascii_lowercase().as_str(),
        "com.android.chrome"
            | "com.chrome.beta"
            | "com.chrome.dev"
            | "com.chrome.canary"
            | "org.mozilla.firefox"
            | "org.mozilla.firefox_beta"
            | "org.mozilla.fenix"
            | "com.brave.browser"
            | "com.microsoft.emmx"
            | "com.sec.android.app.sbrowser"
            | "com.opera.browser"
            | "com.opera.mini.native"
            | "com.duckduckgo.mobile.android"
            | "com.vivaldi.browser"
            | "com.kiwibrowser.browser"
    )
}

pub const MAX_CREDENTIAL_BYTES: usize = 16 * 1024;

pub fn credential_input(provider: &str, key: &str) -> Result<(String, String), String> {
    let canonical_provider = match provider.trim().to_ascii_lowercase().as_str() {
        crate::data::store::GROQ => crate::data::store::GROQ,
        crate::data::store::OPENAI => crate::data::store::OPENAI,
        crate::data::store::GOOGLE => crate::data::store::GOOGLE,
        crate::data::store::ASSEMBLYAI => crate::data::store::ASSEMBLYAI,
        crate::data::store::OPENROUTER => crate::data::store::OPENROUTER,
        crate::data::store::XAI => crate::data::store::XAI,
        _ => return Err("Unknown provider".to_string()),
    };
    let normalized_key = key
        .trim()
        .trim_end_matches(|c: char| c == '\0' || c.is_control())
        .trim();
    if normalized_key.len() > MAX_CREDENTIAL_BYTES {
        return Err("Credential is too large".to_string());
    }
    Ok((canonical_provider.to_string(), normalized_key.to_string()))
}

fn credential_cache() -> &'static Mutex<HashMap<String, String>> {
    static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn protected_credential_providers() -> &'static Mutex<HashSet<String>> {
    static PROTECTED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    PROTECTED.get_or_init(|| Mutex::new(HashSet::new()))
}

fn cache_key(provider: &str) -> String {
    provider.trim().to_lowercase()
}

fn cache_credential(provider: String, key: &str) {
    let key = key.trim();
    let mut cache = credential_cache().lock().unwrap_or_else(|e| e.into_inner());
    if key.is_empty() {
        cache.remove(&provider);
    } else {
        cache.insert(provider, key.to_string());
    }
}

pub fn provide_credential(provider: &str, key: &str) {
    let provider = cache_key(provider);
    let protected = protected_credential_providers()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&provider);
    if !protected {
        cache_credential(provider, key);
    }
}

pub fn replace_credential(provider: &str, key: &str) {
    let provider = cache_key(provider);
    cache_credential(provider.clone(), key);
    protected_credential_providers()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(provider);
}

#[cfg(any(target_os = "android", test))]
pub fn cached_credential(provider: &str) -> String {
    credential_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&cache_key(provider))
        .cloned()
        .unwrap_or_default()
}

#[cfg(test)]
pub fn has_cached_credential(provider: &str) -> bool {
    !cached_credential(provider).is_empty()
}

pub fn clear_credentials() {
    credential_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    protected_credential_providers()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
}

#[cfg(test)]
pub(crate) fn test_serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_positions_stay_in_step_with_the_kotlin_overlay() {
        let kotlin = include_str!("../../android/kotlin/com/verenu/app/VerenuPillPlacement.kt");
        for position in ANDROID_PILL_POSITIONS {
            assert!(
                kotlin.contains(&format!("\"{position}\"")),
                "VerenuPillPlacement.kt does not know {position}"
            );
        }
        for position in ANDROID_PILL_SCREEN_POSITIONS {
            assert!(
                ANDROID_PILL_POSITIONS.contains(&position),
                "{position} is a dock position but not a valid pill position"
            );
        }
        assert!(kotlin.contains(&format!("\"{DEFAULT_ANDROID_PILL_POSITION}\"")));
        assert!(kotlin.contains(&format!("\"{DEFAULT_ANDROID_PILL_DOCK_POSITION}\"")));
        assert!(ANDROID_PILL_SCREEN_POSITIONS.contains(&DEFAULT_ANDROID_PILL_DOCK_POSITION));
        assert!(kotlin.contains("\"free:\""));
    }

    #[test]
    fn a_dropped_pill_position_is_two_fractions() {
        for good in ["free:0.0000,1.0000", "free:0.2513,0.9999", "free:1,0"] {
            assert!(is_android_pill_position(good), "{good}");
            assert!(is_android_pill_dock_position(good), "{good}");
        }
        for bad in [
            "free:", "free:0.5", "free:0.5,", "free:0.1,0.2,0.3", "free:1.5,0", "free:-0.1,0",
            "free:NaN,0", "free:inf,0", "free: 0.5,0.5", "free:1e-1,0.00000000001", "floating",
        ] {
            assert!(!is_android_pill_position(bad), "{bad}");
        }
        assert!(is_android_pill_position("field"));
        assert!(!is_android_pill_dock_position("field"));
        assert!(!is_android_pill_dock_position("keyboard-left"));
    }

    #[test]
    fn credential_input_canonicalizes_provider_and_bounds_secret() {
        let (provider, key) = credential_input("  GROQ ", "  gsk-test\0\r\n  ").unwrap();
        assert_eq!(provider, "groq");
        assert_eq!(key, "gsk-test");
        assert!(credential_input("unknown", "key").is_err());
        assert!(credential_input("groq", &"x".repeat(MAX_CREDENTIAL_BYTES + 1)).is_err());
    }

    #[test]
    fn credential_cache_round_trips_and_clears() {
        let _serial = test_serial();
        clear_credentials();
        assert_eq!(cached_credential("groq"), "");
        assert!(!has_cached_credential("groq"));
        provide_credential("groq", "  gsk-test  ");
        assert_eq!(cached_credential("GROQ"), "gsk-test");
        assert!(has_cached_credential("groq"));
        provide_credential("groq", "");
        assert!(!has_cached_credential("groq"));
        provide_credential("openai", "sk-test");
        clear_credentials();
        assert!(!has_cached_credential("openai"));
    }
}
