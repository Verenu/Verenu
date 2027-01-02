use crate::android::{self, AndroidPermission, OverlayState};
use tauri::{AppHandle, Emitter, Manager};

#[cfg(all(
    debug_assertions,
    feature = "android-local-testing",
    target_os = "android"
))]
#[tauri::command]
pub async fn android_test_local_audio(app: AppHandle, wav_base64: String) -> Result<(), String> {
    use base64::Engine;
    use tauri::Manager;
    let settings = crate::data::store::settings_snapshot(&app)?;
    let selected = |key| {
        settings
            .get(key)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
    };
    if !selected(crate::data::store::TRANSCRIPTION_DEFAULT_MODEL).starts_with("local/")
        || !selected(crate::data::store::CLEANUP_DEFAULT_MODEL).starts_with("local/")
    {
        return Err("Android local fixtures require local transcription and cleanup models".into());
    }
    for key in [
        crate::data::store::TRANSCRIPTION_FALLBACK_MODELS,
        crate::data::store::CLEANUP_FALLBACK_MODELS,
    ] {
        if settings
            .get(key)
            .and_then(serde_json::Value::as_array)
            .is_some_and(|models| !models.is_empty())
        {
            return Err("Android local fixtures require empty fallback chains".into());
        }
    }
    if wav_base64.len() > 6 * 1024 * 1024 {
        return Err("Test audio is limited to 120 seconds".into());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(wav_base64)
        .map_err(|_| "Invalid fixture encoding")?;
    let mut reader =
        hound::WavReader::new(std::io::Cursor::new(bytes)).map_err(|_| "Invalid WAV fixture")?;
    let spec = reader.spec();
    if spec.channels != 1
        || spec.sample_rate != 16_000
        || spec.bits_per_sample != 16
        || spec.sample_format != hound::SampleFormat::Int
        || reader.duration() > 120 * 16_000
    {
        return Err("Use 16 kHz mono PCM16 WAV audio, at most 120 seconds".into());
    }
    let samples = reader
        .samples::<i16>()
        .map(|s| s.map(|v| f32::from(v) / 32768.0))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "Invalid fixture samples")?;
    let duration = samples.len() as u64 * 1000 / 16_000;
    let audio = crate::pipeline::CapturedAudio::from_samples(samples, 16_000, duration);
    let db = app.state::<crate::DbHandle>();
    let context = crate::data::db::query_context(&db, crate::data::db::EVERYWHERE_CONTEXT_ID)
        .map_err(|e| e.to_string())?;
    let state = app.state::<crate::pipeline::SharedState>().inner().clone();
    crate::pipeline::run_provided_audio(
        app,
        state,
        audio,
        crate::core::context::ResolvedContextIdentity::from_context(&context),
        "android-local-fixture".into(),
        None,
    )
    .await
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidPlatformInfo {
    pub is_android_runtime: bool,
    pub min_sdk: u32,
    pub target_sdk: u32,
    pub supported_abi: String,
    pub local_ai_supported: bool,
    pub local_ai_unsupported_reason: String,
}

#[tauri::command]
pub fn android_get_platform_info() -> AndroidPlatformInfo {
    AndroidPlatformInfo {
        is_android_runtime: cfg!(target_os = "android"),
        min_sdk: android::ANDROID_MIN_SDK,
        target_sdk: android::ANDROID_TARGET_SDK,
        supported_abi: android::ANDROID_SUPPORTED_ABI.to_string(),
        local_ai_supported: android::local_ai_supported_on_android(),
        local_ai_unsupported_reason: if android::local_ai_supported_on_android() {
            String::new()
        } else {
            android::LOCAL_AI_ANDROID_UNSUPPORTED_REASON.to_string()
        },
    }
}

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AndroidOverlayDecision {
    pub state: OverlayState,
    pub visible: bool,
    pub dictation_active: bool,
}

pub fn android_on_keyboard_visibility(
    keyboard_visible: bool,
    has_editable_focus: bool,
    current: Option<OverlayState>,
) -> AndroidOverlayDecision {
    let state = current.unwrap_or(OverlayState::Hidden);
    let state = if android::should_show_overlay(keyboard_visible, has_editable_focus) {
        state.on_keyboard_shown()
    } else {
        state.on_keyboard_hidden()
    };
    AndroidOverlayDecision {
        visible: state.is_visible(),
        dictation_active: state.is_dictation_active(),
        state,
    }
}

#[tauri::command]
pub fn android_permission_rationale() -> Vec<serde_json::Value> {
    [
        AndroidPermission::Microphone,
        AndroidPermission::AccessibilityService,
        AndroidPermission::BatteryExemption,
        AndroidPermission::Notifications,
    ]
    .into_iter()
    .map(|permission| {
        let name = match permission {
            AndroidPermission::Microphone => "microphone",
            AndroidPermission::AccessibilityService => "accessibility_service",
            AndroidPermission::BatteryExemption => "battery_exemption",
            AndroidPermission::Notifications => "notifications",
        };
        serde_json::json!({
            "id": name,
            "required": android::permission_is_required(permission),
            "rationale": android::permission_rationale(permission),
        })
    })
    .collect()
}

#[tauri::command]
pub fn android_keystore_save(provider: String, key: String) -> Result<(), String> {
    let (provider, normalized) = crate::android::credential_input(&provider, &key)?;
    crate::android::replace_credential(&provider, &normalized);
    crate::android::bridge::stage_keystore_rotation(&provider, &normalized);
    log::info!(
        "android keystore: staged rotation provider={provider} key_len={}",
        normalized.len()
    );
    Ok(())
}

#[tauri::command]
pub async fn android_request_permission(
    app: AppHandle,
    permission: AndroidPermission,
) -> Result<(), String> {
    log::info!("android permission request: {permission:?}");
    #[cfg(target_os = "android")]
    {
        let snapshot = crate::android::permissions_plugin::run::<_, serde_json::Value>(
            &app,
            "request",
            serde_json::json!({ "permission": permission }),
        )
        .await?;
        let (key, kind) = match permission {
            AndroidPermission::Microphone => ("microphone", "microphone"),
            AndroidPermission::AccessibilityService => ("accessibility_service", "accessibility"),
            AndroidPermission::BatteryExemption => ("battery_exemption", "battery"),
            AndroidPermission::Notifications => ("notifications", "notifications"),
        };
        let status = if snapshot[key] == "granted" { "granted" } else { "denied" };
        crate::analytics::with(&app, |analytics| analytics.permission_event(kind, status));
        app.emit("verenu:android-permission-snapshot", snapshot)
            .map_err(|error| error.to_string())?;
        return Ok(());
    }

    #[cfg(not(target_os = "android"))]
    {
        let _ = app.emit(
            "verenu:android-request-permission",
            serde_json::json!({ "permission": permission }),
        );
        Ok(())
    }
}

#[tauri::command]
pub async fn android_read_permissions(app: AppHandle) -> Result<serde_json::Value, String> {
    #[cfg(target_os = "android")]
    {
        return crate::android::permissions_plugin::snapshot(&app).await;
    }

    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(serde_json::json!({
            "microphone": "not_asked",
            "accessibility_service": "not_asked",
            "battery_exemption": "not_asked",
            "notifications": "not_asked"
        }))
    }
}

