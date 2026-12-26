//! Answers for the `diagnostics` permission.
//!
//! Dictated text must never leave through here, whatever a log, an error or a setting
//! holds. Every value is therefore built from numbers, flags, fixed labels, ids the
//! user selected, or a message rebuilt by `system::public_log`. The app's own
//! diagnostics page shows more, because it is on the user's screen.
use crate::commands;
use crate::data::{credentials, db, store};
use crate::system::diagnostics::{DiagnosticsSnapshot, FailureGroup, LogLevel, PipelineTrace};
use crate::system::dictation_records::{self, id, DictationRecord};
use crate::system::public_log;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use tauri::{AppHandle, Manager};

const RECENT_WARNINGS: usize = 50;
const RECENT_PIPELINES: usize = 10;

pub async fn snapshot(app: &AppHandle) -> Result<Value, String> {
    let internal =
        commands::get_diagnostics_snapshot(app.clone(), app.state::<crate::SharedState>()).await?;
    let app = app.clone();
    commands::run_blocking("agent_diagnostics_snapshot", move || {
        let settings = store::settings_snapshot(&app)?;
        let records = dictation_records::recent();
        let environment = json!({
            "app": app_facts(),
            "permissions": {
                "accessibility": commands::get_accessibility_permission_status(),
                "microphone": commands::get_microphone_permission_status(),
            },
            "shortcuts": shortcuts(&crate::core::hotkey::shortcut_status::get_shortcut_status()),
            "microphone": microphone(&settings),
            "models": models(&app, &store::load_pipeline_config(&settings)),
            "integrations": {
                "t3": commands::t3_diagnostics(&settings),
                "sync_enabled": settings.get(store::SYNC_ENABLED).and_then(Value::as_bool).unwrap_or(false),
                "sync": internal.runtime.sync,
            },
        });
        let mut answer = json!({
            "generated_at_ms": internal.generated_at_ms,
            "problems": problems(&environment, &records, internal.generated_at_ms),
            "recording_now": internal.runtime.audio,
            "dictations": dictation_summary(&records),
            "runtime": {
                "auto_learn": internal.runtime.auto_learn,
                "cleanup_cache": internal.runtime.cleanup_cache,
                "window_chrome": internal.runtime.window_chrome,
            },
        });
        let answer_fields = answer.as_object_mut().expect("object");
        for part in [environment, activity(&internal)] {
            if let Value::Object(fields) = part {
                answer_fields.extend(fields);
            }
        }
        Ok(answer)
    })
    .await
}

fn app_facts() -> Value {
    let (channel, os_version) = crate::analytics::environment_facts();
    let variable = |name: &str| std::env::var(name).ok().map(|value| id(&value));
    json!({
        "version": env!("CARGO_PKG_VERSION"),
        "channel": channel,
        "install": install_type(),
        "os": std::env::consts::OS,
        "os_version": os_version,
        "arch": std::env::consts::ARCH,
        "desktop": variable("XDG_CURRENT_DESKTOP"),
        "session_type": variable("XDG_SESSION_TYPE"),
        "verbose_logging": crate::system::logger::is_verbose(),
        "dev_session": crate::is_dev_session(),
    })
}

fn install_type() -> &'static str {
    if cfg!(debug_assertions) {
        return "development";
    }
    #[cfg(target_os = "linux")]
    {
        use crate::system::linux_updater::Installation;
        match crate::system::linux_updater::installation() {
            Installation::Arch { .. } => "arch_package",
            Installation::AppImage { .. } => "appimage",
            Installation::Manual => "manual",
        }
    }
    #[cfg(not(target_os = "linux"))]
    "installer"
}

fn shortcuts(statuses: &[crate::core::hotkey::shortcut_status::ShortcutStatus]) -> Value {
    // `note` and the conflict description can quote the desktop's own binding names.
    statuses
        .iter()
        .map(|status| {
            json!({
                "id": id(&status.id),
                "requested": status.requested,
                "using": status.active,
                "active": status.active.is_some(),
                "conflict": status.conflict.is_some(),
            })
        })
        .collect()
}

fn microphone(settings: &store::SettingsSnapshot) -> Value {
    let config = store::load_audio_config(settings);
    let devices = crate::media::audio::list_input_devices();
    json!({
        // Device names can hold a person's name. `get_microphones` lists them.
        "selected": if config.device.is_some() { "specific_device" } else { "system_default" },
        "selected_available": config.device.as_ref().map(|device| devices.contains(device)),
        "input_devices": devices.len(),
        "gain": config.mic_gain,
        "noise_reduction": config.noise_reduction,
        "echo_cancellation": config.echo_cancellation,
        "exclusive": config.exclusive_mic,
    })
}

