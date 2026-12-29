use super::*;

const PROVIDER_DELETION_KEYS: &[&str] = &[
    store::CUSTOM_PROVIDERS,
    store::TRANSCRIPTION_DEFAULT_MODEL, store::TRANSCRIPTION_FALLBACK_MODELS,
    store::TRANSCRIPTION_MODELS_BY_PROVIDER, store::TRANSCRIPTION_PROVIDER, store::TRANSCRIPTION_MODEL,
    store::CLEANUP_DEFAULT_MODEL, store::CLEANUP_FALLBACK_MODELS,
    store::CLEANUP_MODELS_BY_PROVIDER, store::CLEANUP_PROVIDER, store::CLEANUP_MODEL,
];

fn prepare_provider_deletion(
    snapshot: &store::SettingsSnapshot,
    current: &store::SettingsSnapshot,
    clear_credentials: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if PROVIDER_DELETION_KEYS.iter().any(|key| snapshot.get(key) != current.get(key)) {
        return Err("Settings changed while deleting the provider. Reload and try again.".into());
    }
    clear_credentials()
}

pub(super) fn clear_changed_custom_provider_keys(
    app: &AppHandle,
    previous: &store::SettingsSnapshot,
    next: &[crate::api::custom::CustomProvider],
) -> Result<(), String> {
    if !crate::api::custom::native_credentials_available() {
        return Ok(());
    }
    clear_changed_provider_keys(previous, next, |id| {
        crate::data::credentials::delete_saved(app, id)
    })
}

