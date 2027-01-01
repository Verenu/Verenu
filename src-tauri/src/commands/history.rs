use super::*;

#[tauri::command]
pub async fn get_dictation_log(app: AppHandle, id: i64) -> Result<Option<serde_json::Value>, String> {
    run_db(&app, "get_dictation_log", move |db| db::get_dictation_log(db, id)).await
}

#[tauri::command]
pub async fn delete_history_entry(app: AppHandle, id: i64) -> Result<(), String> {
    run_db(&app, "delete_history_entry", move |db| {
        let uuid = db::transcription_uuid(db, id)?;
        // The archive goes first: if it fails, the entry stays visible and can be deleted again.
        if let Some(uuid) = &uuid {
            archive::delete_history_copy(&archive::root(), uuid)?;
        }
        db::delete_history_entry(db, id)?;
        // The copy from before an update still holds the entry.
        #[cfg(desktop)]
        crate::data::db_upgrade::prune(&crate::app_db_path(), 0);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn get_dictation_archive_status() -> Result<archive::ArchiveStatus, String> {
    run_blocking("get_dictation_archive_status", || archive::status(&archive::root()).map_err(|e| e.to_string())).await
}

#[tauri::command]
pub async fn import_history_to_dictation_archive(app: AppHandle) -> Result<archive::ImportSummary, String> {
    run_db(&app, "import_history_to_dictation_archive", |db| archive::import_history(db, &archive::root())).await
}

#[tauri::command]
pub async fn export_dictation_archive(app: AppHandle) -> Result<String, String> {
    run_blocking("export_dictation_archive", move || {
        let downloads = app.path().download_dir().map_err(|e| format!("Failed to resolve Downloads directory: {e}"))?;
        let destination = downloads.join(format!(
            "verenu-dictation-archive-{}",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        ));
        archive::export(&archive::root(), &destination).map_err(|e| e.to_string())?;
        Ok(destination.display().to_string())
    })
    .await
}

#[tauri::command]
pub async fn delete_dictation_archive() -> Result<(), String> {
    run_blocking("delete_dictation_archive", || archive::delete_all(&archive::root()).map_err(|e| e.to_string())).await
}

#[tauri::command]
pub async fn list_benchmark_candidates(filter: String, offset: i64) -> Result<benchmark::Page, String> {
    run_blocking("list_benchmark_candidates", move || benchmark::list(&archive::root(), &filter, offset).map_err(|e| e.to_string())).await
}

#[tauri::command]
pub async fn get_benchmark_candidate(app: AppHandle, history_id: i64) -> Result<Option<benchmark::Candidate>, String> {
    run_db(&app, "get_benchmark_candidate", move |db| match db::transcription_uuid(db, history_id)? {
        Some(uuid) => benchmark::for_history(&archive::root(), &uuid),
        None => Ok(None),
    })
    .await
}

#[tauri::command]
pub async fn save_benchmark_label(id: String, label: benchmark::Label) -> Result<benchmark::Label, String> {
    run_blocking("save_benchmark_label", move || benchmark::save(&archive::root(), &id, &label).map_err(|e| e.to_string())).await
}

#[tauri::command]
pub async fn delete_benchmark_label(id: String) -> Result<(), String> {
    run_blocking("delete_benchmark_label", move || benchmark::remove(&archive::root(), &id).map_err(|e| e.to_string())).await
}

#[tauri::command]
pub async fn get_recent(
    app: AppHandle,
    limit: Option<usize>,
    offset: Option<usize>,
    before_id: Option<i64>,
    search: Option<String>,
    app_name: Option<String>,
) -> Result<Vec<db::RecentEntry>, String> {
    let limit = limit.unwrap_or(100);
    let offset = offset.unwrap_or(0);
    let search = search.filter(|s| !s.trim().is_empty());
    let app_name = app_name.filter(|s| !s.trim().is_empty());
    run_db(&app, "get_recent", move |db| {
        if before_id.is_some() || offset == 0 {
            db::query_recent_page_before(
                db,
                limit,
                before_id,
                search.as_deref(),
                app_name.as_deref(),
            )
        } else {
            db::query_recent_page(db, limit, offset, search.as_deref(), app_name.as_deref())
        }
    })
    .await
}

#[tauri::command]
pub async fn get_history_apps(app: AppHandle) -> Result<Vec<String>, String> {
    run_db(&app, "get_history_apps", db::query_distinct_apps).await
}

#[derive(serde::Serialize)]
pub struct GroupSuggestionUsage {
    #[serde(flatten)]
    usage: db::GroupSuggestionUsage,
    /// Home waits with an offer until nobody is speaking.
    dictating: bool,
}

/// Only read on this device, to offer context groups on Home.
#[tauri::command]
pub async fn get_group_suggestion_usage(app: AppHandle) -> Result<GroupSuggestionUsage, String> {
    let usage = run_db(&app, "get_group_suggestion_usage", db::query_group_suggestion_usage).await?;
    Ok(GroupSuggestionUsage { usage, dictating: crate::app_dictation::is_busy(&app) })
}

#[tauri::command]
pub async fn get_stats(app: AppHandle) -> Result<db::Stats, String> {
    run_db(&app, "get_stats", db::query_stats).await
}

#[tauri::command]
pub async fn get_insights(
    app: AppHandle,
    days: i64,
    context_id: Option<i64>,
) -> Result<db::Insights, String> {
    run_db(&app, "get_insights", move |db| {
        db::query_insights(db, days, context_id)
    })
    .await
}

#[tauri::command]
pub async fn get_insights_pricing(app: AppHandle) -> Result<db::PricingSnapshot, String> {
    let fresh = run_db(
        &app,
        "get_insights_pricing_freshness",
        db::pricing_cache_is_fresh,
    )
    .await?;

    if !fresh {
        match crate::api::openrouter::fetch_model_pricing().await {
            Ok(rates) => {
                let fetched_at = chrono::Utc::now().timestamp();
                run_db(&app, "save_insights_pricing", move |db| {
                    db::replace_pricing_cache(db, fetched_at, &rates)
                })
                .await?;
            }
            Err(error) => {
                log::warn!("insights: OpenRouter pricing refresh failed: {error}");
            }
        }
    }

    run_db(&app, "get_insights_pricing", db::query_pricing_snapshot).await
}

#[tauri::command]
pub async fn count_old_transcriptions(app: AppHandle, retention: String) -> Result<i64, String> {
    let Some(days) = store::history_retention_days(&retention) else {
        return Ok(0);
    };
    run_db(&app, "count_old_transcriptions", move |db| {
        db::count_transcriptions_older_than(db, days)
    })
    .await
}

#[tauri::command]
pub async fn retry_transcription(
    app: AppHandle,
    state: tauri::State<'_, SharedState>,
    newest_only: Option<bool>,
) -> Result<db::RecentEntry, String> {
    pipeline::retry_transcription_impl(&app, &state, newest_only.unwrap_or(false))
        .await
        .map_err(|e| crate::api::user_facing_error(&e))
}

#[tauri::command]
pub async fn clear_cleanup_cache(app: AppHandle) -> Result<usize, String> {
    run_db(&app, "clear_cleanup_cache", db::cleanup_cache_clear_all).await
}

#[tauri::command]
pub async fn get_cleanup_cache_status(app: AppHandle) -> Result<CleanupCacheStatus, String> {
    let (payload_bytes, entry_count) = run_db(&app, "get_cleanup_cache_status", move |db| {
        db::cleanup_cache_prune_expired(db)?;
        let payload_bytes = db::cleanup_cache_payload_bytes(db)?;
        let count = db::cleanup_cache_count(db)
            .map_err(|e| anyhow::anyhow!("Failed to count cleanup cache entries: {e}"))?;
        Ok((payload_bytes, count))
    })
    .await?;
    Ok(CleanupCacheStatus {
        entry_count,
        payload_bytes,
        session: crate::pipeline::cache::metrics(),
    })
}