fn models(app: &AppHandle, config: &store::PipelineConfig) -> Value {
    let speech = app
        .try_state::<crate::local_stt::LocalTranscriptionManager>()
        .map(|manager| {
            let state = manager.state();
            let downloaded: Vec<String> = manager.list_models().unwrap_or_default()
                .into_iter().filter(|model| model.is_downloaded).map(|model| model.id).collect();
            json!({"downloaded": downloaded, "loaded": state.current_model_id, "loading": state.is_loading, "downloading": state.downloading_model_id})
        });
    let cleanup = app
        .try_state::<crate::local_llm::LocalLlmManager>()
        .map(|manager| {
            let state = manager.state();
            let downloaded: Vec<String> = manager.list_models().unwrap_or_default()
                .into_iter().filter(|model| model.is_downloaded).map(|model| model.id).collect();
            json!({"downloaded": downloaded, "loaded": state.current_model_id, "loading": state.is_loading, "downloading": state.downloading_model_id})
        });
    let ready = |model: &str, on_device: &Option<Value>| -> Value {
        let Some((provider, name)) = store::parse_model_id(model) else {
            return json!({"id": id(model), "ready": false, "missing": "model"});
        };
        let missing = match provider.as_str() {
            store::LOCAL => on_device
                .as_ref()
                .is_some_and(|state| !state["downloaded"].as_array().is_some_and(|ids| ids.iter().any(|id| *id == name.as_str())))
                .then_some("download"),
            store::APPLE_INTELLIGENCE => None,
            _ => {
                let needs_key = config.custom_providers.iter().find(|custom| custom.id == provider).is_none_or(|custom| custom.requires_key);
                (needs_key && !crate::is_dev_session() && !credentials::has(&provider)).then_some("api_key")
            }
        };
        json!({"id": id(model), "ready": missing.is_none(), "missing": missing})
    };
    let list = |models: &[String], on_device: &Option<Value>| -> Vec<Value> {
        models.iter().map(|model| ready(model, on_device)).collect()
    };
    json!({
        "transcription": {
            "selected": ready(&config.transcription_default_model, &speech),
            "fallbacks": list(&config.transcription_fallback_models, &speech),
            "language": id(&config.transcription_language),
            "dual_transcription": config.dual_transcription_enabled,
        },
        "cleanup": {
            "enabled": config.cleanup_enabled,
            "intensity": id(&config.cleanup_intensity),
            "selected": ready(&config.cleanup_default_model, &cleanup),
            "fallbacks": list(&config.cleanup_fallback_models, &cleanup),
        },
        "on_device": {"speech": speech, "cleanup": cleanup},
    })
}

/// Outcomes in this process, and how each provider last behaved.
fn dictation_summary(records: &[DictationRecord]) -> Value {
    let mut outcomes = BTreeMap::<&str, u64>::new();
    let mut providers = BTreeMap::<String, Value>::new();
    for record in records {
        *outcomes.entry(record.outcome).or_default() += 1;
        // Newest first, so the first entry of a provider is its latest state.
        for problem in &record.provider_problems {
            let entry = providers.entry(format!("{}/{}", problem.provider, problem.model)).or_insert_with(|| {
                json!({"last_result": problem.category, "last_used_ms": record.started_at_ms, "ok": 0, "failed": 0, "skipped": 0})
            });
            let count = if problem.called { "failed" } else { "skipped" };
            entry[count] = json!(entry[count].as_u64().unwrap_or(0) + 1);
        }
        for model in record.stages.iter().filter_map(|stage| stage.model.as_deref()) {
            let entry = providers.entry(model.trim_end_matches("/transcription").to_owned()).or_insert_with(|| {
                json!({"last_result": "ok", "last_used_ms": record.started_at_ms, "ok": 0, "failed": 0, "skipped": 0})
            });
            entry["ok"] = json!(entry["ok"].as_u64().unwrap_or(0) + 1);
        }
    }
    json!({
        "since_start": records.len(),
        "outcomes": outcomes,
        "providers": providers,
        "last": records.first(),
    })
}

fn problem(code: &str, severity: &str, detail: Value, next: &str) -> Value {
    json!({"code": code, "severity": severity, "detail": detail, "next": next})
}

