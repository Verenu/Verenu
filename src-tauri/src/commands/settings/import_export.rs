use super::*;

use anyhow::Result as AnyhowResult;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use uuid::Uuid;

mod backup_file;
mod backup_history;
mod backup_stats;
pub(crate) use backup_stats::{import_sync_receipt, validate_totals};

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, Default)]
pub struct ExportStats {
    pub total_words: i64,
    pub avg_wpm: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExportDictionaryEntry {
    pub term: String,
    #[serde(default = "default_replacement_confidence")]
    pub replacement_confidence: String,
    #[serde(default)]
    pub mistake: Option<String>,
    pub auto_learned: bool,
    pub confidence_tier: String,
    pub correction_count: i64,
    pub created_at: String,
    #[serde(default)]
    pub uuid: Option<String>,
}

fn default_replacement_confidence() -> String { "default".to_string() }

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExportSnippet {
    pub trigger: String,
    pub expansion: String,
    pub instructions: String,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExportDictionaryCorrection {
    #[serde(default)]
    pub uuid: Option<String>,
    pub mistake: String,
    pub auto_learned: bool,
    pub confidence_tier: String,
    pub correction_count: i64,
    #[serde(default)]
    pub last_seen_at: Option<String>,
    #[serde(default)]
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExportContextDictionaryEntry {
    pub term: String,
    #[serde(default)]
    pub dictionary_uuid: Option<String>,
    #[serde(default)]
    pub corrections: Vec<ExportDictionaryCorrection>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExportContextTarget {
    pub executable: String,
    #[serde(default)]
    pub app_name: Option<String>,
    #[serde(default)]
    pub developer: Option<String>,
    #[serde(default)]
    pub platform: Option<String>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExportContextWebsiteTarget {
    pub domain: String,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExportSubApp {
    pub executable: String,
    #[serde(default)]
    pub app_name: Option<String>,
    #[serde(default)]
    pub platform: Option<String>,
    pub label: String,
    #[serde(default)]
    pub icon: Option<String>,
    pub title_pattern: String,
    #[serde(default = "default_export_match_mode")]
    pub match_mode: String,
}

fn default_export_match_mode() -> String {
    "contains".to_string()
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExportContext {
    #[serde(default)]
    pub uuid: Option<String>,
    pub name: String,
    #[serde(default)]
    pub is_everywhere: bool,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub tone: Option<String>,
    #[serde(default)]
    pub cleanup_intensity: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub custom_instructions: Option<String>,
    #[serde(default)]
    pub contextual_formatting_disabled: bool,
    #[serde(default)]
    pub paste_in_chunks: bool,
    #[serde(default)]
    pub t3_skill_mentions_disabled: Option<bool>,
    pub contextual_formatting_override: Option<bool>,
    /// The outer `None` is a backup from before this setting. Restoring it leaves the setting alone.
    #[serde(default, deserialize_with = "db::present_nullable", skip_serializing_if = "Option::is_none")]
    pub send_phrase_override: Option<Option<bool>>,
    #[serde(default)]
    pub pinned_at: Option<String>,
    #[serde(default)]
    pub dictionary: Vec<ExportContextDictionaryEntry>,
    #[serde(default)]
    pub snippets: Vec<ExportSnippet>,
    #[serde(default)]
    pub targets: Vec<ExportContextTarget>,
    #[serde(default)]
    pub website_targets: Vec<ExportContextWebsiteTarget>,
    #[serde(default)]
    pub sub_apps: Vec<ExportSubApp>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExportPayload {
    pub version: String,
    pub app_version: String,
    pub exported_at: String,
    #[serde(default)]
    pub stats: ExportStats,
    #[serde(default)]
    pub activity: Option<backup_stats::BackupActivity>,
    #[serde(default)]
    pub history: Option<backup_history::BackupHistory>,
    pub settings: serde_json::Value,
    #[serde(default)]
    pub dictionary: Vec<ExportDictionaryEntry>,
    #[serde(default)]
    pub snippets: Vec<ExportSnippet>,
    #[serde(default)]
    pub contexts: Vec<ExportContext>,
    #[serde(default)]
    pub sub_apps: Vec<ExportSubApp>,
}

#[derive(Debug, Default)]
struct LibraryImportStats {
    contexts_inserted: usize,
    contexts_skipped: usize,
    contexts_already_existed: usize,
    context_conflicts: usize,
    dictionary_inserted: usize,
    dictionary_skipped: usize,
    dictionary_already_existed: usize,
    dictionary_assignments_inserted: usize,
    dictionary_assignments_skipped: usize,
    dictionary_corrections_inserted: usize,
    dictionary_corrections_skipped: usize,
    snippets_inserted: usize,
    snippets_skipped: usize,
    snippets_already_existed: usize,
    app_targets_kept: usize,
    app_targets_matched: usize,
    app_targets_dropped: usize,
    sub_apps_imported: usize,
    sub_apps_dropped: usize,
    website_targets_skipped: usize,
}

struct ImportCorrection<'a> {
    context_id: i64,
    dictionary_id: i64,
    mistake: &'a str,
    auto_learned: bool,
    correction_count: i64,
    confidence_tier: &'a str,
    last_seen_at: Option<&'a str>,
    created_at: Option<&'a str>,
    source_uuid: Option<&'a str>,
}

type ExistingCorrection = (i64, Option<String>, bool, i64, String, Option<String>);

#[derive(serde::Serialize)]
pub struct ImportSummary {
    pub settings_applied: usize,
    pub settings_skipped: usize,
    pub contexts_inserted: usize,
    pub contexts_skipped: usize,
    pub contexts_already_existed: usize,
    pub context_conflicts: usize,
    pub dictionary_inserted: usize,
    pub dictionary_skipped: usize,
    pub dictionary_already_existed: usize,
    pub dictionary_assignments_inserted: usize,
    pub dictionary_assignments_skipped: usize,
    pub dictionary_corrections_inserted: usize,
    pub dictionary_corrections_skipped: usize,
    pub snippets_inserted: usize,
    pub snippets_skipped: usize,
    pub snippets_already_existed: usize,
    pub app_targets_kept: usize,
    pub app_targets_matched: usize,
    pub app_targets_dropped: usize,
    pub sub_apps_imported: usize,
    pub sub_apps_dropped: usize,
    pub history_inserted: usize,
    pub history_existing: usize,
    pub history_conflicts: usize,
    pub history_expired: usize,
    pub history_context_unmatched: usize,
    pub activity_conflicts: usize,
    pub website_targets_skipped: usize,
}

#[tauri::command]
pub async fn export_data(
    app: AppHandle,
    db: tauri::State<'_, crate::DbHandle>,
) -> Result<String, String> {
    let db = db.inner().clone();
    run_blocking("export_data", move || {
        let settings = store::settings_snapshot(&app)?;
        let settings_map = exported_settings(&settings);

        let stats = db::query_stats(&db).map_err(|e| e.to_string())?;
        let (dictionary, contexts, sub_apps, activity, history) = {
            let conn = db
                .lock()
                .map_err(|_| "Database lock was poisoned".to_string())?;
            let (dictionary, contexts) =
                export_contextual_library_conn(&conn).map_err(|e| e.to_string())?;
            (
                dictionary,
                contexts,
                export_unassigned_sub_apps_conn(&conn).map_err(|e| e.to_string())?,
                backup_stats::export_activity_conn(&conn).map_err(|e| e.to_string())?,
                backup_history::export_history_conn(&conn).map_err(|e| e.to_string())?,
            )
        };

        let now = chrono::Local::now();
        let payload = ExportPayload {
            version: "3".to_string(),
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            exported_at: now.to_rfc3339(),
            stats: ExportStats {
                total_words: stats.total_words,
                avg_wpm: stats.avg_wpm,
            },
            activity: Some(activity),
            history: Some(history),
            settings: serde_json::Value::Object(settings_map),
            dictionary,
            snippets: Vec::new(),
            contexts,
            sub_apps,
        };

        let json = serde_json::to_string_pretty(&payload)
            .map_err(|e| format!("Serialization failed: {e}"))?;

        let downloads = app
            .path()
            .download_dir()
            .map_err(|e| format!("Failed to resolve Downloads directory: {e}"))?;
        std::fs::create_dir_all(&downloads)
            .map_err(|e| format!("Failed to create Downloads path: {e}"))?;
        let path = downloads.join(format!(
            "verenu-backup-{}.json",
            now.format("%Y%m%d-%H%M%S")
        ));
        backup_file::write_backup(&path, json.as_bytes())
            .map_err(|e| format!("Failed to write backup file: {e}"))?;

        let path_label = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("verenu-backup.json");
        log::info!("export_data: wrote backup_file={path_label}");
        Ok(path.display().to_string())
    })
    .await
}

#[tauri::command]
pub async fn import_data(
    app: AppHandle,
    db: tauri::State<'_, crate::DbHandle>,
    json: String,
) -> Result<ImportSummary, String> {
    let db = db.inner().clone();
    run_blocking("import_data", move || {
        with_import_payload(&json, |payload| {
            let settings = store::settings_handle(&app)?;
            let installed_apps = crate::system::apps::list_installed_apps_cached_with_status().0;
            import_payload(
                &settings,
                &db,
                payload,
                &installed_apps,
                |previous, providers| clear_changed_custom_provider_keys(&app, previous, providers),
                |effects| {
                    if effects.analytics {
                        crate::analytics::refresh(&app);
                    }
                    if effects.runtime_icons {
                        crate::apply_runtime_icons(&app, None);
                    }
                    #[cfg(target_os = "windows")]
                    if effects.appearance {
                        crate::system::windows_titlebar::refresh_for_app(&app);
                    }
                    if let Some(days) = effects.history_prune_days {
                        match db::prune_transcriptions_for_retention(&db, &settings, days) {
                            Ok(deleted) if deleted > 0 => {
                                log::info!("import_data: pruned {deleted} transcriptions older than {days} days");
                                let _ = app.emit("verenu:history-pruned", ());
                            }
                            Ok(_) => {}
                            Err(e) => {
                                log::warn!("import_data: history prune after import failed: {e}")
                            }
                        }
                    }
                    let _ = app.emit("verenu:settings-imported", ());
                },
            )
        })
    })
    .await
}

/// The settings that a backup may hold. Everything else stays out, above all what belongs to a
/// login or only to this device.
fn exported_settings(settings: &store::SettingsSnapshot) -> serde_json::Map<String, serde_json::Value> {
    exportable_setting_keys().filter_map(|key| Some((key.to_owned(), settings.get_cloned(key)?))).collect()
}

struct ImportEffects {
    analytics: bool,
    runtime_icons: bool,
    #[cfg(target_os = "windows")]
    appearance: bool,
    history_prune_days: Option<i64>,
}

fn import_payload(
    settings: &store::SettingsHandle,
    db: &crate::DbHandle,
    payload: ExportPayload,
    installed_apps: &[crate::system::apps::InstalledApp],
    clear_provider_keys: impl FnOnce(
        &store::SettingsSnapshot,
        &[crate::api::custom::CustomProvider],
    ) -> Result<(), String>,
    completed: impl FnOnce(ImportEffects),
) -> Result<ImportSummary, String> {
    let mut pending_settings = Vec::new();
    let mut restored_providers = None;
    let mut settings_applied = 0usize;
    let mut settings_skipped = 0usize;
    let mut runtime_icon_setting_applied = false;
    let mut analytics_setting_applied = false;
    #[cfg(target_os = "windows")]
    let mut appearance_setting_applied = false;
    let mut history_prune_days: Option<i64> = None;
    let mut legacy_app_matched = 0;
    let mut legacy_app_dropped = 0;
    let initial_settings = settings.snapshot()?;
    let mut effective_retention = initial_settings.get(store::HISTORY_RETENTION).and_then(|v| v.as_str()).unwrap_or("30 days").to_string();

    if !payload.settings.is_object() {
        log::warn!(
            "import_data: 'settings' field is not a JSON object — skipping settings restore"
        );
    }
    if let Some(obj) = payload.settings.as_object() {
        for (key, value) in obj {
            if !is_exportable_setting_key(key) {
                settings_skipped += 1;
                continue;
            }
            match validate_setting(key, value) {
                Ok(()) => {
                    let value_to_save = if key == store::APP_MAPPINGS {
                        let mut mappings: Vec<crate::system::apps::AppMapping> = initial_settings
                            .get(key).cloned().and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default();
                        let incoming: Vec<crate::system::apps::AppMapping> = serde_json::from_value(value.clone())
                            .map_err(|_| "Invalid app mappings in backup".to_string())?;
                        for mut mapping in incoming {
                            let source = ExportContextTarget {
                                executable: mapping.exe.clone(), app_name: Some(mapping.name.clone()),
                                developer: None, platform: None,
                            };
                            let Some(resolved) = resolve_import_target(&source, installed_apps, db::current_platform_tag()) else {
                                legacy_app_dropped += 1;
                                continue;
                            };
                            if mappings.iter().any(|existing| existing.exe.eq_ignore_ascii_case(&resolved.executable)) {
                                legacy_app_dropped += 1;
                                continue;
                            }
                            mapping.exe = resolved.executable;
                            mapping.name = resolved.app_name.unwrap_or(mapping.name);
                            mappings.push(mapping);
                            legacy_app_matched += 1;
                        }
                        serde_json::to_value(mappings).map_err(|_| "Could not encode app mappings".to_string())?
                    } else if key == store::CUSTOM_PROVIDERS {
                        let providers = crate::api::custom::normalize_list(value)?;
                        let encoded = serde_json::to_value(&providers)
                            .map_err(|_| "Could not encode restored providers.".to_string())?;
                        restored_providers = Some(providers);
                        encoded
                    } else {
                        value.clone()
                    };
                    pending_settings.push((key.clone(), value_to_save));
                    if crate::app_tray::setting_updates_runtime_icons(key) {
                        runtime_icon_setting_applied = true;
                    }
                    if key == store::ANALYTICS_ENABLED {
                        analytics_setting_applied = true;
                    }
                    #[cfg(target_os = "windows")]
                    if key == store::APPEARANCE_MODE || key == store::CUSTOM_THEME {
                        appearance_setting_applied = true;
                    }
                    if key == store::HISTORY_RETENTION {
                        history_prune_days = value.as_str().and_then(store::history_retention_days);
                        effective_retention = value.as_str().unwrap_or("30 days").to_string();
                    }
                    settings_applied += 1;
                }
                Err(e) => {
                    log::warn!("import_data: skipping invalid setting '{key}': {e}");
                    settings_skipped += 1;
                }
            }
        }
    }

    let mut library_stats = LibraryImportStats {
        app_targets_matched: legacy_app_matched,
        app_targets_dropped: legacy_app_dropped,
        ..Default::default()
    };
    let mut history_stats = backup_history::HistoryImportStats::default();
    let mut activity_conflicts = 0;
    let imports_retention = pending_settings.iter().any(|(key, _)| key == store::HISTORY_RETENTION);

    {
        let mut conn = db
            .lock()
            .map_err(|_| "Database lock was poisoned".to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let mut existing_days = backup_stats::existing_days(&tx).map_err(|e| e.to_string())?;

        if payload.version == "1" {
            import_legacy_library_conn(&tx, &payload, &mut library_stats)
                .map_err(|e| e.to_string())?;
        } else {
            import_contextual_library_conn(&tx, &payload, installed_apps, &mut library_stats)
                .map_err(|e| e.to_string())?;
            if payload.contexts.is_empty() {
                import_legacy_snippets_conn(&tx, &payload.snippets, &mut library_stats)
                    .map_err(|e| e.to_string())?;
            }
        }

        if let Some(activity) = &payload.activity {
            backup_stats::import_context_aliases(&tx, activity, &payload.contexts).map_err(|e| e.to_string())?;
        }
        existing_days.extend(backup_stats::existing_days(&tx).map_err(|e| e.to_string())?);

        if let Some(history) = &payload.history {
            let cutoff = store::history_retention_days(&effective_retention).map(|days| (chrono::Utc::now().naive_utc() - chrono::Duration::days(days)).format("%Y-%m-%d %H:%M:%S").to_string());
            history_stats = backup_history::import_history_with_retention(&tx, history, &payload.contexts, cutoff.as_deref()).map_err(|e| e.to_string())?;
        }
        if let Some(activity) = &payload.activity {
            activity_conflicts = backup_stats::import_activity(&tx, activity, &payload.contexts, &existing_days).map_err(|e| e.to_string())?;
        } else if payload.stats.total_words > 0 {
            activity_conflicts += 1;
        }
        backup_stats::validate_totals(&tx).map_err(|e| e.to_string())?;

        settings.save_values_with_commit(
            pending_settings,
            |previous| {
                if !imports_retention && previous.get(store::HISTORY_RETENTION) != initial_settings.get(store::HISTORY_RETENTION) {
                    return Err("History retention changed during import; please retry".to_string());
                }
                if let Some(providers) = restored_providers {
                    clear_provider_keys(previous, &providers)?;
                }
                Ok(())
            },
            || tx.commit().map_err(|e| e.to_string()),
        )?;
    }

    completed(ImportEffects {
        analytics: analytics_setting_applied,
        runtime_icons: runtime_icon_setting_applied,
        #[cfg(target_os = "windows")]
        appearance: appearance_setting_applied,
        history_prune_days,
    });

    log::info!(
            "import_data: settings={}/skip={} contexts={}/skip={}/existed={} dict={}/skip={}/existed={} assignments={}/skip={} corrections={}/skip={} snip={}/skip={}/existed={}",
            settings_applied, settings_skipped,
            library_stats.contexts_inserted,
            library_stats.contexts_skipped,
            library_stats.contexts_already_existed,
            library_stats.dictionary_inserted,
            library_stats.dictionary_skipped,
            library_stats.dictionary_already_existed,
            library_stats.dictionary_assignments_inserted,
            library_stats.dictionary_assignments_skipped,
            library_stats.dictionary_corrections_inserted,
            library_stats.dictionary_corrections_skipped,
            library_stats.snippets_inserted,
            library_stats.snippets_skipped,
            library_stats.snippets_already_existed,
        );

    Ok(ImportSummary {
        settings_applied,
        settings_skipped,
        contexts_inserted: library_stats.contexts_inserted,
        contexts_skipped: library_stats.contexts_skipped,
        contexts_already_existed: library_stats.contexts_already_existed,
        context_conflicts: library_stats.context_conflicts,
        dictionary_inserted: library_stats.dictionary_inserted,
        dictionary_skipped: library_stats.dictionary_skipped,
        dictionary_already_existed: library_stats.dictionary_already_existed,
        dictionary_assignments_inserted: library_stats.dictionary_assignments_inserted,
        dictionary_assignments_skipped: library_stats.dictionary_assignments_skipped,
        dictionary_corrections_inserted: library_stats.dictionary_corrections_inserted,
        dictionary_corrections_skipped: library_stats.dictionary_corrections_skipped,
        snippets_inserted: library_stats.snippets_inserted,
        snippets_skipped: library_stats.snippets_skipped,
        snippets_already_existed: library_stats.snippets_already_existed,
        app_targets_kept: library_stats.app_targets_kept,
        app_targets_matched: library_stats.app_targets_matched,
        app_targets_dropped: library_stats.app_targets_dropped,
        sub_apps_imported: library_stats.sub_apps_imported,
        sub_apps_dropped: library_stats.sub_apps_dropped,
        history_inserted: history_stats.inserted,
        history_existing: history_stats.existing,
        history_conflicts: history_stats.conflicts,
        history_expired: history_stats.expired,
        history_context_unmatched: history_stats.context_unmatched,
        activity_conflicts,
        website_targets_skipped: library_stats.website_targets_skipped,
    })
}

fn with_import_payload<T>(
    json: &str,
    apply: impl FnOnce(ExportPayload) -> Result<T, String>,
) -> Result<T, String> {
    let payload: ExportPayload = serde_json::from_str(json)
        .map_err(|e| format!("Invalid backup file: {e}"))?;
    if payload.version != "1" && payload.version != "2" && payload.version != "3" {
        return Err(format!(
            "Unsupported backup version '{}'. Versions '1', '2' and '3' are supported.",
            payload.version
        ));
    }
    if payload.version == "3" && (payload.activity.is_none() || payload.history.is_none()) {
        return Err("Invalid backup file: version 3 requires activity and history data.".to_string());
    }
    apply(payload)
}

#[cfg(test)]
mod import_safety_tests;

#[cfg(test)]
mod cross_store_tests;

#[cfg(test)]
fn export_contextual_library(
    db: &db::Db,
) -> AnyhowResult<(Vec<ExportDictionaryEntry>, Vec<ExportContext>)> {
    let conn = db.lock().map_err(|_| anyhow::anyhow!("Database lock was poisoned"))?;
    export_contextual_library_conn(&conn)
}

fn export_contextual_library_conn(conn: &Connection) -> AnyhowResult<(Vec<ExportDictionaryEntry>, Vec<ExportContext>)> {

    let dictionary = {
        let mut stmt = conn.prepare(
            "SELECT uuid, term, auto_learned, correction_count, confidence_tier,
                    created_at, replacement_confidence
               FROM dictionary
              ORDER BY id",
        )?;
        let rows = stmt
            .query_map([], |row| {
                Ok(ExportDictionaryEntry {
                    uuid: row.get(0)?,
                    term: row.get(1)?,
                    replacement_confidence: row.get(6)?,
                    mistake: None,
                    auto_learned: row.get::<_, i64>(2)? != 0,
                    correction_count: row.get(3)?,
                    confidence_tier: row.get(4)?,
                    created_at: row.get(5)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows
    };

    let mut corrections_by_key: HashMap<(i64, i64), Vec<ExportDictionaryCorrection>> =
        HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT context_id, dictionary_id, uuid, mistake, auto_learned,
                    correction_count, confidence_tier, last_seen_at, created_at
               FROM dictionary_corrections
              ORDER BY context_id, dictionary_id, id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                ExportDictionaryCorrection {
                    uuid: row.get(2)?,
                    mistake: row.get(3)?,
                    auto_learned: row.get::<_, i64>(4)? != 0,
                    correction_count: row.get(5)?,
                    confidence_tier: row.get(6)?,
                    last_seen_at: row.get(7)?,
                    created_at: row.get(8)?,
                },
            ))
        })?;
        for row in rows {
            let (context_id, dictionary_id, correction) = row?;
            corrections_by_key
                .entry((context_id, dictionary_id))
                .or_default()
                .push(correction);
        }
    }

    let mut contexts = Vec::new();
    let mut context_stmt = conn.prepare(
        "SELECT id, uuid, name, is_everywhere, icon, tone, cleanup_intensity, color,
                custom_instructions, contextual_formatting_disabled, pinned_at, paste_in_chunks, t3_skill_mentions_disabled, contextual_formatting_override, send_phrase_override
           FROM contexts
          ORDER BY is_everywhere DESC, id",
    )?;
    let context_rows = context_stmt.query_map([], |row| {
        Ok((
            row.get::<_, i64>(0)?,
            ExportContext {
                uuid: row.get(1)?,
                name: row.get(2)?,
                is_everywhere: row.get::<_, i64>(3)? != 0,
                icon: row.get(4)?,
                tone: row.get(5)?,
                cleanup_intensity: row.get(6)?,
                color: row.get(7)?,
                custom_instructions: row.get(8)?,
                contextual_formatting_disabled: row.get::<_, i64>(9)? != 0,
                pinned_at: row.get(10)?,
                paste_in_chunks: row.get::<_, i64>(11)? != 0,
                t3_skill_mentions_disabled: Some(row.get::<_, bool>(12)?),
                contextual_formatting_override: row.get(13)?,
                send_phrase_override: Some(row.get(14)?),
                dictionary: Vec::new(),
                snippets: Vec::new(),
                targets: Vec::new(),
                website_targets: Vec::new(),
                sub_apps: Vec::new(),
            },
        ))
    })?;

    let mut dictionary_stmt = conn.prepare(
        "SELECT d.term, d.uuid, d.id
           FROM dictionary d
           INNER JOIN dictionary_contexts dc ON dc.dictionary_id = d.id
          WHERE dc.context_id = ?1
          ORDER BY d.id",
    )?;
    let mut snippet_stmt = conn.prepare(
        "SELECT trigger, expansion, instructions, created_at
           FROM snippets s
           INNER JOIN snippet_contexts sc ON sc.snippet_id = s.id
          WHERE sc.context_id = ?1
          ORDER BY s.id",
    )?;
    let mut target_stmt = conn.prepare(
        "SELECT executable, app_name, developer, platform
           FROM context_targets
          WHERE context_id = ?1
          ORDER BY id",
    )?;
    let mut website_stmt = conn.prepare(
        "SELECT domain
           FROM context_website_targets
          WHERE context_id = ?1
          ORDER BY id",
    )?;
    let mut sub_app_stmt = conn.prepare(
        "SELECT executable, app_name, platform, label, icon, title_pattern, match_mode
           FROM context_sub_apps
          WHERE context_id IS ?1
          ORDER BY id",
    )?;

    for row in context_rows {
        let (context_id, mut context) = row?;

        {
            let rows = dictionary_stmt.query_map(params![context_id], |row| {
                let dictionary_id = row.get::<_, i64>(2)?;
                Ok(ExportContextDictionaryEntry {
                    term: row.get(0)?,
                    dictionary_uuid: row.get(1)?,
                    corrections: corrections_by_key
                        .remove(&(context_id, dictionary_id))
                        .unwrap_or_default(),
                })
            })?;
            context.dictionary = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        }

        {
            context.snippets = snippet_stmt
                .query_map(params![context_id], |row| {
                    Ok(ExportSnippet {
                        trigger: row.get(0)?,
                        expansion: row.get(1)?,
                        instructions: row.get(2)?,
                        created_at: row.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
        }

        {
            context.targets = target_stmt
                .query_map(params![context_id], |row| {
                    Ok(ExportContextTarget {
                        executable: row.get(0)?,
                        app_name: row.get(1)?,
                        developer: row.get(2)?,
                        platform: row.get(3)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
        }

        {
            context.website_targets = website_stmt
                .query_map(params![context_id], |row| {
                    Ok(ExportContextWebsiteTarget {
                        domain: row.get(0)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
        }

        {
            context.sub_apps = sub_app_stmt
                .query_map(params![context_id], export_sub_app_from_row)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
        }

        contexts.push(context);
    }

    Ok((dictionary, contexts))
}

fn export_sub_app_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ExportSubApp> {
    Ok(ExportSubApp {
        executable: row.get(0)?,
        app_name: row.get(1)?,
        platform: row.get(2)?,
        label: row.get(3)?,
        icon: row.get(4)?,
        title_pattern: row.get(5)?,
        match_mode: row.get(6)?,
    })
}

#[cfg(test)]
fn export_unassigned_sub_apps(db: &db::Db) -> AnyhowResult<Vec<ExportSubApp>> {
    let conn = db
        .lock()
        .map_err(|_| anyhow::anyhow!("Database lock was poisoned"))?;
    export_unassigned_sub_apps_conn(&conn)
}

fn export_unassigned_sub_apps_conn(conn: &Connection) -> AnyhowResult<Vec<ExportSubApp>> {
    let mut stmt = conn.prepare(
        "SELECT executable, app_name, platform, label, icon, title_pattern, match_mode
           FROM context_sub_apps
          WHERE context_id IS NULL
          ORDER BY id",
    )?;
    let rows = stmt
        .query_map([], export_sub_app_from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn import_legacy_library_conn(
    conn: &Connection,
    payload: &ExportPayload,
    stats: &mut LibraryImportStats,
) -> AnyhowResult<()> {
    for (index, entry) in payload.dictionary.iter().enumerate() {
        if entry.term.trim().is_empty() {
            stats.dictionary_skipped += 1;
            continue;
        }
        match db::insert_dictionary_entry_from_backup_conn(
            conn,
            &entry.term,
            entry.mistake.as_deref(),
            entry.auto_learned,
            &entry.confidence_tier,
            entry.correction_count,
        ) {
            Ok(()) => stats.dictionary_inserted += 1,
            Err(error) => {
                let message = error.to_string();
                if message.contains("UNIQUE constraint failed") {
                    stats.dictionary_already_existed += 1;
                } else {
                    log::warn!(
                        "import_data: dictionary insert error row={} chars={} error={message}",
                        index,
                        entry.term.chars().count()
                    );
                    stats.dictionary_skipped += 1;
                }
            }
        }
    }
    import_legacy_snippets_conn(conn, &payload.snippets, stats)
}

fn import_legacy_snippets_conn(
    conn: &Connection,
    snippets: &[ExportSnippet],
    stats: &mut LibraryImportStats,
) -> AnyhowResult<()> {
    for (index, snippet) in snippets.iter().enumerate() {
        if snippet.trigger.trim().is_empty() || snippet.expansion.trim().is_empty() {
            stats.snippets_skipped += 1;
            continue;
        }
        match db::insert_snippet_returning_conn(
            conn,
            &snippet.trigger,
            &snippet.expansion,
            &snippet.instructions,
            None,
        ) {
            Ok(_) => stats.snippets_inserted += 1,
            Err(error) => {
                let message = error.to_string();
                if message.contains("UNIQUE constraint failed") {
                    stats.snippets_already_existed += 1;
                } else {
                    log::warn!(
                        "import_data: snippet insert error row={} trigger_chars={} expansion_chars={} error={message}",
                        index,
                        snippet.trigger.chars().count(),
                        snippet.expansion.chars().count()
                    );
                    stats.snippets_skipped += 1;
                }
            }
        }
    }
    Ok(())
}

fn import_contextual_library_conn(
    conn: &Connection,
    payload: &ExportPayload,
    installed_apps: &[crate::system::apps::InstalledApp],
    stats: &mut LibraryImportStats,
) -> AnyhowResult<()> {
    let mut dictionary_ids: HashMap<String, i64> = HashMap::new();

    for entry in &payload.dictionary {
        let Some(dictionary_id) = import_canonical_dictionary_conn(conn, entry, stats)? else {
            continue;
        };
        dictionary_ids.insert(entry.term.trim().to_string(), dictionary_id);
    }

    if payload.contexts.is_empty() {
        let everywhere_id = db::ensure_everywhere_context_conn(conn)?;
        for entry in &payload.dictionary {
            let dictionary_id =
                if let Some(dictionary_id) = dictionary_ids.get(entry.term.trim()).copied() {
                    Some(dictionary_id)
                } else {
                    let dictionary_id = import_canonical_dictionary_conn(conn, entry, stats)?;
                    if let Some(dictionary_id) = dictionary_id {
                        dictionary_ids.insert(entry.term.trim().to_string(), dictionary_id);
                    }
                    dictionary_id
                };
            let Some(dictionary_id) = dictionary_id else {
                continue;
            };
            let assigned = conn.execute(
                "INSERT OR IGNORE INTO dictionary_contexts (context_id, dictionary_id)
                 VALUES (?1, ?2)",
                params![everywhere_id, dictionary_id],
            )?;
            stats.dictionary_assignments_inserted += usize::from(assigned > 0);
            if let Some(mistake) = entry.mistake.as_deref() {
                import_correction_conn(
                    conn,
                    ImportCorrection {
                        context_id: everywhere_id,
                        dictionary_id,
                        mistake,
                        auto_learned: entry.auto_learned,
                        correction_count: entry.correction_count,
                        confidence_tier: &entry.confidence_tier,
                        last_seen_at: None,
                        created_at: None,
                        source_uuid: None,
                    },
                    stats,
                )?;
            }
        }
        return Ok(());
    }

    let mut context_ids = HashMap::new();
    for context in &payload.contexts {
        let Some(context_id) = import_context_conn(conn, context, stats)? else {
            continue;
        };
        context_ids.insert(context_key(context), context_id);
    }

    for context in &payload.contexts {
        let Some(context_id) = context_ids.get(&context_key(context)).copied() else {
            continue;
        };
        for entry in &context.dictionary {
            let dictionary_id = if let Some(id) = dictionary_ids.get(entry.term.trim()).copied() {
                id
            } else {
                let canonical = ExportDictionaryEntry {
                    term: entry.term.clone(),
                    replacement_confidence: default_replacement_confidence(),
                    mistake: None,
                    auto_learned: false,
                    confidence_tier: "low".to_string(),
                    correction_count: 0,
                    created_at: String::new(),
                    uuid: entry.dictionary_uuid.clone(),
                };
                let Some(id) = import_canonical_dictionary_conn(conn, &canonical, stats)? else {
                    stats.dictionary_assignments_skipped += 1;
                    continue;
                };
                dictionary_ids.insert(entry.term.trim().to_string(), id);
                id
            };

            let assigned = conn.execute(
                "INSERT OR IGNORE INTO dictionary_contexts (context_id, dictionary_id)
                 VALUES (?1, ?2)",
                params![context_id, dictionary_id],
            )?;
            stats.dictionary_assignments_inserted += usize::from(assigned > 0);

            for correction in &entry.corrections {
                import_correction_conn(
                    conn,
                    ImportCorrection {
                        context_id,
                        dictionary_id,
                        mistake: &correction.mistake,
                        auto_learned: correction.auto_learned,
                        correction_count: correction.correction_count,
                        confidence_tier: &correction.confidence_tier,
                        last_seen_at: correction.last_seen_at.as_deref(),
                        created_at: Some(correction.created_at.as_str()),
                        source_uuid: correction.uuid.as_deref(),
                    },
                    stats,
                )?;
            }
        }

        for target in &context.targets {
            let Some(resolved) =
                resolve_import_target(target, installed_apps, db::current_platform_tag())
            else {
                stats.app_targets_dropped += 1;
                continue;
            };
            let assigned: Option<i64> = conn.query_row("SELECT context_id FROM context_targets WHERE executable = ?1", [&resolved.executable], |row| row.get(0)).optional()?;
            if assigned.is_some_and(|id| id != context_id) {
                stats.app_targets_dropped += 1;
                continue;
            }
            if resolved.matched {
                stats.app_targets_matched += 1;
            } else {
                stats.app_targets_kept += 1;
            }
            let ResolvedImportTarget {
                executable,
                app_name,
                developer,
                platform,
                ..
            } = resolved;
            conn.execute(
                "INSERT INTO context_targets
                   (context_id, executable, app_name, developer, platform)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(executable) DO UPDATE SET
                   context_id = excluded.context_id,
                   app_name = excluded.app_name,
                   developer = excluded.developer,
                   platform = excluded.platform",
                params![context_id, executable, app_name, developer, platform],
            )?;
        }

        for target in &context.website_targets {
            let domain = target.domain.trim().to_lowercase();
            if domain.is_empty() {
                continue;
            }
            let assigned: Option<i64> = conn.query_row("SELECT context_id FROM context_website_targets WHERE domain = ?1", [&domain], |row| row.get(0)).optional()?;
            if assigned.is_some_and(|id| id != context_id) {
                stats.website_targets_skipped += 1;
                continue;
            }
            conn.execute(
                "INSERT INTO context_website_targets (context_id, domain)
                 VALUES (?1, ?2)
                 ON CONFLICT(domain) DO UPDATE SET context_id = excluded.context_id",
                params![context_id, domain],
            )?;
        }

        for sub_app in &context.sub_apps {
            import_sub_app_conn(conn, sub_app, Some(context_id), installed_apps, stats)?;
        }

        for snippet in &context.snippets {
            if snippet.trigger.trim().is_empty() || snippet.expansion.trim().is_empty() {
                stats.snippets_skipped += 1;
                continue;
            }
            let existing: bool = conn.query_row(
                "SELECT EXISTS(
                   SELECT 1 FROM snippets s
                   INNER JOIN snippet_contexts sc ON sc.snippet_id = s.id
                    WHERE s.trigger = ?1 AND sc.context_id = ?2
                 )",
                params![snippet.trigger.trim(), context_id],
                |row| row.get(0),
            )?;
            if existing {
                stats.snippets_already_existed += 1;
                continue;
            }
            match db::insert_snippet_returning_conn(
                conn,
                &snippet.trigger,
                &snippet.expansion,
                &snippet.instructions,
                Some(context_id),
            ) {
                Ok(_) => stats.snippets_inserted += 1,
                Err(error) => {
                    log::warn!(
                        "import_data: contextual snippet import failed trigger_chars={} error={error}",
                        snippet.trigger.chars().count()
                    );
                    stats.snippets_skipped += 1;
                }
            }
        }
    }

    for sub_app in &payload.sub_apps {
        import_sub_app_conn(conn, sub_app, None, installed_apps, stats)?;
    }

    Ok(())
}

#[derive(Debug, PartialEq)]
struct ResolvedImportTarget {
    executable: String,
    app_name: Option<String>,
    developer: Option<String>,
    platform: Option<String>,
    matched: bool,
}

fn resolve_import_target(
    target: &ExportContextTarget,
    installed_apps: &[crate::system::apps::InstalledApp],
    current_platform: Option<&str>,
) -> Option<ResolvedImportTarget> {
    let raw = target.executable.trim().to_lowercase();
    let executable = raw
        .trim_start_matches("?::")
        .split('#')
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    if executable.is_empty() {
        return None;
    }
    if let Some(app) = installed_apps
        .iter()
        .find(|app| app.exe.trim().eq_ignore_ascii_case(&executable))
    {
        return Some(ResolvedImportTarget {
            executable,
            app_name: target.app_name.clone().or_else(|| Some(app.name.clone())),
            developer: target.developer.clone().or_else(|| app.developer.clone()),
            platform: current_platform.map(str::to_string),
            matched: false,
        });
    }
    let app = crate::system::apps::closest_installed_app(
        &executable,
        target.app_name.as_deref(),
        target.developer.as_deref(),
        installed_apps,
    )?;
    Some(ResolvedImportTarget {
        executable: app.exe.trim().to_lowercase(),
        app_name: Some(app.name.clone()),
        developer: app.developer.clone(),
        platform: current_platform.map(str::to_string),
        matched: true,
    })
}

fn import_sub_app_conn(
    conn: &Connection,
    sub_app: &ExportSubApp,
    context_id: Option<i64>,
    installed_apps: &[crate::system::apps::InstalledApp],
    stats: &mut LibraryImportStats,
) -> AnyhowResult<()> {
    let as_target = ExportContextTarget {
        executable: sub_app.executable.clone(),
        app_name: sub_app.app_name.clone(),
        developer: None,
        platform: sub_app.platform.clone(),
    };
    let (Some(resolved), Ok(mode)) = (
        resolve_import_target(&as_target, installed_apps, db::current_platform_tag()),
        db::TitleMatchMode::parse(&sub_app.match_mode),
    ) else {
        stats.sub_apps_dropped += 1;
        return Ok(());
    };
    let pattern = sub_app.title_pattern.trim();
    let label = sub_app.label.trim();
    if pattern.is_empty() || label.is_empty() {
        stats.sub_apps_dropped += 1;
        return Ok(());
    }
    let existing: Option<Option<i64>> = conn.query_row("SELECT context_id FROM context_sub_apps WHERE executable = ?1 AND title_pattern = ?2 AND match_mode = ?3", params![resolved.executable, pattern, mode.as_str()], |row| row.get(0)).optional()?;
    if existing.is_some_and(|id| id.is_some() && id != context_id) {
        stats.sub_apps_dropped += 1;
        return Ok(());
    }
    let inserted = conn.execute(
        "INSERT INTO context_sub_apps
           (uuid, context_id, executable, app_name, label, icon, title_pattern, match_mode, platform)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(executable, title_pattern, match_mode) DO UPDATE SET
           context_id = COALESCE(excluded.context_id, context_sub_apps.context_id),
           label = excluded.label, icon = excluded.icon, updated_at = datetime('now')",
        params![
            Uuid::new_v4().to_string(),
            context_id,
            resolved.executable,
            resolved.app_name,
            label,
            sub_app.icon,
            pattern,
            mode.as_str(),
            resolved.platform,
        ],
    )?;
    stats.sub_apps_imported += usize::from(inserted > 0);
    Ok(())
}

fn context_key(context: &ExportContext) -> String {
    context
        .uuid
        .as_deref()
        .filter(|uuid| !uuid.trim().is_empty())
        .map(|uuid| format!("uuid:{uuid}"))
        .unwrap_or_else(|| format!("name:{}", context.name.trim().to_lowercase()))
}

fn import_context_conn(
    conn: &Connection,
    source: &ExportContext,
    stats: &mut LibraryImportStats,
) -> AnyhowResult<Option<i64>> {
    let formatting_override = source
        .contextual_formatting_override
        .or_else(|| source.contextual_formatting_disabled.then_some(true));
    let name = source.name.trim();
    if let Some(uuid) = source.uuid.as_deref() {
        anyhow::ensure!(Uuid::parse_str(uuid).is_ok() || (source.is_everywhere && uuid == "everywhere-0000-0000-0000-000000000001"), "Invalid Context identity in backup");
    }
    if name.is_empty() {
        stats.contexts_skipped += 1;
        return Ok(None);
    }
    if source.is_everywhere {
        let id = db::ensure_everywhere_context_conn(conn)?;
        conn.execute(
            "UPDATE contexts SET icon = ?1, tone = ?2, cleanup_intensity = ?3,
                    color = ?4, custom_instructions = ?5,
                    contextual_formatting_disabled = ?6, contextual_formatting_override = ?7, pinned_at = ?8, paste_in_chunks = ?10, t3_skill_mentions_disabled = COALESCE(?11, t3_skill_mentions_disabled),
                    send_phrase_override = CASE WHEN ?12 THEN ?13 ELSE send_phrase_override END,
                    updated_at = datetime('now')
              WHERE id = ?9",
            params![
                source.icon,
                source.tone,
                source.cleanup_intensity,
                source.color,
                source.custom_instructions,
                (formatting_override == Some(true)) as i64,
                formatting_override.map(i64::from),
                source.pinned_at,
                id,
                source.paste_in_chunks,
                source.t3_skill_mentions_disabled,
                source.send_phrase_override.is_some(),
                source.send_phrase_override.flatten(),
            ],
        )?;
        stats.contexts_already_existed += 1;
        if let Some(uuid) = source.uuid.as_deref() {
            let local: String = conn.query_row("SELECT uuid FROM contexts WHERE id=?1", [id], |r| r.get(0))?;
            db::resolve_pending_contexts(conn, uuid, id, &local)?;
        }
        return Ok(Some(id));
    }

    let existing_by_uuid: Option<i64> = if let Some(uuid) = source
        .uuid
        .as_deref()
        .filter(|uuid| !uuid.trim().is_empty())
    {
        conn.query_row(
            "SELECT id FROM contexts WHERE uuid = ?1",
            params![uuid],
            |row| row.get(0),
        )
        .optional()?
    } else {
        None
    };
    let existing_by_name: Option<i64> = conn
        .query_row(
            "SELECT id FROM contexts WHERE name = ?1 COLLATE NOCASE",
            params![name],
            |row| row.get(0),
        )
        .optional()?;
    if existing_by_uuid.is_none() {
        if let Some(uuid) = source.uuid.as_deref() {
            let alias: Option<(i64, Option<String>)> = conn.query_row("SELECT c.id,a.source_name FROM backup_context_aliases a JOIN contexts c ON c.uuid=a.local_uuid WHERE a.source_uuid=?1", [uuid], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
            if let Some((id, original_name)) = alias {
                if original_name.as_deref().is_none_or(|original| original.eq_ignore_ascii_case(name)) {
                    let local: String = conn.query_row("SELECT uuid FROM contexts WHERE id=?1", [id], |r| r.get(0))?;
                    db::resolve_pending_contexts(conn, uuid, id, &local)?;
                    stats.contexts_already_existed += 1;
                    return Ok(Some(id));
                }
            }
        }
    }
    let existing: Option<i64> = existing_by_uuid.or(existing_by_name);

    if existing_by_uuid.is_some() || existing_by_name.is_none() {
        if let Some(uuid) = source.uuid.as_deref() {
            conn.execute("DELETE FROM backup_context_aliases WHERE source_uuid=?1", [uuid])?;
        }
    }

    if let Some(id) = existing {
        if source.uuid.is_some() && existing_by_uuid.is_none() {
            conn.execute("INSERT INTO backup_context_aliases(source_uuid,local_uuid,source_name) SELECT ?1,uuid,?3 FROM contexts WHERE id=?2 ON CONFLICT(source_uuid) DO UPDATE SET local_uuid=excluded.local_uuid,source_name=excluded.source_name", params![source.uuid,id,name])?;
            let local: String = conn.query_row("SELECT uuid FROM contexts WHERE id=?1", [id], |r| r.get(0))?;
            db::resolve_pending_contexts(conn, source.uuid.as_deref().expect("source identity exists"), id, &local)?;
            stats.contexts_already_existed += 1;
            stats.context_conflicts += 1;
            return Ok(Some(id));
        }
        if existing_by_name.is_none() || existing_by_name == Some(id) {
            conn.execute(
                "UPDATE contexts SET name = ?1, icon = ?2, tone = ?3,
                        cleanup_intensity = ?4, color = ?5, custom_instructions = ?6,
                        contextual_formatting_disabled = ?7, contextual_formatting_override = ?8, pinned_at = ?9, paste_in_chunks = ?11, t3_skill_mentions_disabled = COALESCE(?12, t3_skill_mentions_disabled),
                        send_phrase_override = CASE WHEN ?13 THEN ?14 ELSE send_phrase_override END,
                        updated_at = datetime('now')
                  WHERE id = ?10",
                params![
                    name,
                    source.icon,
                    source.tone,
                    source.cleanup_intensity,
                    source.color,
                    source.custom_instructions,
                    (formatting_override == Some(true)) as i64,
                    formatting_override.map(i64::from),
                    source.pinned_at,
                    id,
                    source.paste_in_chunks,
                    source.t3_skill_mentions_disabled,
                    source.send_phrase_override.is_some(),
                    source.send_phrase_override.flatten(),
                ],
            )?;
        } else {
            conn.execute(
                "UPDATE contexts SET icon = ?1, tone = ?2,
                        cleanup_intensity = ?3, color = ?4, custom_instructions = ?5,
                        contextual_formatting_disabled = ?6, contextual_formatting_override = ?7, pinned_at = ?8, paste_in_chunks = ?10, t3_skill_mentions_disabled = COALESCE(?11, t3_skill_mentions_disabled),
                    send_phrase_override = CASE WHEN ?12 THEN ?13 ELSE send_phrase_override END,
                        updated_at = datetime('now')
                  WHERE id = ?9",
                params![
                    source.icon,
                    source.tone,
                    source.cleanup_intensity,
                    source.color,
                    source.custom_instructions,
                    (formatting_override == Some(true)) as i64,
                    formatting_override.map(i64::from),
                    source.pinned_at,
                    id,
                    source.paste_in_chunks,
                    source.t3_skill_mentions_disabled,
                    source.send_phrase_override.is_some(),
                    source.send_phrase_override.flatten(),
                ],
            )?;
        }
        stats.contexts_already_existed += 1;
        if let Some(uuid) = source.uuid.as_deref() {
            let local: String = conn.query_row("SELECT uuid FROM contexts WHERE id=?1", [id], |r| r.get(0))?;
            db::resolve_pending_contexts(conn, uuid, id, &local)?;
        }
        return Ok(Some(id));
    }

    let user_context_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM contexts WHERE is_everywhere = 0",
        [],
        |row| row.get(0),
    )?;
    if user_context_count >= db::MAX_USER_CONTEXTS {
        stats.contexts_skipped += 1;
        return Ok(None);
    }

    let uuid = source
        .uuid
        .as_deref()
        .filter(|uuid| Uuid::parse_str(uuid).is_ok())
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let inserted = conn.execute(
        "INSERT INTO contexts
           (uuid, name, is_everywhere, icon, tone, cleanup_intensity, color,
            custom_instructions, contextual_formatting_disabled, contextual_formatting_override, pinned_at, paste_in_chunks, t3_skill_mentions_disabled, send_phrase_override)
         VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, COALESCE(?12, 0), ?13)",
        params![
            uuid,
            name,
            source.icon,
            source.tone,
            source.cleanup_intensity,
            source.color,
            source.custom_instructions,
            (formatting_override == Some(true)) as i64,
            formatting_override.map(i64::from),
            source.pinned_at,
            source.paste_in_chunks,
            source.t3_skill_mentions_disabled,
            source.send_phrase_override.flatten(),
        ],
    );
    match inserted {
        Ok(_) => {
            stats.contexts_inserted += 1;
            let id = conn.last_insert_rowid();
            db::resolve_pending_contexts(conn, &uuid, id, &uuid)?;
            Ok(Some(id))
        }
        Err(error) if error.to_string().contains("UNIQUE constraint failed") => {
            let by_name: Option<i64> = conn
                .query_row(
                    "SELECT id FROM contexts WHERE name = ?1 COLLATE NOCASE",
                    params![name],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(id) = by_name {
                stats.contexts_already_existed += 1;
                Ok(Some(id))
            } else {
                stats.contexts_skipped += 1;
                Ok(None)
            }
        }
        Err(error) => Err(error.into()),
    }
}

fn import_canonical_dictionary_conn(
    conn: &Connection,
    source: &ExportDictionaryEntry,
    stats: &mut LibraryImportStats,
) -> AnyhowResult<Option<i64>> {
    let term = source.term.trim();
    if term.is_empty() {
        stats.dictionary_skipped += 1;
        return Ok(None);
    }
    if let Some(id) = conn
        .query_row(
            "SELECT id FROM dictionary WHERE term = ?1",
            params![term],
            |row| row.get(0),
        )
        .optional()?
    {
        stats.dictionary_already_existed += 1;
        return Ok(Some(id));
    }

    let uuid = source
        .uuid
        .as_deref()
        .filter(|uuid| Uuid::parse_str(uuid).is_ok())
        .filter(|uuid| {
            conn.query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM dictionary WHERE uuid = ?1)",
                params![uuid],
                |row| row.get(0),
            )
            .unwrap_or(false)
        })
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    match conn.execute(
        "INSERT INTO dictionary
           (uuid, term, mistake, auto_learned, correction_count, confidence_tier, created_at, replacement_confidence)
         VALUES (?1, ?2, NULL, ?3, ?4, ?5, CASE WHEN ?6 = '' THEN datetime('now') ELSE ?6 END, ?7)",
        params![
            uuid,
            term,
            source.auto_learned as i64,
            source.correction_count.max(0),
            source.confidence_tier,
            source.created_at,
            if matches!(source.replacement_confidence.as_str(), "low" | "default" | "high") { &source.replacement_confidence } else { "default" },
        ],
    ) {
        Ok(_) => {
            stats.dictionary_inserted += 1;
            Ok(Some(conn.last_insert_rowid()))
        }
        Err(error) if error.to_string().contains("UNIQUE constraint failed") => {
            let id: Option<i64> = conn
                .query_row(
                    "SELECT id FROM dictionary WHERE term = ?1",
                    params![term],
                    |row| row.get(0),
                )
                .optional()?;
            if id.is_some() {
                stats.dictionary_already_existed += 1;
            } else {
                stats.dictionary_skipped += 1;
            }
            Ok(id)
        }
        Err(error) => {
            stats.dictionary_skipped += 1;
            log::warn!(
                "import_data: canonical dictionary insert failed term_chars={} error={error}",
                term.chars().count()
            );
            Ok(None)
        }
    }
}

fn import_correction_conn(
    conn: &Connection,
    correction: ImportCorrection<'_>,
    stats: &mut LibraryImportStats,
) -> AnyhowResult<()> {
    let context_id = correction.context_id;
    let dictionary_id = correction.dictionary_id;
    let mistake = correction.mistake.trim();
    if mistake.is_empty() {
        stats.dictionary_corrections_skipped += 1;
        return Ok(());
    }

    let competing: bool = conn.query_row(
        "SELECT EXISTS(
             SELECT 1 FROM dictionary_corrections
              WHERE context_id = ?1 AND mistake = ?2 AND dictionary_id != ?3
         )",
        params![context_id, mistake, dictionary_id],
        |row| row.get(0),
    )?;
    if competing {
        stats.dictionary_corrections_skipped += 1;
        return Ok(());
    }

    let existing: Option<ExistingCorrection> = conn
        .query_row(
            "SELECT id, uuid, auto_learned, correction_count, confidence_tier, last_seen_at
               FROM dictionary_corrections
              WHERE context_id = ?1 AND dictionary_id = ?2 AND mistake = ?3",
            params![context_id, dictionary_id, mistake],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get::<_, i64>(2)? != 0,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                ))
            },
        )
        .optional()?;

    if let Some((
        id,
        _existing_uuid,
        existing_auto,
        existing_count,
        existing_tier,
        existing_last_seen,
    )) = existing
    {
        if !existing_auto && correction.auto_learned {
            stats.dictionary_corrections_skipped += 1;
            return Ok(());
        }
        if !correction.auto_learned && existing_auto {
            conn.execute(
                "UPDATE dictionary_corrections
                    SET auto_learned = 0, correction_count = 0,
                        confidence_tier = 'manual', last_seen_at = NULL
                  WHERE id = ?1",
                params![id],
            )?;
            stats.dictionary_corrections_skipped += 1;
            return Ok(());
        }
        if existing_auto && correction.auto_learned {
            let tier =
                if confidence_rank(correction.confidence_tier) > confidence_rank(&existing_tier) {
                    correction.confidence_tier
                } else {
                    &existing_tier
                };
            let last_seen = later_timestamp(
                existing_last_seen,
                correction.last_seen_at.map(str::to_string),
            );
            conn.execute(
                "UPDATE dictionary_corrections
                    SET correction_count = ?1, confidence_tier = ?2, last_seen_at = ?3
                  WHERE id = ?4",
                params![
                    existing_count.max(correction.correction_count.max(0)),
                    tier,
                    last_seen,
                    id,
                ],
            )?;
        }
        stats.dictionary_corrections_skipped += 1;
        return Ok(());
    }

    let mapping_uuid = correction
        .source_uuid
        .filter(|uuid| Uuid::parse_str(uuid).is_ok())
        .filter(|uuid| {
            conn.query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM dictionary_corrections WHERE uuid = ?1)",
                params![uuid],
                |row| row.get(0),
            )
            .unwrap_or(false)
        })
        .map(str::to_string)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let created_at = correction
        .created_at
        .filter(|value| !value.is_empty())
        .unwrap_or("");
    conn.execute(
        "INSERT INTO dictionary_corrections
           (uuid, context_id, dictionary_id, mistake, auto_learned,
            correction_count, confidence_tier, last_seen_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                 CASE WHEN ?9 = '' THEN datetime('now') ELSE ?9 END)",
        params![
            mapping_uuid,
            context_id,
            dictionary_id,
            mistake,
            correction.auto_learned as i64,
            correction.correction_count.max(0),
            if correction.confidence_tier.trim().is_empty() {
                "low"
            } else {
                correction.confidence_tier
            },
            correction.last_seen_at,
            created_at,
        ],
    )?;
    stats.dictionary_corrections_inserted += 1;
    Ok(())
}

fn confidence_rank(tier: &str) -> u8 {
    match tier {
        "high" => 3,
        "medium" => 2,
        "low" => 1,
        _ => 0,
    }
}

fn later_timestamp(left: Option<String>, right: Option<String>) -> Option<String> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.max(right)),
        (left, right) => left.or(right),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::db;

    #[test]
    fn paste_chunks_backup_round_trip_and_old_payload_default() {
        let source = db::open(":memory:").unwrap();
        db::insert_context_with_delivery(&source, "CLI chunks", None, None, None, None, false, true).unwrap();
        let (_, contexts) = export_contextual_library(&source).unwrap();
        let context = contexts.into_iter().find(|c| c.name == "CLI chunks").unwrap();
        assert!(context.paste_in_chunks);
        let target = db::open(":memory:").unwrap();
        let conn = target.lock().unwrap();
        let mut stats = LibraryImportStats::default();
        let id = import_context_conn(&conn, &context, &mut stats).unwrap().unwrap();
        assert!(conn.query_row("SELECT paste_in_chunks FROM contexts WHERE id = ?1", [id], |row| row.get::<_, bool>(0)).unwrap());
        import_context_conn(&conn, &context, &mut stats).unwrap();
        assert!(conn.query_row("SELECT paste_in_chunks FROM contexts WHERE id = ?1", [id], |row| row.get::<_, bool>(0)).unwrap());
        let mut old = serde_json::to_value(&context).unwrap();
        old.as_object_mut().unwrap().remove("paste_in_chunks");
        let old: ExportContext = serde_json::from_value(old).unwrap();
        assert!(!old.paste_in_chunks);
    }

    #[test]
    fn t3_context_backup_preserves_opt_out_and_legacy_imports() {
        let source = db::open(":memory:").unwrap();
        let context =
            db::insert_context_returning(&source, "T3 backup", None, None, None, None, false)
                .unwrap();
        db::update_context_t3_skill_mentions(&source, context.id, false).unwrap();
        let (_, contexts) = export_contextual_library(&source).unwrap();
        let mut exported = contexts
            .into_iter()
            .find(|c| c.name == "T3 backup")
            .unwrap();
        assert_eq!(exported.t3_skill_mentions_disabled, Some(true));
        let target = db::open(":memory:").unwrap();
        let conn = target.lock().unwrap();
        let mut stats = LibraryImportStats::default();
        let id = import_context_conn(&conn, &exported, &mut stats)
            .unwrap()
            .unwrap();
        exported.t3_skill_mentions_disabled = None;
        import_context_conn(&conn, &exported, &mut stats).unwrap();
        assert!(conn
            .query_row(
                "SELECT t3_skill_mentions_disabled FROM contexts WHERE id=?1",
                [id],
                |r| r.get::<_, bool>(0)
            )
            .unwrap());
        assert!(!exportable_setting_keys().any(|key| key == store::T3_CONNECTION));
        assert!(!exportable_setting_keys().any(|key| key == store::T3_DICTIONARY_OWNERSHIP));
        assert!(!exportable_setting_keys().any(|key| key == store::T3_CREDENTIAL_CLEANUP));
        assert!(!exportable_setting_keys().any(|key| key == store::KEY_T3_INTEGRATION));
        assert!(!exportable_setting_keys().any(|key| key == store::KEY_T3_INTEGRATION_ALTERNATE));
    }

    #[test]
    fn contextual_backup_round_trip_preserves_context_scoped_corrections() {
        let source = db::open(":memory:").expect("source db");
        let development =
            db::insert_context_returning(&source, "Development", None, None, None, None, false)
                .expect("development context");
        let writing =
            db::insert_context_returning(&source, "Writing", None, None, None, None, false)
                .expect("writing context");
        db::update_context_settings_with_override(
            &source,
            db::EVERYWHERE_CONTEXT_ID,
            None,
            None,
            None,
            None,
            Some(true),
        )
        .unwrap();
        db::update_context_settings_with_override(
            &source,
            development.id,
            None,
            None,
            None,
            None,
            Some(false),
        )
        .unwrap();
        db::patch_context_settings(&source, development.id, serde_json::from_value(serde_json::json!({"sendPhraseOverride": true})).unwrap()).unwrap();
        db::assign_context_target(&source, development.id, "code.exe").expect("app target");
        db::assign_context_website(&source, writing.id, "mail.example.com")
            .expect("website target");
        let canonical = db::insert_dictionary_entry_returning(
            &source,
            "Groq",
            Some("grock"),
            Some(development.id),
        )
        .expect("development mapping");
        db::set_dictionary_context_assignment(&source, writing.id, canonical.id, true)
            .expect("share canonical identity");
        db::insert_dictionary_entry_auto_learned_for_context(
            &source,
            writing.id,
            "Groq",
            Some("rock"),
            "high",
        )
        .expect("writing mapping");
        db::insert_snippet_returning(&source, "sig", "signature", "", Some(development.id))
            .expect("snippet");

        let (dictionary, contexts) = export_contextual_library(&source).expect("export");
        assert_eq!(contexts.len(), 3);
        assert!(contexts
            .iter()
            .find(|context| context.name == "Development")
            .expect("development export")
            .dictionary
            .iter()
            .flat_map(|entry| entry.corrections.iter())
            .any(|correction| correction.mistake == "grock"));
        assert!(contexts
            .iter()
            .find(|context| context.name == "Writing")
            .expect("writing export")
            .dictionary
            .iter()
            .flat_map(|entry| entry.corrections.iter())
            .any(|correction| correction.mistake == "rock"));

        let target = db::open(":memory:").expect("target db");
        let payload = ExportPayload {
            version: "2".to_string(),
            app_version: "test".to_string(),
            exported_at: "test".to_string(),
            stats: ExportStats::default(),
            activity: None,
            history: None,
            settings: serde_json::Value::Null,
            dictionary,
            snippets: Vec::new(),
            contexts,
            sub_apps: Vec::new(),
        };
        let mut first_stats = LibraryImportStats::default();
        {
            let mut conn = target.lock().expect("target lock");
            let tx = conn.transaction().expect("target transaction");
            import_contextual_library_conn(&tx, &payload, &[app("Code", "code.exe")], &mut first_stats).expect("import");
            tx.commit().expect("commit");
        }
        let target_contexts = db::query_contexts(&target).expect("contexts");
        let target_development = target_contexts
            .iter()
            .find(|context| context.name == "Development")
            .expect("target development");
        let target_writing = target_contexts
            .iter()
            .find(|context| context.name == "Writing")
            .expect("target writing");
        assert_eq!(
            db::query_context(&target, db::EVERYWHERE_CONTEXT_ID)
                .unwrap()
                .contextual_formatting_override,
            Some(true)
        );
        assert_eq!(
            target_development.contextual_formatting_override,
            Some(false)
        );
        assert_eq!(target_writing.contextual_formatting_override, None);
        assert_eq!(target_development.send_phrase_override, Some(true));
        assert_eq!(target_writing.send_phrase_override, None);
        let development_entry = db::query_dictionary_for_context(&target, target_development.id)
            .expect("development dictionary")
            .into_iter()
            .find(|entry| entry.term == "Groq")
            .expect("development canonical");
        let writing_entry = db::query_dictionary_for_context(&target, target_writing.id)
            .expect("writing dictionary")
            .into_iter()
            .find(|entry| entry.term == "Groq")
            .expect("writing canonical");
        assert_eq!(development_entry.mistake.as_deref(), Some("grock"));
        assert_eq!(writing_entry.mistake.as_deref(), Some("rock"));
        assert_eq!(first_stats.dictionary_corrections_inserted, 2);
        assert_eq!(
            db::query_context_targets(&target, Some(target_development.id))
                .expect("target app")
                .len(),
            1
        );
        assert_eq!(
            db::query_context_website_targets(&target, Some(target_writing.id))
                .expect("target website")
                .len(),
            1
        );

        let before = db::query_dictionary_for_context(&target, target_writing.id)
            .expect("before repeated import")
            .into_iter()
            .find(|entry| entry.term == "Groq")
            .expect("writing before repeated import")
            .corrections
            .len();
        let mut second_stats = LibraryImportStats::default();
        {
            let mut conn = target.lock().expect("target relock");
            let tx = conn.transaction().expect("repeat transaction");
            import_contextual_library_conn(&tx, &payload, &[app("Code", "code.exe")], &mut second_stats)
                .expect("repeat import");
            tx.commit().expect("repeat commit");
        }
        let after = db::query_dictionary_for_context(&target, target_writing.id)
            .expect("after repeated import")
            .into_iter()
            .find(|entry| entry.term == "Groq")
            .expect("writing after repeated import")
            .corrections
            .len();
        assert_eq!(before, after);
        assert_eq!(second_stats.snippets_already_existed, 1);
        assert_eq!(second_stats.snippets_skipped, 0);
    }

    fn app(name: &str, exe: &str) -> crate::system::apps::InstalledApp {
        crate::system::apps::InstalledApp {
            name: name.to_string(),
            exe: exe.to_string(),
            developer: None,
        }
    }

    fn target(executable: &str, name: Option<&str>, platform: Option<&str>) -> ExportContextTarget {
        ExportContextTarget {
            executable: executable.to_string(),
            app_name: name.map(str::to_string),
            developer: None,
            platform: platform.map(str::to_string),
        }
    }

    #[test]
    fn import_rebinds_foreign_targets_to_closest_local_app() {
        let installed = [app("Google Chrome", "google-chrome"), app("Slack", "slack")];
        let resolved = resolve_import_target(
            &target("chrome.exe", Some("Google Chrome"), Some("windows")),
            &installed,
            Some("linux"),
        )
        .expect("closest match");
        assert_eq!(resolved.executable, "google-chrome");
        assert_eq!(resolved.platform.as_deref(), Some("linux"));
        assert!(resolved.matched);
    }

    #[test]
    fn activity_follows_context_matched_by_name_on_import() {
        let source = db::open(":memory:").unwrap();
        let source_context = db::insert_context_returning(&source, "Work", None, None, None, None, false).unwrap();
        db::insert_transcription_returning(&source, "synthetic words", "synthetic words", 2, 1000, "test", None, Some(source_context.id)).unwrap();
        let (_, contexts) = export_contextual_library(&source).unwrap();
        let activity = backup_stats::export_activity(&source).unwrap();
        let history = backup_history::export_history_conn(&source.lock().unwrap()).unwrap();
        let dest = db::open(":memory:").unwrap();
        let local_context = db::insert_context_returning(&dest, "Work", None, None, None, None, false).unwrap();
        let conn = dest.lock().unwrap();
        let local_uuid: String = conn.query_row("SELECT uuid FROM contexts WHERE id = ?1", [local_context.id], |r| r.get(0)).unwrap();
        assert_ne!(contexts.iter().find(|context| context.name == "Work").unwrap().uuid.as_deref(), Some(local_uuid.as_str()));
        backup_history::import_history(&conn, &history, &contexts).unwrap();
        backup_stats::import_activity(&conn, &activity, &contexts, &Default::default()).unwrap();
        backup_stats::import_activity(&conn, &activity, &contexts, &Default::default()).unwrap();
        let words: i64 = conn.query_row("SELECT total_words FROM transcription_context_daily_stats WHERE context_uuid = ?1", [&local_uuid], |r| r.get(0)).unwrap();
        assert_eq!(words, 2);
    }

    #[test]
    fn import_drops_foreign_targets_without_a_local_match() {
        let installed = [app("Slack", "slack")];
        assert_eq!(
            resolve_import_target(
                &target("winword.exe", Some("Microsoft Word"), Some("windows")),
                &installed,
                Some("linux"),
            ),
            None
        );
        assert_eq!(resolve_import_target(&target("?::photoshop.app", None, None), &installed, Some("linux")), None);
    }

    #[test]
    fn same_named_context_with_different_identity_keeps_local_settings() {
        let source = db::open(":memory:").unwrap();
        let imported = db::insert_context_returning(&source, "Work", None, Some("casual"), None, None, false).unwrap();
        let (_, contexts) = export_contextual_library(&source).unwrap();
        let context = contexts.iter().find(|context| context.name == imported.name).unwrap();
        let dest = db::open(":memory:").unwrap();
        let local = db::insert_context_returning(&dest, "Work", None, Some("formal"), None, None, false).unwrap();
        let conn = dest.lock().unwrap();
        let mut stats = LibraryImportStats::default();
        assert_eq!(import_context_conn(&conn, context, &mut stats).unwrap(), Some(local.id));
        let tone: String = conn.query_row("SELECT tone FROM contexts WHERE id = ?1", [local.id], |r| r.get(0)).unwrap();
        assert_eq!(tone, "formal");
        assert_eq!(stats.context_conflicts, 1);
    }

    #[test]
    fn import_drops_ambiguous_foreign_matches() {
        let installed = [app("Visual Studio Code", "code-one"), app("Visual Studio Code", "code-two")];
        assert_eq!(resolve_import_target(&target("Code.exe", Some("Visual Studio Code"), Some("windows")), &installed, Some("macos")), None);
    }

    #[test]
    fn import_matches_a_mac_bundle_to_windows_name() {
        let installed = [app("Microsoft Word", "winword.exe")];
        let matched = resolve_import_target(&target("com.microsoft.Word", Some("Microsoft Word"), Some("macos")), &installed, Some("windows")).unwrap();
        assert_eq!(matched.executable, "winword.exe");
        assert!(matched.matched);
    }

    #[test]
    fn import_matches_a_bundle_component_without_an_app_name() {
        let installed = [app("Microsoft Excel", "com.microsoft.Excel")];
        let matched = resolve_import_target(&target("EXCEL.EXE", None, Some("windows")), &installed, Some("macos")).unwrap();
        assert_eq!(matched.executable, "com.microsoft.excel");
        let ambiguous = [app("Excel", "com.microsoft.Excel"), app("Excel", "org.example.Excel")];
        assert!(resolve_import_target(&target("EXCEL.EXE", None, Some("windows")), &ambiguous, Some("macos")).is_none());
    }

    #[test]
    fn import_does_not_move_an_existing_app_assignment() {
        let source = db::open(":memory:").unwrap();
        let incoming = db::insert_context_returning(&source, "Incoming", None, None, None, None, false).unwrap();
        db::assign_context_target(&source, incoming.id, "code.exe").unwrap();
        let (dictionary, contexts) = export_contextual_library(&source).unwrap();
        let payload = ExportPayload { version: "2".into(), app_version: "test".into(), exported_at: "test".into(), stats: ExportStats::default(), activity: None, history: None, settings: serde_json::json!({}), dictionary, snippets: vec![], contexts, sub_apps: vec![] };
        let dest = db::open(":memory:").unwrap();
        let existing = db::insert_context_returning(&dest, "Existing", None, None, None, None, false).unwrap();
        db::assign_context_target(&dest, existing.id, "code.exe").unwrap();
        let conn = dest.lock().unwrap();
        let mut stats = LibraryImportStats::default();
        import_contextual_library_conn(&conn, &payload, &[app("Code", "code.exe")], &mut stats).unwrap();
        let owner: i64 = conn.query_row("SELECT context_id FROM context_targets WHERE executable = 'code.exe'", [], |r| r.get(0)).unwrap();
        assert_eq!(owner, existing.id);
        assert_eq!(stats.app_targets_dropped, 1);
    }

    #[test]
    fn import_drops_targets_that_are_not_installed_on_same_platform() {
        assert!(resolve_import_target(&target("Obsidian.exe", Some("Obsidian"), Some("windows")), &[], Some("windows")).is_none());
    }

    #[test]
    fn sub_apps_round_trip_and_unmatched_apps_are_left_out() {
        let source = db::open(":memory:").expect("source");
        let work = db::insert_context_returning(&source, "Work", None, None, None, None, false)
            .expect("ctx");
        let mut ids = Vec::new();
        for (exe, label) in [
            ("discord", "Acme"),
            ("photoshop.app", "Retouch"),
            ("slack", "Loose"),
        ] {
            ids.push(
                db::create_sub_app(
                    &source,
                    db::NewSubApp {
                        executable: exe,
                        app_name: None,
                        label,
                        icon: Some("briefcase"),
                        title_pattern: label,
                        match_mode: db::TitleMatchMode::Contains,
                    },
                )
                .expect("sub-app")
                .id,
            );
        }
        db::assign_sub_app(&source, ids[0], Some(work.id)).expect("assign");
        db::assign_sub_app(&source, ids[1], Some(work.id)).expect("assign");
        source
            .lock()
            .expect("lock")
            .execute(
                "UPDATE context_sub_apps SET platform = 'macos' WHERE executable = 'photoshop.app'",
                [],
            )
            .expect("tag");
        let (dictionary, contexts) = export_contextual_library(&source).expect("export");
        let payload = ExportPayload {
            version: "2".to_string(),
            app_version: "test".to_string(),
            exported_at: "test".to_string(),
            stats: ExportStats::default(),
            activity: None,
            history: None,
            settings: serde_json::Value::Null,
            dictionary,
            snippets: Vec::new(),
            contexts,
            sub_apps: export_unassigned_sub_apps(&source).expect("unassigned"),
        };

        let target = db::open(":memory:").expect("target");
        let installed = [app("Discord", "discord"), app("Slack", "slack")];
        let mut stats = LibraryImportStats::default();
        {
            let mut conn = target.lock().expect("lock");
            let tx = conn.transaction().expect("tx");
            import_contextual_library_conn(&tx, &payload, &installed, &mut stats).expect("import");
            tx.commit().expect("commit");
        }
        let imported = db::query_sub_apps(&target).expect("sub-apps");
        let acme = imported.iter().find(|s| s.label == "Acme").expect("acme");
        assert!(
            acme.context_id.is_some(),
            "assigned sub-app keeps its Context"
        );
        assert_eq!(acme.icon.as_deref(), Some("briefcase"));
        let loose = imported.iter().find(|s| s.label == "Loose").expect("loose");
        assert!(loose.context_id.is_none(), "unassigned sub-app returns to the list");
        let expected_dropped = 1;
        assert_eq!(stats.sub_apps_dropped, expected_dropped);
        assert_eq!(stats.sub_apps_imported, 3 - expected_dropped);
    }
}