pub(super) fn clear_changed_provider_keys(
    previous: &store::SettingsSnapshot,
    next: &[crate::api::custom::CustomProvider],
    mut delete: impl FnMut(&str) -> Result<(), String>,
) -> Result<(), String> {
    for old in crate::api::custom::parse_stored(previous.get(store::CUSTOM_PROVIDERS)) {
        if next.iter().find(|p| p.id == old.id).is_none_or(|p| {
            old.base_url != p.base_url
                || old.protocol != p.protocol
                || old.auth_header != p.auth_header
        }) {
            delete(&old.id)?;
        }
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Task {
    Transcription,
    Cleanup,
}

/// Settings that stop using models which are gone. `kept` gives the model to
/// use instead of a selected one, or nothing when its service no longer does the
/// task. Then the next fallback takes over from a main model, or the standard
/// Groq model when there is none.
fn repair_selections(
    snapshot: &store::SettingsSnapshot,
    kept: impl Fn(Task, &str, &str) -> Option<String>,
) -> Vec<(String, serde_json::Value)> {
    let mut changes = Vec::new();
    for (task, default_key, fallback_key, map_key, provider_key, legacy_key, fallback) in [
        (
            Task::Transcription,
            store::TRANSCRIPTION_DEFAULT_MODEL,
            store::TRANSCRIPTION_FALLBACK_MODELS,
            store::TRANSCRIPTION_MODELS_BY_PROVIDER,
            store::TRANSCRIPTION_PROVIDER,
            store::TRANSCRIPTION_MODEL,
            "groq/whisper-large-v3-turbo",
        ),
        (
            Task::Cleanup,
            store::CLEANUP_DEFAULT_MODEL,
            store::CLEANUP_FALLBACK_MODELS,
            store::CLEANUP_MODELS_BY_PROVIDER,
            store::CLEANUP_PROVIDER,
            store::CLEANUP_MODEL,
            "groq/qwen/qwen3.8-27b",
        ),
    ] {
        let repaired = |id: &str| match store::parse_model_id(id) {
            Some((p, m)) => match kept(task, &p, &m) {
                Some(next) if next == m => Some(id.to_string()),
                next => next.map(|next| format!("{p}/{next}")),
            },
            None => Some(id.to_string()),
        };
        let saved_fallbacks: Vec<String> = snapshot
            .get(fallback_key)
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
            .map(str::to_string)
            .collect();
        let saved_default = snapshot.get(default_key).and_then(|v| v.as_str());
        let mut default = saved_default.and_then(repaired);
        let mut fallbacks: Vec<String> = Vec::new();
        for id in &saved_fallbacks {
            let Some(next) = repaired(id) else { continue };
            // A replacement can be in the order already.
            if next == *id || (default.as_ref() != Some(&next) && !saved_fallbacks.contains(&next) && !fallbacks.contains(&next)) {
                fallbacks.push(next);
            }
        }
        if saved_default.is_some() && default.is_none() {
            default = Some(if fallbacks.is_empty() { fallback.to_string() } else { fallbacks.remove(0) });
        }
        if let Some(next) = default.filter(|next| Some(next.as_str()) != saved_default) {
            fallbacks.retain(|id| *id != next);
            if let Some((p, m)) = store::parse_model_id(&next) {
                changes.push((provider_key.to_string(), serde_json::json!(p)));
                changes.push((legacy_key.to_string(), serde_json::json!(m)));
            }
            changes.push((default_key.to_string(), serde_json::json!(next)));
        }
        if fallbacks != saved_fallbacks {
            changes.push((fallback_key.to_string(), serde_json::json!(fallbacks)));
        }
        if let Some(saved) = snapshot.get(map_key).and_then(|v| v.as_object()) {
            let mut map = saved.clone();
            map.retain(|id, models| {
                let Some(list) = models.as_array_mut().filter(|list| !list.is_empty()) else {
                    return kept(task, id, "").is_some();
                };
                list.retain(|m| m.as_str().is_none_or(|m| kept(task, id, m).as_deref() == Some(m)));
                !list.is_empty()
            });
            if map != *saved {
                changes.push((map_key.to_string(), serde_json::json!(map)));
            }
        }
    }
    changes
}

/// What else to save with an edited provider list, so that no selected model is
/// one that the edit took away. Another model of the same service comes first.
pub(super) fn repairs_for_edited_providers(
    snapshot: &store::SettingsSnapshot,
    providers: &[crate::api::custom::CustomProvider],
) -> Vec<(String, serde_json::Value)> {
    let before = crate::api::custom::parse_stored(snapshot.get(store::CUSTOM_PROVIDERS));
    let offered = |p: &crate::api::custom::CustomProvider, task| match task {
        Task::Transcription => (p.supports_transcription, p.transcription_models.clone()),
        Task::Cleanup => (p.supports_cleanup, p.cleanup_models.clone()),
    };
    repair_selections(snapshot, |task, id, model| {
        let Some(edited) = providers.iter().find(|p| p.id == id) else {
            return Some(model.to_string());
        };
        let (supported, models) = offered(edited, task);
        if !supported {
            return None;
        }
        let taken_away = !models.iter().any(|m| m == model)
            && before.iter().any(|p| p.id == id && offered(p, task).1.iter().any(|m| m == model));
        if taken_away { models.first().cloned() } else { Some(model.to_string()) }
    })
}

/// Repairs are worked out before the settings are locked, so a model chosen in
/// between must not be overwritten.
pub(super) fn check_repairs_current(
    snapshot: &store::SettingsSnapshot,
    current: &store::SettingsSnapshot,
    repairs: &[(String, serde_json::Value)],
) -> Result<(), String> {
    if !repairs.is_empty()
        && PROVIDER_DELETION_KEYS.iter().any(|key| snapshot.get(key) != current.get(key))
    {
        return Err("Settings changed while saving the provider. Reload and try again.".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn delete_custom_provider(app: AppHandle, provider: String) -> Result<(), String> {
    if !crate::api::custom::is_custom_id(&provider) {
        return Err("Invalid custom provider id.".into());
    }
    let settings = store::settings_handle(&app)?;
    run_blocking("delete_custom_provider", move || {
        let snapshot = settings.snapshot()?;
        let mut providers = crate::api::custom::parse_stored(snapshot.get(store::CUSTOM_PROVIDERS));
        if !providers.iter().any(|p| p.id == provider) {
            return Err("This provider was already removed.".into());
        }
        providers.retain(|p| p.id != provider);
        let mut changes = vec![(
            store::CUSTOM_PROVIDERS.to_string(),
            serde_json::json!(providers),
        )];
        changes.extend(repair_selections(&snapshot, |_, id, model| (id != provider).then(|| model.to_string())));
        settings
            .save_values_with_commit(
                changes,
                |previous| prepare_provider_deletion(&snapshot, previous, || clear_changed_custom_provider_keys(&app, previous, &providers)),
                || Ok(()),
            )
            .map(|_| ())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use serde_json::json;

    fn provider(supports_transcription: bool, supports_cleanup: bool) -> crate::api::custom::CustomProvider {
        serde_json::from_value(json!({
            "id": ID, "name": "Fixture", "protocol": "openai", "base_url": "https://api.example.com/v1",
            "supports_transcription": supports_transcription, "supports_cleanup": supports_cleanup,
            "transcription_models": if supports_transcription { vec!["speech"] } else { vec![] },
            "cleanup_models": if supports_cleanup { vec!["chat"] } else { vec![] },
        })).unwrap()
    }

    const ID: &str = "custom:12345678-1234-1234-8234-123456789012";

    fn selected(settings: &[(&str, serde_json::Value)]) -> store::SettingsSnapshot {
        let path = std::env::temp_dir().join(format!("verenu-provider-repair-{}.json", uuid::Uuid::new_v4()));
        let handle = store::SettingsHandle::empty_for_test(path.clone());
        handle.save_values(settings.iter().map(|(key, value)| (*key, value.clone()))).unwrap();
        let snapshot = handle.snapshot().unwrap();
        let _ = std::fs::remove_file(path);
        snapshot
    }

    fn both_selected() -> store::SettingsSnapshot {
        selected(&[
            (store::TRANSCRIPTION_DEFAULT_MODEL, json!(format!("{ID}/speech"))),
            (store::TRANSCRIPTION_FALLBACK_MODELS, json!(["groq/whisper-large-v3"])),
            (store::TRANSCRIPTION_MODELS_BY_PROVIDER, json!({ ID: ["speech"], "groq": ["whisper-large-v3"] })),
            (store::CLEANUP_DEFAULT_MODEL, json!("openai/gpt-5-mini")),
            (store::CLEANUP_FALLBACK_MODELS, json!([format!("{ID}/chat"), "groq/qwen/qwen3.8-27b"])),
            (store::CLEANUP_MODELS_BY_PROVIDER, json!({ ID: ["chat"] })),
        ])
    }

    #[test]
    fn narrowing_a_provider_moves_off_the_kind_it_lost_and_keeps_the_other() {
        let repairs = |speech, cleanup| -> std::collections::BTreeMap<String, serde_json::Value> {
            repairs_for_edited_providers(&both_selected(), &[provider(speech, cleanup)]).into_iter().collect()
        };
        assert_eq!(serde_json::to_value(repairs(false, true)).unwrap(), json!({
            store::TRANSCRIPTION_DEFAULT_MODEL: "groq/whisper-large-v3",
            store::TRANSCRIPTION_PROVIDER: "groq",
            store::TRANSCRIPTION_MODEL: "whisper-large-v3",
            store::TRANSCRIPTION_FALLBACK_MODELS: [],
            store::TRANSCRIPTION_MODELS_BY_PROVIDER: { "groq": ["whisper-large-v3"] },
        }));
        assert_eq!(serde_json::to_value(repairs(true, false)).unwrap(), json!({
            store::CLEANUP_FALLBACK_MODELS: ["groq/qwen/qwen3.8-27b"],
            store::CLEANUP_MODELS_BY_PROVIDER: {},
        }));
        assert!(repairs(true, true).is_empty());
    }

    #[test]
    fn narrowing_without_a_fallback_uses_the_standard_model() {
        let snapshot = selected(&[(store::CLEANUP_DEFAULT_MODEL, json!(format!("{ID}/chat")))]);
        let repairs = repairs_for_edited_providers(&snapshot, &[provider(true, false)]);
        assert!(repairs.contains(&(store::CLEANUP_DEFAULT_MODEL.into(), json!("groq/qwen/qwen3.8-27b"))));
        assert!(repairs_for_edited_providers(&selected(&[]), &[provider(true, false)]).is_empty());
    }

    #[test]
    fn a_model_taken_off_the_list_gives_way_to_another_of_the_same_provider() {
        let mut old = provider(true, true);
        old.transcription_models = vec!["speech".into(), "other".into()];
        let mut new = old.clone();
        new.transcription_models = vec!["other".into()];
        let settings = |main: &str, backups: serde_json::Value| selected(&[
            (store::CUSTOM_PROVIDERS, json!([old])),
            (store::TRANSCRIPTION_DEFAULT_MODEL, json!(main)),
            (store::TRANSCRIPTION_FALLBACK_MODELS, backups),
        ]);
        let repairs = |snapshot| repairs_for_edited_providers(&snapshot, &[new.clone()]);
        let (gone, stays) = (format!("{ID}/speech"), format!("{ID}/other"));
        assert_eq!(repairs(settings(&gone, json!([stays, "groq/whisper-large-v3"]))), vec![
            (store::TRANSCRIPTION_PROVIDER.to_string(), json!(ID)),
            (store::TRANSCRIPTION_MODEL.to_string(), json!("other")),
            (store::TRANSCRIPTION_DEFAULT_MODEL.to_string(), json!(stays)),
            (store::TRANSCRIPTION_FALLBACK_MODELS.to_string(), json!(["groq/whisper-large-v3"])),
        ]);
        assert_eq!(repairs(settings("groq/whisper-large-v3", json!([gone]))), vec![
            (store::TRANSCRIPTION_FALLBACK_MODELS.to_string(), json!([stays])),
        ]);
        assert_eq!(repairs(settings(&stays, json!([gone]))), vec![
            (store::TRANSCRIPTION_FALLBACK_MODELS.to_string(), json!([])),
        ]);
        // A model that was never on the list was chosen some other way, so it stays.
        assert!(repairs(settings(&format!("{ID}/typed"), json!([]))).is_empty());
    }

    #[test]
    fn a_repair_does_not_overwrite_a_model_chosen_meanwhile() {
        let before = both_selected();
        let now = selected(&[(store::TRANSCRIPTION_DEFAULT_MODEL, json!("openai/gpt-transcribe"))]);
        let repairs = repairs_for_edited_providers(&before, &[provider(false, true)]);
        assert!(check_repairs_current(&before, &now, &repairs).is_err());
        assert!(check_repairs_current(&before, &before, &repairs).is_ok());
        assert!(check_repairs_current(&before, &now, &[]).is_ok());
    }

    #[test]
    fn provider_deletion_rejects_concurrent_model_or_provider_changes_before_credentials() {
        for key in PROVIDER_DELETION_KEYS {
            let path = std::env::temp_dir().join(format!("verenu-provider-conflict-{}.json", uuid::Uuid::new_v4()));
            let settings = store::SettingsHandle::empty_for_test(path.clone());
            let original = settings.snapshot().unwrap();
            settings.save_value(*key, json!("concurrent change")).unwrap();
            let cleared = Cell::new(false);
            let result = settings.save_values_with_commit(
                [(store::CUSTOM_PROVIDERS, json!([]))],
                |current| prepare_provider_deletion(&original, current, || { cleared.set(true); Ok(()) }),
                || Ok(()),
            );
            assert!(result.is_err(), "{key}");
            assert!(!cleared.get(), "credential deletion for {key}");
            assert_eq!(settings.get(key), Some(json!("concurrent change")));
            let _ = std::fs::remove_file(path);
        }
    }
}
