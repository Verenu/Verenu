use super::*;

#[tauri::command]
pub async fn get_vocabulary_expiration(app: AppHandle) -> Result<serde_json::Value, String> {
    run_db(&app, "get_vocabulary_expiration", db::vocabulary_expiration_status).await
}

#[tauri::command]
pub async fn set_vocabulary_expiration(app: AppHandle, days: Option<i64>) -> Result<(), String> {
    run_db(&app, "set_vocabulary_expiration", move |db| db::set_vocabulary_expiration(db, days)).await
}

#[tauri::command]
pub async fn restore_expired_vocabulary(app: AppHandle, request_id: String) -> Result<(), String> {
    run_db(&app, "restore_expired_vocabulary", move |db| db::restore_expired_vocabulary(db, &request_id)).await?;
    let _ = app.emit("verenu:dictionary-updated", serde_json::json!({"context_id":null,"dictionary_id":null}));
    Ok(())
}

#[tauri::command]
pub async fn acknowledge_vocabulary_review(app: AppHandle, context_uuid: String, dictionary_uuid: String) -> Result<(), String> {
    run_db(&app, "acknowledge_vocabulary_review", move |db| db::acknowledge_vocabulary_review(db, &context_uuid, &dictionary_uuid)).await
}

#[tauri::command]
pub async fn restore_vocabulary_review_payload(app: AppHandle, context_uuid: String, kind: String, row_uuid: String, origin: String, origin_seq: i64) -> Result<(), String> {
    run_db(&app, "restore_vocabulary_review_payload", move |db| db::restore_vocabulary_review_payload(db, &context_uuid, &kind, &row_uuid, &origin, origin_seq)).await?;
    let _ = app.emit("verenu:dictionary-updated", serde_json::json!({"context_id":null,"dictionary_id":null}));
    Ok(())
}

#[tauri::command]
pub async fn discard_vocabulary_review_payload(app: AppHandle, kind: String, row_uuid: String, origin: String, origin_seq: i64) -> Result<(), String> {
    run_db(&app, "discard_vocabulary_review_payload", move |db| db::discard_vocabulary_review_payload(db, &kind, &row_uuid, &origin, origin_seq)).await
}

#[tauri::command]
pub async fn get_installed_apps(app: AppHandle) -> Vec<InstalledApp> {
    #[cfg(target_os = "android")]
    {
        #[derive(serde::Deserialize)]
        struct Listing {
            apps: Vec<InstalledApp>,
        }
        match crate::android::permissions_plugin::run::<_, Listing>(
            &app,
            "installedApps",
            serde_json::json!({}),
        )
        .await
        {
            Ok(listing) => listing.apps,
            Err(e) => {
                log::error!("installed apps: {e}");
                Vec::new()
            }
        }
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = &app;
        match run_blocking("get_installed_apps", || {
            Ok(crate::system::apps::list_installed_apps())
        })
        .await
        {
            Ok(apps) => apps,
            Err(e) => {
                log::error!("{e}");
                Vec::new()
            }
        }
    }
}

#[tauri::command]
pub async fn get_app_icon(app: AppHandle, exe: String) -> Option<String> {
    if let Some(icon) = local_app_icon(&app, &exe).await { return Some(icon); }
    run_blocking("get_app_icon", move || {
        Ok(app.try_state::<crate::sync::SyncManager>().and_then(|sync| sync.badges().show(&exe))
            .and_then(|png| crate::system::icons::png_bytes_to_data_uri(&png)))
    })
    .await
    .ok()
    .flatten()
}

/// Names of apps that only another device has, by ID.
#[tauri::command]
pub async fn get_app_badge_names(app: AppHandle) -> std::collections::BTreeMap<String, String> {
    run_blocking("get_app_badge_names", move || Ok(app.try_state::<crate::sync::SyncManager>().map(|sync| sync.badges().names()).unwrap_or_default()))
        .await
        .unwrap_or_default()
}