/// What the app itself can tell is wrong, most serious first.
fn problems(environment: &Value, records: &[DictationRecord], now_ms: u64) -> Vec<Value> {
    let mut found = Vec::new();
    for permission in ["accessibility", "microphone"] {
        let status = &environment["permissions"][permission];
        if status != "authorized" {
            found.push(problem("permission_missing", "error", json!({"permission": permission, "status": status}), "Ask the user to allow it in the system's privacy settings, then restart Verenu."));
        }
    }
    for shortcut in environment["shortcuts"].as_array().into_iter().flatten() {
        if shortcut["active"] == false {
            found.push(problem("shortcut_not_active", if shortcut["id"] == "dictation" { "error" } else { "warning" }, json!({"shortcut": shortcut["id"]}), "Another app may own the shortcut, or the desktop portal did not register it. Settings > General shows the reason."));
        } else if shortcut["conflict"] == true {
            found.push(problem("shortcut_conflict", "warning", json!({"shortcut": shortcut["id"]}), "The desktop uses the same keys. Choose another shortcut in Settings > General."));
        }
    }
    let microphone = &environment["microphone"];
    if microphone["input_devices"] == 0 {
        found.push(problem("no_microphone", "error", Value::Null, "The system lists no input device. Check that a microphone is connected."));
    } else if microphone["selected_available"] == false {
        found.push(problem("selected_microphone_missing", "error", Value::Null, "Read `get_microphones` and the `microphone_device` setting, then choose a connected device."));
    }
    let models = &environment["models"];
    let mut selected = vec![("transcription", "error")];
    if models["cleanup"]["enabled"] == true && models["cleanup"]["intensity"] != "none" {
        selected.push(("cleanup", "warning"));
    }
    for (stage, severity) in selected {
        let model = &models[stage]["selected"];
        if model["ready"] == false {
            found.push(problem("model_not_ready", severity, json!({"stage": stage, "model": model["id"], "missing": model["missing"]}), "Add the provider's API key, download the on-device model, or choose another model in Settings > Models."));
        }
    }
    if let Some(last) = records.first() {
        if matches!(last.outcome, "failed" | "not_started") {
            found.push(problem("last_dictation_failed", "error", json!({"outcome": last.outcome, "failure": last.failure}), last.failure.map_or("Read `diagnostics.dictations`.", |failure| advice(failure.category))));
        }
        if last.cleanup == Some("failed") {
            found.push(problem("cleanup_unavailable", "warning", json!({"provider_problems": last.provider_problems}), "The transcript was inserted without cleanup. Check the cleanup provider."));
        }
    }
    let recent = &records[..records.len().min(5)];
    let discarded: Vec<_> = recent.iter().filter(|record| record.outcome == "discarded").filter_map(|record| record.failure).collect();
    if discarded.len() >= 3 {
        found.push(problem("recordings_discarded", "warning", json!({"of_last": recent.len(), "discarded": discarded}), advice(discarded[0].category)));
    }
    let summary = dictation_summary(records);
    for (model, state) in summary["providers"].as_object().into_iter().flatten() {
        let recently = state["last_used_ms"].as_u64().is_some_and(|at| now_ms.saturating_sub(at) < 30 * 60 * 1000);
        if state["last_result"] != "ok" && recently {
            found.push(problem("provider_failing", "warning", json!({"model": model, "last_result": state["last_result"], "failed": state["failed"]}), advice(state["last_result"].as_str().unwrap_or_default())));
        }
    }
    let t3 = &environment["integrations"]["t3"];
    if t3["expired"] == true || t3["last_pull_failed"] == true || t3["dictionary_failed"] == true {
        found.push(problem("t3_needs_attention", "warning", t3.clone(), "Reconnect with a fresh pairing link in Settings > Integrations. Saved skills keep working."));
    }
    found.sort_by_key(|problem| problem["severity"] != "error");
    found
}

fn advice(category: &str) -> &'static str {
    match category {
        "permission_missing" | "permission_denied" | "microphone_permission_missing" => "Ask the user to allow the permission in the system's privacy settings.",
        "network" => "Verenu could not reach the provider. Check the connection, a VPN, or a firewall.",
        "timeout" => "The provider took too long. Compare stage timings in `diagnostics.dictations`, or try another model.",
        "provider_unavailable" => "The provider answered with an error. Check its status page, or add a fallback model.",
        "auth_failed" => "The provider refused the API key. Ask the user to replace it in Settings > Providers.",
        "rate_limited" => "The provider's limit was reached. Wait, change the plan, or add a fallback model.",
        "request_rejected" => "The provider refused the request. Check the selected model and language.",
        "model_unavailable" => "The provider does not offer this model. Choose another in Settings > Models.",
        "not_configured" => "A model has no API key, or none is selected. Check `models` in this answer.",
        "local_model_failure" => "The on-device model failed. Check `models.on_device` and the memory policy.",
        "audio_empty" | "audio_too_quiet" | "vad_rejected" | "empty_response" => "Verenu heard no speech. Check the selected microphone, its mute state, and `microphone.gain`.",
        "audio_too_short" => "The shortcut was released too soon. Ask the user to hold it while speaking.",
        "no_input_device" => "The system lists no usable microphone. Check that one is connected, then compare `microphone` in `diagnostics.snapshot`.",
        "capture_failed" | "capture_initialization_failed" => "The microphone stopped or could not start. Check the device and whether another app holds it.",
        "insertion_failed" | "insertion_unavailable" => "The text was ready but could not be pasted. It is in the app's history and can be copied. Check the target app and `permissions`.",
        _ => "Read `diagnostics.dictations`, then `diagnostics.logs` with level `warn` around that time.",
    }
}