/// Milliseconds until the pill comes back after the user dropped it on the hide area.
#[tauri::command]
pub async fn android_pill_hidden_ms(app: AppHandle) -> Result<u64, String> {
    pill_visibility(&app, "pillHidden").await
}

/// Brings a hidden pill back now.
#[tauri::command]
pub async fn android_show_pill(app: AppHandle) -> Result<u64, String> {
    pill_visibility(&app, "showPill").await
}

#[cfg(target_os = "android")]
async fn pill_visibility(app: &AppHandle, command: &str) -> Result<u64, String> {
    let answer: serde_json::Value =
        crate::android::permissions_plugin::run(app, command, serde_json::json!({})).await?;
    Ok(answer["remainingMs"].as_u64().unwrap_or(0))
}

#[cfg(not(target_os = "android"))]
async fn pill_visibility(_app: &AppHandle, _command: &str) -> Result<u64, String> {
    Ok(0)
}

#[tauri::command]
pub async fn android_on_permission_revoked(
    app: AppHandle,
    permission: AndroidPermission,
) -> Result<(), String> {
    let cancellation = if matches!(permission, AndroidPermission::Microphone) {
        crate::commands::stop_recording(app.clone(), app.state::<crate::pipeline::SharedState>())
            .await
    } else {
        Ok(())
    };
    if matches!(
        permission,
        AndroidPermission::Microphone | AndroidPermission::AccessibilityService
    ) {
        android::clear_credentials();
    }
    let _ = app.emit(
        "verenu:android-permission-revoked",
        serde_json::json!({ "permission": permission }),
    );
    cancellation
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_visibility_command_drives_overlay() {
        let shown = android_on_keyboard_visibility(true, true, None);
        assert_eq!(shown.state, OverlayState::VisibleIdle);
        assert!(shown.visible);
        assert!(!shown.dictation_active);

        let hidden = android_on_keyboard_visibility(false, true, None);
        assert_eq!(hidden.state, OverlayState::Hidden);
        assert!(!hidden.visible);

        let no_focus = android_on_keyboard_visibility(true, false, None);
        assert_eq!(no_focus.state, OverlayState::Hidden);

        let flight = android_on_keyboard_visibility(false, false, Some(OverlayState::Recording));
        assert_eq!(flight.state, OverlayState::Recording);
        assert!(flight.dictation_active);
    }

    #[test]
    fn keystore_save_stages_rotation() {
        let _serial = crate::android::test_serial();
        crate::android::clear_credentials();
        crate::android::bridge::clear_keystore_rotation_for_tests();
        android_keystore_save("google".to_string(), "AIza-test".to_string()).unwrap();
        assert!(android::has_cached_credential("google"));
        assert!(crate::android::bridge::has_keystore_rotation());
        android_keystore_save("google".to_string(), "".to_string()).unwrap();
        assert!(!android::has_cached_credential("google"));
        assert!(crate::android::bridge::has_keystore_rotation());
        crate::android::bridge::clear_keystore_rotation_for_tests();
    }
}
