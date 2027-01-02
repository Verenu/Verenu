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

#[derive(Debug, Default, serde::Serialize)]
pub struct LibraryImportStats {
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
    pub website_targets_skipped: usize,
}

struct ImportCorrection<'a> {
    context_id: i64,
    dictionary_id: i64,
    mistake: &'a str,
    auto_learned: bool,
    correction_count: i64,
    confidence_tier: &'a str,
    last_seen_at: Option<&'a str>,
    created_at: &'a str,
    source_uuid: Option<&'a str>,
}

type ExistingCorrection = (i64, bool, i64, String, Option<String>);

#[derive(serde::Serialize)]
pub struct ImportSummary {
    pub settings_applied: usize,
    pub settings_skipped: usize,
    #[serde(flatten)]
    pub library: LibraryImportStats,
    pub history_inserted: usize,
    pub history_existing: usize,
    pub history_conflicts: usize,
    pub history_expired: usize,
    pub history_context_unmatched: usize,
    pub activity_conflicts: usize,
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
                export_sub_apps_conn(&conn, None).map_err(|e| e.to_string())?,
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
    let mut settings_skipped = 0usize;
    let mut library_stats = LibraryImportStats::default();
    let initial_settings = settings.snapshot()?;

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
                            let Some(resolved) = resolve_import_target(&source, installed_apps, db::current_platform_tag())
                                .filter(|resolved| !mappings.iter().any(|existing| existing.exe.eq_ignore_ascii_case(&resolved.executable)))
                            else {
                                library_stats.app_targets_dropped += 1;
                                continue;
                            };
                            mapping.exe = resolved.executable;
                            mapping.name = resolved.app_name.unwrap_or(mapping.name);
                            mappings.push(mapping);
                            library_stats.app_targets_matched += 1;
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
                }
                Err(e) => {
                    log::warn!("import_data: skipping invalid setting '{key}': {e}");
                    settings_skipped += 1;
                }
            }
        }
    }

    let settings_applied = pending_settings.len();
    let restores = |matches: fn(&str) -> bool| pending_settings.iter().any(|(key, _)| matches(key));
    let imported_retention = pending_settings.iter().find(|(key, _)| key == store::HISTORY_RETENTION).map(|(_, value)| value);
    let effects = ImportEffects {
        analytics: restores(|key| key == store::ANALYTICS_ENABLED),
        runtime_icons: restores(crate::app_tray::setting_updates_runtime_icons),
        #[cfg(target_os = "windows")]
        appearance: restores(|key| key == store::APPEARANCE_MODE || key == store::CUSTOM_THEME),
        history_prune_days: imported_retention.and_then(|value| value.as_str()).and_then(store::history_retention_days),
    };
    let effective_retention_days = store::history_retention_days(
        imported_retention.or_else(|| initial_settings.get(store::HISTORY_RETENTION)).and_then(|value| value.as_str()).unwrap_or("30 days"),
    );
    let imports_retention = imported_retention.is_some();

    let mut history_stats = backup_history::HistoryImportStats::default();
    let mut activity_conflicts = 0;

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
            let cutoff = effective_retention_days.map(|days| (chrono::Utc::now().naive_utc() - chrono::Duration::days(days)).format("%Y-%m-%d %H:%M:%S").to_string());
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

    completed(effects);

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
        library: library_stats,
        history_inserted: history_stats.inserted,
        history_existing: history_stats.existing,
        history_conflicts: history_stats.conflicts,
        history_expired: history_stats.expired,
        history_context_unmatched: history_stats.context_unmatched,
        activity_conflicts,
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
    let dictionary = db::query_all(
        conn,
        "SELECT uuid, term, auto_learned, correction_count, confidence_tier,
                created_at, replacement_confidence
           FROM dictionary
          ORDER BY id",
        [],
        |row| {
            Ok(ExportDictionaryEntry {
                uuid: row.get(0)?,
                term: row.get(1)?,
                replacement_confidence: row.get(6)?,
                mistake: None,
                auto_learned: row.get(2)?,
                correction_count: row.get(3)?,
                confidence_tier: row.get(4)?,
                created_at: row.get(5)?,
            })
        },
    )?;

    let mut corrections_by_key: HashMap<(i64, i64), Vec<ExportDictionaryCorrection>> =
        HashMap::new();
    let corrections = db::query_all(
        conn,
        "SELECT context_id, dictionary_id, uuid, mistake, auto_learned,
                correction_count, confidence_tier, last_seen_at, created_at
           FROM dictionary_corrections
          ORDER BY context_id, dictionary_id, id",
        [],
        |row| {
            Ok((
                (row.get(0)?, row.get(1)?),
                ExportDictionaryCorrection {
                    uuid: row.get(2)?,
                    mistake: row.get(3)?,
                    auto_learned: row.get(4)?,
                    correction_count: row.get(5)?,
                    confidence_tier: row.get(6)?,
                    last_seen_at: row.get(7)?,
                    created_at: row.get(8)?,
                },
            ))
        },
    )?;
    for (key, correction) in corrections {
        corrections_by_key.entry(key).or_default().push(correction);
    }

    let mut contexts: Vec<(i64, ExportContext)> = db::query_all(
        conn,
        "SELECT id, uuid, name, is_everywhere, icon, tone, cleanup_intensity, color,
                custom_instructions, contextual_formatting_disabled, pinned_at, paste_in_chunks, t3_skill_mentions_disabled, contextual_formatting_override, send_phrase_override
           FROM contexts
          ORDER BY is_everywhere DESC, id",
        [],
        |row| {
            Ok((
                row.get(0)?,
                ExportContext {
                    uuid: row.get(1)?,
                    name: row.get(2)?,
                    is_everywhere: row.get(3)?,
                    icon: row.get(4)?,
                    tone: row.get(5)?,
                    cleanup_intensity: row.get(6)?,
                    color: row.get(7)?,
                    custom_instructions: row.get(8)?,
                    contextual_formatting_disabled: row.get(9)?,
                    pinned_at: row.get(10)?,
                    paste_in_chunks: row.get(11)?,
                    t3_skill_mentions_disabled: Some(row.get(12)?),
                    contextual_formatting_override: row.get(13)?,
                    send_phrase_override: Some(row.get(14)?),
                    dictionary: Vec::new(),
                    snippets: Vec::new(),
                    targets: Vec::new(),
                    website_targets: Vec::new(),
                    sub_apps: Vec::new(),
                },
            ))
        },
    )?;

    for (context_id, context) in &mut contexts {
        let context_id = *context_id;
        context.dictionary = db::query_all(
            conn,
            "SELECT d.term, d.uuid, d.id
               FROM dictionary d
               INNER JOIN dictionary_contexts dc ON dc.dictionary_id = d.id
              WHERE dc.context_id = ?1
              ORDER BY d.id",
            [context_id],
            |row| {
                Ok(ExportContextDictionaryEntry {
                    term: row.get(0)?,
                    dictionary_uuid: row.get(1)?,
                    corrections: corrections_by_key.remove(&(context_id, row.get(2)?)).unwrap_or_default(),
                })
            },
        )?;
        context.snippets = db::query_all(
            conn,
            "SELECT trigger, expansion, instructions, created_at
               FROM snippets s
               INNER JOIN snippet_contexts sc ON sc.snippet_id = s.id
              WHERE sc.context_id = ?1
              ORDER BY s.id",
            [context_id],
            |row| Ok(ExportSnippet { trigger: row.get(0)?, expansion: row.get(1)?, instructions: row.get(2)?, created_at: row.get(3)? }),
        )?;
        context.targets = db::query_all(
            conn,
            "SELECT executable, app_name, developer, platform FROM context_targets WHERE context_id = ?1 ORDER BY id",
            [context_id],
            |row| Ok(ExportContextTarget { executable: row.get(0)?, app_name: row.get(1)?, developer: row.get(2)?, platform: row.get(3)? }),
        )?;
        context.website_targets = db::query_all(
            conn,
            "SELECT domain FROM context_website_targets WHERE context_id = ?1 ORDER BY id",
            [context_id],
            |row| Ok(ExportContextWebsiteTarget { domain: row.get(0)? }),
        )?;
        context.sub_apps = export_sub_apps_conn(conn, Some(context_id))?;
    }

    Ok((dictionary, contexts.into_iter().map(|(_, context)| context).collect()))
}

