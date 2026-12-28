use super::*;

#[tauri::command]
pub fn analytics_setup_event(
    app: AppHandle,
    event: String,
    step: Option<String>,
    duration_ms: Option<u64>,
    result: Option<String>,
    provider: Option<String>,
    reason: Option<String>,
) -> Result<(), String> {
    if event == "setup_provider_selected" {
        let provider = provider.ok_or("Setup provider is required")?;
        crate::analytics::with(&app, |analytics| analytics.setup_provider_selected(&provider));
        return Ok(());
    }
    if event == "setup_blocked" {
        let step = step.ok_or("Setup step is required")?;
        let reason = reason.ok_or("Setup block reason is required")?;
        crate::analytics::with(&app, |analytics| analytics.setup_blocked(&step, &reason));
        return Ok(());
    }
    let event_name = match event.as_str() {
        "setup_started" => "setup_started",
        "setup_step_viewed" => "setup_step_viewed",
        "setup_step_completed" => "setup_step_completed",
        "setup_step_duration" => "setup_step_duration",
        "setup_completed" => "setup_completed",
        _ => return Err("Unsupported analytics setup event".to_owned()),
    };
    let allowed_step = match step.as_deref() {
        None => None,
        Some("intro") => Some("intro"),
        Some("analytics") => Some("analytics"),
        Some("provider") => Some("provider"),
        Some("api_key") => Some("api_key"),
        Some("permissions") => Some("permissions"),
        Some("models") => Some("models"),
        Some("writing_style") => Some("writing_style"),
        Some("language") => Some("language"),
        Some("audio_environment") => Some("audio_environment"),
        Some("try_it") => Some("try_it"),
        Some("done") => Some("done"),
        Some(_) => return Err("Unsupported analytics setup step".to_owned()),
    };
    if matches!(
        event_name,
        "setup_step_viewed" | "setup_step_completed" | "setup_step_duration"
    ) && allowed_step.is_none()
    {
        return Err("Setup step is required".to_owned());
    }
    if event_name == "setup_step_duration" && duration_ms.is_none() {
        return Err("Setup step duration is required".to_owned());
    }
    let step_result = match result.as_deref() {
        None => None,
        Some("completed") => Some("completed"),
        Some("skipped") => Some("skipped"),
        Some("jumped") => Some("jumped"),
        Some(_) => return Err("Unsupported analytics setup result".to_owned()),
    };
    crate::analytics::with(&app, |analytics| {
        if event_name == "setup_step_duration" {
            analytics
                .setup_step_duration(allowed_step.unwrap_or("unknown"), duration_ms.unwrap_or(0));
        } else {
            analytics.setup_event(event_name, allowed_step, step_result);
        }
    });
    if event_name == "setup_completed" {
        crate::analytics::report_setup_settings(&app);
    }
    Ok(())
}

#[tauri::command]
pub fn analytics_frontend_exception(
    app: AppHandle,
    kind: String,
    handled: bool,
    class: Option<String>,
    frames: Option<Vec<crate::analytics::BundlePosition>>,
) -> Result<(), String> {
    let code = match kind.as_str() {
        "frontend_unhandled" => "frontend_unhandled",
        "frontend_handled" => "frontend_handled",
        _ => return Err("Unsupported frontend analytics exception".to_owned()),
    };
    let location = crate::analytics::locate_in_interface(&app, &frames.unwrap_or_default());
    crate::analytics::with(&app, |analytics| {
        analytics.capture_frontend_exception(code, handled, class.as_deref().unwrap_or_default(), location);
    });
    Ok(())
}