/// Logs, failures and timings from the app's internal diagnostics.
fn activity(internal: &DiagnosticsSnapshot) -> Value {
    let mut groups = BTreeMap::<String, Value>::new();
    for group in &internal.failure_groups {
        merge_failure_group(&mut groups, group);
    }
    let mut groups: Vec<Value> = groups.into_values().collect();
    groups.sort_by_key(|group| std::cmp::Reverse(group["last_seen_ms"].as_u64()));
    let mut warnings: Vec<_> = internal
        .logs
        .iter()
        .rev()
        .filter(|entry| matches!(entry.level, LogLevel::Warn | LogLevel::Error))
        .take(RECENT_WARNINGS)
        .map(public_log::log_entry)
        .collect();
    warnings.reverse();
    json!({
        "failure_groups": groups,
        "recent_warnings": warnings,
        "active_pipelines": internal.active_pipelines.iter().map(pipeline).collect::<Vec<_>>(),
        "recent_pipelines": internal.recent_pipelines.iter().rev().take(RECENT_PIPELINES).map(pipeline).collect::<Vec<_>>(),
        "operations": internal.operations,
        "resources": internal.current_resource,
        "health": internal.health,
    })
}

fn merge_failure_group(groups: &mut BTreeMap<String, Value>, group: &FailureGroup) {
    let public = public_log::failure(group.origin, &group.subsystem, group.operation.as_deref(), &group.representative_cause);
    let entry = groups.entry(public.fingerprint.clone()).or_insert_with(|| {
        json!({
            "fingerprint": public.fingerprint, "subsystem": group.subsystem, "operation": group.operation,
            "category": public.category, "message": public.cause, "source": public.source,
            "count": 0, "first_seen_ms": group.first_seen_ms, "last_seen_ms": group.last_seen_ms,
        })
    });
    entry["count"] = json!(entry["count"].as_u64().unwrap_or(0) + group.count);
    entry["first_seen_ms"] = json!(entry["first_seen_ms"].as_u64().unwrap_or(u64::MAX).min(group.first_seen_ms));
    entry["last_seen_ms"] = json!(entry["last_seen_ms"].as_u64().unwrap_or(0).max(group.last_seen_ms));
}

fn pipeline(trace: &PipelineTrace) -> Value {
    let spans: Vec<Value> = trace.spans.iter().map(|span| json!({
        "operation": span.operation, "outcome": span.outcome, "duration_ms": span.duration_ms,
        "started_at_ms": span.started_at_ms, "model": span.provider.as_deref().map(id), "measurements": span.measurements,
    })).collect();
    json!({
        "trace_id": trace.trace_id, "started_at_ms": trace.started_at_ms, "duration_ms": trace.duration_ms,
        "outcome": trace.outcome, "spans": spans,
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DictationQuery {
    limit: Option<usize>,
    since_ms: Option<u64>,
    #[serde(default)]
    problems_only: bool,
}

pub fn dictations(database: &db::Db, query: DictationQuery) -> anyhow::Result<Value> {
    let limit = query.limit.unwrap_or(20);
    anyhow::ensure!((1..=100).contains(&limit), "limit must be between 1 and 100");
    let since_ms = query.since_ms.unwrap_or(0);
    let retained = dictation_records::recent();
    let in_history: Vec<i64> = retained.iter().filter_map(|record| record.history_id).collect();
    let live: Vec<_> = retained
        .into_iter()
        .filter(|record| record.started_at_ms >= since_ms)
        .filter(|record| {
            !query.problems_only
                || !matches!(record.outcome, "delivered" | "cancelled")
                || record.cleanup == Some("failed")
                || record.delivery == Some("clipboard_fallback")
                || !record.provider_problems.is_empty()
        })
        .take(limit)
        .collect();
    let earlier = db::stored_dictations(database, since_ms, limit - live.len(), query.problems_only, &in_history)?;
    Ok(json!({
        "this_session": live,
        "earlier": earlier,
        "limits": "Newest first. `this_session` holds up to 100 dictations since Verenu started, with every outcome. `earlier` comes from history, which only keeps delivered dictations and has no applied settings. No dictated text, Context name, website or window title is included: use `get_contexts` for names, and `history.page` with `include_text` for text.",
    }))
}

#[cfg(test)]
pub(crate) mod tests;