async fn local_app_icon(app: &AppHandle, exe: &str) -> Option<String> {
    #[cfg(target_os = "android")]
    {
        #[derive(serde::Deserialize)]
        struct Icon {
            icon: Option<String>,
        }
        crate::android::permissions_plugin::run::<_, Icon>(
            app,
            "appIcon",
            serde_json::json!({ "packageName": exe.trim() }),
        )
        .await
        .ok()
        .and_then(|reply| reply.icon)
    }
    #[cfg(not(target_os = "android"))]
    {
        let (app, exe) = (app.clone(), exe.to_string());
        run_blocking("get_app_icon", move || {
            Ok(crate::system::icons::get_icon_data_uri(&app, &exe))
        })
        .await
        .ok()
        .flatten()
    }
}

#[tauri::command]
pub async fn get_site_icon(app: AppHandle, domain: String, saved_only: Option<bool>) -> Option<String> {
    crate::system::icons::get_site_icon_data_uri(&app, &domain, saved_only == Some(true)).await
}

#[tauri::command]
pub async fn get_app_mappings(app: AppHandle) -> Result<Vec<AppMapping>, String> {
    let settings = store::settings_handle(&app)?;
    let mappings = settings
        .get(store::APP_MAPPINGS)
        .and_then(|v| serde_json::from_value::<Vec<AppMapping>>(v).ok())
        .unwrap_or_default();
    Ok(mappings)
}

#[tauri::command]
pub async fn save_app_mappings(app: AppHandle, mappings: Vec<AppMapping>) -> Result<(), String> {
    let value = serde_json::to_value(mappings).map_err(|e| e.to_string())?;
    super::validate_setting(store::APP_MAPPINGS, &value)?;
    let settings = store::settings_handle(&app)?;
    run_blocking("save_app_mappings", move || {
        settings.save_value(store::APP_MAPPINGS, value)
    })
    .await
}

#[tauri::command]
pub async fn get_snippets(app: AppHandle) -> Result<Vec<db::Snippet>, String> {
    run_db(&app, "get_snippets", move |db| {
        let rows = db::query_snippets(db)?;
        if crate::system::logger::is_verbose() {
            log::info!("snippets:get count={}", rows.len());
        }
        Ok(rows)
    })
    .await
}

#[tauri::command]
pub async fn create_snippet(
    app: AppHandle,
    trigger: String,
    expansion: String,
    instructions: String,
    context_id: Option<i64>,
) -> Result<db::CreatedRecordMeta, String> {
    let result = run_db(&app, "create_snippet", move |db| {
        log::info!(
            "snippets:create trigger_chars={} expansion_chars={} instructions_chars={}",
            trigger.chars().count(),
            expansion.chars().count(),
            instructions.chars().count()
        );
        let created = db::insert_snippet_returning(db, &trigger, &expansion, &instructions, context_id)?;
        log::info!("snippets:create ok id={}", created.id);
        Ok(created)
    })
    .await;
    if result.is_ok() { let _ = app.emit("verenu:snippets-updated", ()); }
    result
}

#[tauri::command]
pub async fn edit_snippet(
    app: AppHandle,
    id: i64,
    trigger: String,
    expansion: String,
    instructions: String,
    expected: Option<db::ExpectedSnippet>,
) -> Result<(), String> {
    let result = run_db(&app, "edit_snippet", move |db| {
        db::update_snippet_if_unchanged(db, id, &trigger, &expansion, &instructions, expected.as_ref())
    })
    .await;
    if result.is_ok() { let _ = app.emit("verenu:snippets-updated", ()); }
    result
}

#[tauri::command]
pub async fn remove_snippet(app: AppHandle, id: i64) -> Result<(), String> {
    let result = run_db(&app, "remove_snippet", move |db| db::delete_snippet(db, id)).await;
    if result.is_ok() { let _ = app.emit("verenu:snippets-updated", ()); }
    result
}

#[tauri::command]
pub async fn get_dictionary(app: AppHandle) -> Result<Vec<db::DictionaryEntry>, String> {
    run_db(&app, "get_dictionary", db::query_dictionary).await
}