fn export_sub_apps_conn(conn: &Connection, context_id: Option<i64>) -> AnyhowResult<Vec<ExportSubApp>> {
    db::query_all(
        conn,
        "SELECT executable, app_name, platform, label, icon, title_pattern, match_mode
           FROM context_sub_apps
          WHERE context_id IS ?1
          ORDER BY id",
        [context_id],
        |row| {
            Ok(ExportSubApp {
                executable: row.get(0)?,
                app_name: row.get(1)?,
                platform: row.get(2)?,
                label: row.get(3)?,
                icon: row.get(4)?,
                title_pattern: row.get(5)?,
                match_mode: row.get(6)?,
            })
        },
    )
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
            Err(error) if error.to_string().contains("UNIQUE constraint failed") => stats.dictionary_already_existed += 1,
            Err(error) => {
                log::warn!(
                    "import_data: dictionary insert error row={} chars={} error={error}",
                    index,
                    entry.term.chars().count()
                );
                stats.dictionary_skipped += 1;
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
            Err(error) if error.to_string().contains("UNIQUE constraint failed") => stats.snippets_already_existed += 1,
            Err(error) => {
                log::warn!(
                    "import_data: snippet insert error row={} trigger_chars={} expansion_chars={} error={error}",
                    index,
                    snippet.trigger.chars().count(),
                    snippet.expansion.chars().count()
                );
                stats.snippets_skipped += 1;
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

    let mut dictionary_id_for = |entry: &ExportDictionaryEntry, stats: &mut LibraryImportStats| -> AnyhowResult<Option<i64>> {
        let term = entry.term.trim();
        if let Some(id) = dictionary_ids.get(term) {
            return Ok(Some(*id));
        }
        let id = import_canonical_dictionary_conn(conn, entry, stats)?;
        if let Some(id) = id {
            dictionary_ids.insert(term.to_string(), id);
        }
        Ok(id)
    };
    let assign = |context_id: i64, dictionary_id: i64| {
        conn.execute(
            "INSERT OR IGNORE INTO dictionary_contexts (context_id, dictionary_id)
             VALUES (?1, ?2)",
            [context_id, dictionary_id],
        )
    };

    if payload.contexts.is_empty() {
        let everywhere_id = db::ensure_everywhere_context_conn(conn)?;
        for entry in &payload.dictionary {
            let Some(dictionary_id) = dictionary_id_for(entry, stats)? else {
                continue;
            };
            stats.dictionary_assignments_inserted += assign(everywhere_id, dictionary_id)?;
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
                        created_at: "",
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
            let Some(dictionary_id) = dictionary_id_for(&canonical, stats)? else {
                stats.dictionary_assignments_skipped += 1;
                continue;
            };
            stats.dictionary_assignments_inserted += assign(context_id, dictionary_id)?;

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
                        created_at: &correction.created_at,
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
            conn.execute(
                "INSERT INTO context_targets
                   (context_id, executable, app_name, developer, platform)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(executable) DO UPDATE SET
                   context_id = excluded.context_id,
                   app_name = excluded.app_name,
                   developer = excluded.developer,
                   platform = excluded.platform",
                params![context_id, resolved.executable, resolved.app_name, resolved.developer, resolved.platform],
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
            let existing = db::row_exists(
                conn,
                "SELECT 1 FROM snippets s
                   INNER JOIN snippet_contexts sc ON sc.snippet_id = s.id
                    WHERE s.trigger = ?1 AND sc.context_id = ?2",
                params![snippet.trigger.trim(), context_id],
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
    match context.uuid.as_deref() {
        Some(uuid) => format!("uuid:{uuid}"),
        None => format!("name:{}", context.name.trim().to_lowercase()),
    }
}

fn unused_uuid(conn: &Connection, table: &str, uuid: Option<&str>) -> String {
    uuid.filter(|uuid| {
        Uuid::parse_str(uuid).is_ok()
            && !db::row_exists(conn, &format!("SELECT 1 FROM {table} WHERE uuid = ?1"), [uuid]).unwrap_or(true)
    })
    .map(str::to_string)
    .unwrap_or_else(|| Uuid::new_v4().to_string())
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
    let source_uuid = source.uuid.as_deref();
    if let Some(uuid) = source_uuid {
        anyhow::ensure!(Uuid::parse_str(uuid).is_ok() || (source.is_everywhere && uuid == "everywhere-0000-0000-0000-000000000001"), "Invalid Context identity in backup");
    }
    if name.is_empty() {
        stats.contexts_skipped += 1;
        return Ok(None);
    }
    let resolve_pending = |id: i64| -> AnyhowResult<()> {
        let Some(uuid) = source_uuid else { return Ok(()) };
        let local: String = conn.query_row("SELECT uuid FROM contexts WHERE id=?1", [id], |r| r.get(0))?;
        db::resolve_pending_contexts(conn, uuid, id, &local)
    };
    let update = |id: i64, name: Option<&str>| {
        conn.execute(
            "UPDATE contexts SET name = COALESCE(?1, name), icon = ?2, tone = ?3,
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
                formatting_override == Some(true),
                formatting_override,
                source.pinned_at,
                id,
                source.paste_in_chunks,
                source.t3_skill_mentions_disabled,
                source.send_phrase_override.is_some(),
                source.send_phrase_override.flatten(),
            ],
        )
    };
    if source.is_everywhere {
        let id = db::ensure_everywhere_context_conn(conn)?;
        update(id, None)?;
        stats.contexts_already_existed += 1;
        resolve_pending(id)?;
        return Ok(Some(id));
    }

    let find = |sql: &str, value: &str| conn.query_row(sql, [value], |row| row.get::<_, i64>(0)).optional();
    let existing_by_uuid = match source_uuid {
        Some(uuid) => find("SELECT id FROM contexts WHERE uuid = ?1", uuid)?,
        None => None,
    };
    let existing_by_name = find("SELECT id FROM contexts WHERE name = ?1 COLLATE NOCASE", name)?;
    if let (Some(uuid), None) = (source_uuid, existing_by_uuid) {
        let alias: Option<(i64, Option<String>)> = conn.query_row("SELECT c.id,a.source_name FROM backup_context_aliases a JOIN contexts c ON c.uuid=a.local_uuid WHERE a.source_uuid=?1", [uuid], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
        if let Some((id, original_name)) = alias {
            if original_name.as_deref().is_none_or(|original| original.eq_ignore_ascii_case(name)) {
                resolve_pending(id)?;
                stats.contexts_already_existed += 1;
                return Ok(Some(id));
            }
        }
    }

    if existing_by_uuid.is_some() || existing_by_name.is_none() {
        conn.execute("DELETE FROM backup_context_aliases WHERE source_uuid=?1", [source_uuid])?;
    }

    if let Some(id) = existing_by_uuid.or(existing_by_name) {
        stats.contexts_already_existed += 1;
        if source_uuid.is_some() && existing_by_uuid.is_none() {
            conn.execute("INSERT INTO backup_context_aliases(source_uuid,local_uuid,source_name) SELECT ?1,uuid,?3 FROM contexts WHERE id=?2 ON CONFLICT(source_uuid) DO UPDATE SET local_uuid=excluded.local_uuid,source_name=excluded.source_name", params![source_uuid,id,name])?;
            stats.context_conflicts += 1;
        } else {
            let name_is_free = existing_by_name.is_none_or(|other| other == id);
            update(id, name_is_free.then_some(name))?;
        }
        resolve_pending(id)?;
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

    conn.execute(
        "INSERT INTO contexts
           (uuid, name, is_everywhere, icon, tone, cleanup_intensity, color,
            custom_instructions, contextual_formatting_disabled, contextual_formatting_override, pinned_at, paste_in_chunks, t3_skill_mentions_disabled, send_phrase_override)
         VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, COALESCE(?12, 0), ?13)",
        params![
            source_uuid.map(str::to_string).unwrap_or_else(|| Uuid::new_v4().to_string()),
            name,
            source.icon,
            source.tone,
            source.cleanup_intensity,
            source.color,
            source.custom_instructions,
            formatting_override == Some(true),
            formatting_override,
            source.pinned_at,
            source.paste_in_chunks,
            source.t3_skill_mentions_disabled,
            source.send_phrase_override.flatten(),
        ],
    )?;
    stats.contexts_inserted += 1;
    let id = conn.last_insert_rowid();
    resolve_pending(id)?;
    Ok(Some(id))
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

    match conn.execute(
        "INSERT INTO dictionary
           (uuid, term, mistake, auto_learned, correction_count, confidence_tier, created_at, replacement_confidence)
         VALUES (?1, ?2, NULL, ?3, ?4, ?5, CASE WHEN ?6 = '' THEN datetime('now') ELSE ?6 END, ?7)",
        params![
            unused_uuid(conn, "dictionary", source.uuid.as_deref()),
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

    let competing = db::row_exists(
        conn,
        "SELECT 1 FROM dictionary_corrections
          WHERE context_id = ?1 AND mistake = ?2 AND dictionary_id != ?3",
        params![context_id, mistake, dictionary_id],
    )?;
    if competing {
        stats.dictionary_corrections_skipped += 1;
        return Ok(());
    }

    let existing: Option<ExistingCorrection> = conn
        .query_row(
            "SELECT id, auto_learned, correction_count, confidence_tier, last_seen_at
               FROM dictionary_corrections
              WHERE context_id = ?1 AND dictionary_id = ?2 AND mistake = ?3",
            params![context_id, dictionary_id, mistake],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )
        .optional()?;

    if let Some((id, existing_auto, existing_count, existing_tier, existing_last_seen)) = existing {
        if existing_auto && !correction.auto_learned {
            conn.execute(
                "UPDATE dictionary_corrections
                    SET auto_learned = 0, correction_count = 0,
                        confidence_tier = 'manual', last_seen_at = NULL
                  WHERE id = ?1",
                params![id],
            )?;
        } else if existing_auto {
            let tier =
                if confidence_rank(correction.confidence_tier) > confidence_rank(&existing_tier) {
                    correction.confidence_tier
                } else {
                    &existing_tier
                };
            conn.execute(
                "UPDATE dictionary_corrections
                    SET correction_count = ?1, confidence_tier = ?2, last_seen_at = ?3
                  WHERE id = ?4",
                params![
                    existing_count.max(correction.correction_count.max(0)),
                    tier,
                    existing_last_seen.as_deref().max(correction.last_seen_at),
                    id,
                ],
            )?;
        }
        stats.dictionary_corrections_skipped += 1;
        return Ok(());
    }

    conn.execute(
        "INSERT INTO dictionary_corrections
           (uuid, context_id, dictionary_id, mistake, auto_learned,
            correction_count, confidence_tier, last_seen_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8,
                 CASE WHEN ?9 = '' THEN datetime('now') ELSE ?9 END)",
        params![
            unused_uuid(conn, "dictionary_corrections", correction.source_uuid),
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
            correction.created_at,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::db;

    #[test]
    fn paste_chunks_backup_round_trip_and_old_payload_default() {
        let source = db::open(":memory:").unwrap();
        db::insert_context_with_delivery(&source, "CLI chunks", None, None, None, None, false, true).unwrap();
        let context = exported_context(&source, "CLI chunks");
        assert!(context.paste_in_chunks);
        let target = db::open(":memory:").unwrap();
        let conn = target.lock().unwrap();
        for _ in 0..2 {
            let id = import_context_conn(&conn, &context, &mut LibraryImportStats::default()).unwrap().unwrap();
            assert!(conn.query_row("SELECT paste_in_chunks FROM contexts WHERE id = ?1", [id], |row| row.get::<_, bool>(0)).unwrap());
        }
        let mut old = serde_json::to_value(&context).unwrap();
        old.as_object_mut().unwrap().remove("paste_in_chunks");
        let old: ExportContext = serde_json::from_value(old).unwrap();
        assert!(!old.paste_in_chunks);
    }

    #[test]
    fn t3_context_backup_preserves_opt_out_and_legacy_imports() {
        let source = db::open(":memory:").unwrap();
        let context = add_context(&source, "T3 backup");
        db::update_context_t3_skill_mentions(&source, context.id, false).unwrap();
        let mut exported = exported_context(&source, "T3 backup");
        assert_eq!(exported.t3_skill_mentions_disabled, Some(true));
        let target = db::open(":memory:").unwrap();
        let conn = target.lock().unwrap();
        let mut stats = LibraryImportStats::default();
        let id = import_context_conn(&conn, &exported, &mut stats).unwrap().unwrap();
        exported.t3_skill_mentions_disabled = None;
        import_context_conn(&conn, &exported, &mut stats).unwrap();
        assert!(conn.query_row("SELECT t3_skill_mentions_disabled FROM contexts WHERE id=?1", [id], |r| r.get::<_, bool>(0)).unwrap());
        for private in [store::T3_CONNECTION, store::T3_DICTIONARY_OWNERSHIP, store::T3_CREDENTIAL_CLEANUP, store::KEY_T3_INTEGRATION, store::KEY_T3_INTEGRATION_ALTERNATE] {
            assert!(!exportable_setting_keys().any(|key| key == private), "{private}");
        }
    }

    fn add_context(db: &db::Db, name: &str) -> db::Context {
        db::insert_context_returning(db, name, None, None, None, None, false).unwrap()
    }

    fn exported_context(db: &db::Db, name: &str) -> ExportContext {
        let (_, contexts) = export_contextual_library(db).unwrap();
        contexts.into_iter().find(|context| context.name == name).unwrap()
    }

    fn library_payload(source: &db::Db) -> ExportPayload {
        let conn = source.lock().unwrap();
        let (dictionary, contexts) = export_contextual_library_conn(&conn).unwrap();
        ExportPayload {
            version: "2".into(), app_version: "test".into(), exported_at: "test".into(), stats: ExportStats::default(),
            activity: None, history: None, settings: serde_json::Value::Null,
            dictionary, snippets: vec![], contexts, sub_apps: export_sub_apps_conn(&conn, None).unwrap(),
        }
    }

    #[test]
    fn contextual_backup_round_trip_preserves_context_scoped_corrections() {
        let source = db::open(":memory:").unwrap();
        let development = add_context(&source, "Development");
        let writing = add_context(&source, "Writing");
        db::update_context_settings_with_override_and_delivery(&source, db::EVERYWHERE_CONTEXT_ID, None, None, None, None, Some(true), None).unwrap();
        db::update_context_settings_with_override_and_delivery(&source, development.id, None, None, None, None, Some(false), None).unwrap();
        db::patch_context_settings(&source, development.id, serde_json::from_value(serde_json::json!({"sendPhraseOverride": true})).unwrap()).unwrap();
        db::assign_context_target(&source, development.id, "code.exe").unwrap();
        db::assign_context_website(&source, writing.id, "mail.example.com").unwrap();
        let canonical = db::insert_dictionary_entry_returning(&source, "Groq", Some("grock"), Some(development.id)).unwrap();
        db::set_dictionary_context_assignment(&source, writing.id, canonical.id, true).unwrap();
        db::insert_dictionary_entry_auto_learned_for_context(&source, writing.id, "Groq", Some("rock"), "high").unwrap();
        db::insert_snippet_returning(&source, "sig", "signature", "", Some(development.id)).unwrap();

        let payload = library_payload(&source);
        assert_eq!(payload.contexts.len(), 3);
        for (name, mistake) in [("Development", "grock"), ("Writing", "rock")] {
            let context = payload.contexts.iter().find(|context| context.name == name).unwrap();
            assert!(context.dictionary.iter().flat_map(|entry| &entry.corrections).any(|correction| correction.mistake == mistake), "{name}");
        }

        let target = db::open(":memory:").unwrap();
        let import = || {
            let mut stats = LibraryImportStats::default();
            let mut conn = target.lock().unwrap();
            let tx = conn.transaction().unwrap();
            import_contextual_library_conn(&tx, &payload, &[app("Code", "code.exe")], &mut stats).unwrap();
            tx.commit().unwrap();
            stats
        };
        let first_stats = import();
        let contexts = db::query_contexts(&target).unwrap();
        let context = |name: &str| contexts.iter().find(|context| context.name == name).unwrap();
        let (development, writing) = (context("Development"), context("Writing"));
        let groq = |context_id: i64| db::query_dictionary_for_context(&target, context_id).unwrap().into_iter().find(|entry| entry.term == "Groq").unwrap();
        assert_eq!(db::query_context(&target, db::EVERYWHERE_CONTEXT_ID).unwrap().contextual_formatting_override, Some(true));
        assert_eq!(development.contextual_formatting_override, Some(false));
        assert_eq!(writing.contextual_formatting_override, None);
        assert_eq!(development.send_phrase_override, Some(true));
        assert_eq!(writing.send_phrase_override, None);
        assert_eq!(groq(development.id).mistake.as_deref(), Some("grock"));
        assert_eq!(groq(writing.id).mistake.as_deref(), Some("rock"));
        assert_eq!(first_stats.dictionary_corrections_inserted, 2);
        assert_eq!(db::query_context_targets(&target, Some(development.id)).unwrap().len(), 1);
        assert_eq!(db::query_context_website_targets(&target, Some(writing.id)).unwrap().len(), 1);

        let before = groq(writing.id).corrections.len();
        let second_stats = import();
        assert_eq!(before, groq(writing.id).corrections.len());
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
    fn import_resolves_targets_to_one_installed_local_app() {
        let chrome = [app("Google Chrome", "google-chrome"), app("Slack", "slack")];
        let code = [app("Visual Studio Code", "code-one"), app("Visual Studio Code", "code-two")];
        let word = [app("Microsoft Word", "winword.exe")];
        let excel = [app("Microsoft Excel", "com.microsoft.Excel")];
        let two_excels = [app("Excel", "com.microsoft.Excel"), app("Excel", "org.example.Excel")];
        let cases: [(&str, Option<&str>, &str, &[crate::system::apps::InstalledApp], &str, Option<&str>); 8] = [
            ("chrome.exe", Some("Google Chrome"), "windows", &chrome, "linux", Some("google-chrome")),
            ("winword.exe", Some("Microsoft Word"), "windows", &chrome, "linux", None),
            ("?::photoshop.app", None, "macos", &chrome, "linux", None),
            ("Code.exe", Some("Visual Studio Code"), "windows", &code, "macos", None),
            ("com.microsoft.Word", Some("Microsoft Word"), "macos", &word, "windows", Some("winword.exe")),
            ("EXCEL.EXE", None, "windows", &excel, "macos", Some("com.microsoft.excel")),
            ("EXCEL.EXE", None, "windows", &two_excels, "macos", None),
            ("Obsidian.exe", Some("Obsidian"), "windows", &[], "windows", None),
        ];
        for (executable, name, platform, installed, local, expected) in cases {
            let resolved = resolve_import_target(&target(executable, name, Some(platform)), installed, Some(local));
            assert_eq!(resolved.as_ref().map(|app| app.executable.as_str()), expected, "{executable} on {local}");
            if let Some(resolved) = resolved {
                assert_eq!(resolved.platform.as_deref(), Some(local), "{executable}");
                assert!(resolved.matched, "{executable}");
            }
        }
    }

    #[test]
    fn activity_follows_context_matched_by_name_on_import() {
        let source = db::open(":memory:").unwrap();
        let source_context = add_context(&source, "Work");
        db::insert_transcription_returning(&source, "synthetic words", "synthetic words", 2, 1000, "test", None, Some(source_context.id)).unwrap();
        let (_, contexts) = export_contextual_library(&source).unwrap();
        let activity = backup_stats::export_activity(&source).unwrap();
        let history = backup_history::export_history_conn(&source.lock().unwrap()).unwrap();
        let dest = db::open(":memory:").unwrap();
        let local_context = add_context(&dest, "Work");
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
    fn same_named_context_with_different_identity_keeps_local_settings() {
        let source = db::open(":memory:").unwrap();
        db::insert_context_returning(&source, "Work", None, Some("casual"), None, None, false).unwrap();
        let context = exported_context(&source, "Work");
        let dest = db::open(":memory:").unwrap();
        let local = db::insert_context_returning(&dest, "Work", None, Some("formal"), None, None, false).unwrap();
        let conn = dest.lock().unwrap();
        let mut stats = LibraryImportStats::default();
        assert_eq!(import_context_conn(&conn, &context, &mut stats).unwrap(), Some(local.id));
        let tone: String = conn.query_row("SELECT tone FROM contexts WHERE id = ?1", [local.id], |r| r.get(0)).unwrap();
        assert_eq!(tone, "formal");
        assert_eq!(stats.context_conflicts, 1);
    }

    #[test]
    fn import_does_not_move_an_existing_app_assignment() {
        let source = db::open(":memory:").unwrap();
        let incoming = add_context(&source, "Incoming");
        db::assign_context_target(&source, incoming.id, "code.exe").unwrap();
        let payload = library_payload(&source);
        let dest = db::open(":memory:").unwrap();
        let existing = add_context(&dest, "Existing");
        db::assign_context_target(&dest, existing.id, "code.exe").unwrap();
        let conn = dest.lock().unwrap();
        let mut stats = LibraryImportStats::default();
        import_contextual_library_conn(&conn, &payload, &[app("Code", "code.exe")], &mut stats).unwrap();
        let owner: i64 = conn.query_row("SELECT context_id FROM context_targets WHERE executable = 'code.exe'", [], |r| r.get(0)).unwrap();
        assert_eq!(owner, existing.id);
        assert_eq!(stats.app_targets_dropped, 1);
    }

    #[test]
    fn sub_apps_round_trip_and_unmatched_apps_are_left_out() {
        let source = db::open(":memory:").unwrap();
        let work = add_context(&source, "Work");
        for (executable, label, context_id) in [("discord", "Acme", Some(work.id)), ("photoshop.app", "Retouch", Some(work.id)), ("slack", "Loose", None)] {
            let sub_app = db::create_sub_app(&source, db::NewSubApp {
                executable, app_name: None, label, icon: Some("briefcase"), title_pattern: label,
                match_mode: db::TitleMatchMode::Contains,
            }).unwrap();
            if context_id.is_some() { db::assign_sub_app(&source, sub_app.id, context_id).unwrap(); }
        }
        source.lock().unwrap().execute("UPDATE context_sub_apps SET platform = 'macos' WHERE executable = 'photoshop.app'", []).unwrap();
        let payload = library_payload(&source);

        let target = db::open(":memory:").unwrap();
        let installed = [app("Discord", "discord"), app("Slack", "slack")];
        let mut stats = LibraryImportStats::default();
        import_contextual_library_conn(&target.lock().unwrap(), &payload, &installed, &mut stats).unwrap();
        let imported = db::query_sub_apps(&target).unwrap();
        let acme = imported.iter().find(|s| s.label == "Acme").unwrap();
        assert!(acme.context_id.is_some(), "assigned sub-app keeps its Context");
        assert_eq!(acme.icon.as_deref(), Some("briefcase"));
        let loose = imported.iter().find(|s| s.label == "Loose").unwrap();
        assert!(loose.context_id.is_none(), "unassigned sub-app returns to the list");
        assert_eq!((stats.sub_apps_dropped, stats.sub_apps_imported), (1, 2));
    }
}