#[tauri::command]
pub async fn create_dictionary_entry(
    app: AppHandle,
    term: String,
    mistake: Option<String>,
    context_id: Option<i64>,
) -> Result<db::CreatedRecordMeta, String> {
    let result = run_db(&app, "create_dictionary_entry", move |db| {
        log::info!(
            "dictionary:create term_chars={} mistake_chars={}",
            term.chars().count(),
            mistake.as_deref().map_or(0, |m| m.chars().count())
        );
        db::insert_dictionary_entry_returning(db, &term, mistake.as_deref(), context_id)
    })
    .await;
    if let Ok(created) = &result { emit_dictionary_updated(&app, context_id, created.id); }
    result
}

#[tauri::command]
pub async fn edit_dictionary_entry(
    app: AppHandle,
    id: i64,
    term: String,
    mistake: Option<String>,
    context_id: Option<i64>,
    expected: Option<db::ExpectedDictionaryEntry>,
    replacement_confidence: Option<String>,
) -> Result<(), String> {
    let event_app = app.clone();
    run_db(&app, "edit_dictionary_entry", move |db| {
        if replacement_confidence.is_some() && expected.is_none() {
            anyhow::bail!("Replacement confidence requires an expected entry snapshot");
        }
        let event_context = if replacement_confidence.is_some() { None } else { context_id };
        let result = if let Some(expected) = expected.as_ref() {
            db::update_dictionary_entry_with_confidence(db, context_id, id, &term, mistake.as_deref(), expected, replacement_confidence.as_deref())
        } else { match context_id {
            Some(context_id) => db::update_dictionary_entry_for_context(
                db,
                context_id,
                id,
                &term,
                mistake.as_deref(),
            ),
            None => db::update_dictionary_entry(db, id, &term, mistake.as_deref()),
        }};
        if result.is_ok() {
            emit_dictionary_updated(&event_app, event_context, id);
        }
        result
    })
    .await
}

#[tauri::command]
pub async fn rename_dictionary_entry_global(app: AppHandle, id: i64, term: String, expected_term: String) -> Result<(), String> {
    let event_app = app.clone();
    run_db(&app, "rename_dictionary_entry_global", move |db| {
        let result = db::rename_dictionary_entry_global(db, id, &term, &expected_term);
        if result.is_ok() { emit_dictionary_updated(&event_app, None, id); }
        result
    }).await
}

#[tauri::command]
pub async fn remove_dictionary_entry(
    app: AppHandle,
    id: i64,
    context_id: Option<i64>,
) -> Result<(), String> {
    let event_app = app.clone();
    run_db(&app, "remove_dictionary_entry", move |db| {
        let result = match context_id {
            Some(context_id) => db::remove_dictionary_entry_from_context(db, context_id, id),
            None => db::delete_dictionary_entry(db, id),
        };
        if result.is_ok() {
            emit_dictionary_updated(&event_app, context_id, id);
        }
        result
    })
    .await
}

#[tauri::command]
pub async fn move_dictionary_entry_to_context(
    app: AppHandle,
    dictionary_id: i64,
    source_context_id: i64,
    target_context_id: i64,
) -> Result<(), String> {
    let event_app = app.clone();
    run_db(&app, "move_dictionary_entry_to_context", move |db| {
        db::move_dictionary_entry_to_context(
            db,
            dictionary_id,
            source_context_id,
            target_context_id,
        )?;
        emit_dictionary_updated(&event_app, Some(source_context_id), dictionary_id);
        emit_dictionary_updated(&event_app, Some(target_context_id), dictionary_id);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn get_auto_learn_status_summary(
    app: AppHandle,
) -> Result<db::AutoLearnStatusSummary, String> {
    run_db(
        &app,
        "get_auto_learn_status_summary",
        db::get_auto_learn_status_summary,
    )
    .await
}

#[tauri::command]
pub async fn get_recent_auto_learn_activity(
    app: AppHandle,
    limit: Option<i64>,
) -> Result<Vec<db::AutoLearnEvent>, String> {
    run_db(&app, "get_recent_auto_learn_activity", move |db| {
        db::get_recent_auto_learn_activity(db, limit.unwrap_or(20))
    })
    .await
}

fn emit_dictionary_updated(app: &AppHandle, context_id: Option<i64>, dictionary_id: i64) {
    let _ = app.emit(
        "verenu:dictionary-updated",
        serde_json::json!({ "context_id": context_id, "dictionary_id": dictionary_id }),
    );
}
