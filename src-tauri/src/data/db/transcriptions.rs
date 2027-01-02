use anyhow::Result;
use chrono::{Duration, Utc};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::*;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RecentEntry {
    pub id: i64,
    pub clean_text: String,
    pub words: i64,
    pub duration_ms: i64,
    pub app_name: Option<String>,
    pub website_domain: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Stats {
    pub total_words: i64,
    pub words_today: i64,
    pub avg_wpm: f64,
    pub day_streak: i64,
}

pub fn save_dictation_log(db: &Db, id: i64, log: &serde_json::Value) -> Result<()> {
    let conn = lock_conn(db)?;
    let mut log = log.clone();
    if let Some(stages) = log.get_mut("stages").and_then(|s| s.as_array_mut()) {
        for stage in stages {
            if stage["provider"] != "openrouter" { continue; }
            let (Some(model), Some(input), Some(output)) = (stage["model"].as_str(), stage["input_tokens"].as_u64(), stage["output_tokens"].as_u64()) else { continue; };
            let rate: Option<(f64, f64)> = conn.query_row("SELECT prompt_usd_per_token, completion_usd_per_token FROM openrouter_pricing WHERE model_id = ?1", [model], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
            if let Some((prompt, completion)) = rate {
                let cost = input as f64 * prompt + output as f64 * completion;
                if cost.is_finite() && cost >= 0.0 { stage["cost_usd"] = serde_json::json!(cost); }
            }
        }
    }
    conn.execute("INSERT OR REPLACE INTO dictation_logs (transcription_id, payload) SELECT id, ?2 FROM transcriptions WHERE id = ?1", params![id, serde_json::to_string(&log)?])?;
    Ok(())
}

pub fn get_dictation_log(db: &Db, id: i64) -> Result<Option<serde_json::Value>> {
    let conn = lock_conn(db)?;
    let payload: Option<String> = conn.query_row("SELECT payload FROM dictation_logs WHERE transcription_id = ?1", [id], |r| r.get(0)).optional()?;
    payload.map(|s| serde_json::from_str(&s).map_err(Into::into)).transpose()
}

/// Whether there are at least this many.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn has_dictations(db: &Db, count: u32) -> Result<bool> {
    let conn = lock_conn(db)?;
    Ok(conn.query_row("SELECT COUNT(*) >= ?1 FROM (SELECT 1 FROM transcriptions LIMIT ?1)", [count], |row| row.get(0))?)
}

pub fn transcription_uuid(db: &Db, id: i64) -> Result<Option<String>> {
    let conn = lock_conn(db)?;
    Ok(conn.query_row("SELECT uuid FROM transcriptions WHERE id = ?1", [id], |r| r.get(0)).optional()?)
}

pub fn delete_history_entry(db: &Db, id: i64) -> Result<()> {
    let mut conn = lock_conn(db)?;
    let tx = conn.transaction()?;
    let uuid: Option<String> = tx.query_row("SELECT uuid FROM transcriptions WHERE id=?1", [id], |r| r.get(0)).optional()?.flatten();
    if let Some(uuid) = &uuid { word_counts::note_user_delete(&tx, uuid)?; }
    tx.execute("DELETE FROM api_calls WHERE transcription_id = ?1", [id])?;
    tx.execute("DELETE FROM transcriptions WHERE id = ?1", [id])?;
    tx.commit()?;
    Ok(())
}

fn recent_entry_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RecentEntry> {
    Ok(RecentEntry {
        id: row.get(0)?,
        clean_text: row.get(1)?,
        words: row.get(2)?,
        duration_ms: row.get(3)?,
        app_name: row.get(4)?,
        created_at: row.get(5)?,
        website_domain: row.get(6)?,
    })
}

#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub fn insert_transcription_returning(
    db: &Db,
    raw: &str,
    clean: &str,
    words: i64,
    duration_ms: i64,
    api_used: &str,
    app_name: Option<&str>,
    context_id: Option<i64>,
) -> Result<RecentEntry> {
    insert_transcription_with_website(db, raw, clean, words, duration_ms, api_used, app_name, context_id, None)
}

#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub fn insert_transcription_with_website(
    db: &Db, raw: &str, clean: &str, words: i64, duration_ms: i64,
    api_used: &str, app_name: Option<&str>, context_id: Option<i64>, website_domain: Option<&str>,
) -> Result<RecentEntry> {
    insert_transcription_with_metrics(db, raw, clean, words, duration_ms, api_used, app_name, context_id, website_domain, None)
}

#[allow(clippy::too_many_arguments)]
pub fn insert_transcription_with_metrics(
    db: &Db, raw: &str, clean: &str, words: i64, duration_ms: i64,
    api_used: &str, app_name: Option<&str>, context_id: Option<i64>, website_domain: Option<&str>,
    metrics: Option<(i64, i64)>,
) -> Result<RecentEntry> {
    let _ = words;
    let words = compute_spoken_words(db, raw)?;
    let mut conn = lock_conn(db)?;
    let tx = conn.transaction()?;
    let entry = tx.query_row(
        "INSERT INTO transcriptions (raw_text, clean_text, words, spoken_words, duration_ms, api_used, app_name, context_id, website_domain, vocabulary_replacements, snippet_expansions) \
         VALUES (?1, ?2, ?3, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) \
         RETURNING id, clean_text, words, duration_ms, app_name, created_at, website_domain",
        params![raw, clean, words, duration_ms, api_used, app_name, context_id, website_domain, metrics.map(|m| m.0), metrics.map(|m| m.1)],
        recent_entry_from_row,
    )?;
    tx.execute(
        "INSERT INTO lifetime_stats (id, total_words) VALUES (1, ?1)
         ON CONFLICT(id) DO UPDATE SET total_words = total_words + ?1",
        params![words],
    )?;
    tx.commit()?;
    Ok(entry)
}

pub fn increment_lifetime_dictionary_fixes(db: &Db, count: i64) -> Result<()> {
    if count <= 0 {
        return Ok(());
    }
    let conn = lock_conn(db)?;
    conn.execute(
        "INSERT INTO lifetime_stats (id, dictionary_fixes) VALUES (1, ?1)
         ON CONFLICT(id) DO UPDATE SET dictionary_fixes = dictionary_fixes + ?1",
        params![count],
    )?;
    Ok(())
}

pub fn query_recent(db: &Db) -> Result<Vec<RecentEntry>> {
    query_all(
        &*lock_conn(db)?,
        "SELECT id, clean_text, words, duration_ms, app_name, created_at, website_domain \
         FROM transcriptions ORDER BY created_at DESC, id DESC",
        [],
        recent_entry_from_row,
    )
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn fts_searchable(search: &str) -> bool {
    search
        .split_whitespace()
        .all(|term| term.chars().count() >= 3)
}

pub(super) fn history_fts_available(conn: &rusqlite::Connection) -> bool {
    row_exists(
        conn,
        "SELECT 1
           FROM transcription_fts_meta
          WHERE name = 'history' AND populated = 1
            AND (SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'trigger' AND name IN (
                   'trg_transcriptions_fts_ins', 'trg_transcriptions_fts_del',
                   'trg_transcriptions_fts_upd')) = 3",
        [],
    )
    .unwrap_or(false)
}

/// History is ordered by when a dictation was spoken. Sync delivers old dictations after new
/// ones, so the order in which they were saved here means nothing.
///
/// Returns the place below which the next page starts. Once the dictation that ended the last
/// page is deleted, that is the one saved before it.
fn page_start(conn: &rusqlite::Connection, before_id: i64) -> Result<Option<(String, i64)>> {
    let found = conn
        .prepare_cached("SELECT created_at, id FROM transcriptions WHERE id <= ?1 ORDER BY id DESC LIMIT 1")?
        .query_row([before_id], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)))
        .optional()?;
    Ok(found.map(|(created_at, id)| (created_at, id + i64::from(id != before_id))))
}

pub fn query_recent_page(
    db: &Db,
    limit: usize,
    offset: usize,
    search: Option<&str>,
    app_name: Option<&str>,
) -> Result<Vec<RecentEntry>> {
    let conn = lock_conn(db)?;
    query_recent_page_conn(
        &conn,
        limit,
        None,
        Some(offset.min(i64::MAX as usize) as i64),
        search,
        app_name,
    )
}

pub fn query_recent_page_before(
    db: &Db,
    limit: usize,
    before_id: Option<i64>,
    search: Option<&str>,
    app_name: Option<&str>,
) -> Result<Vec<RecentEntry>> {
    let conn = lock_conn(db)?;
    query_recent_page_conn(&conn, limit, before_id, None, search, app_name)
}

fn query_recent_page_conn(
    conn: &rusqlite::Connection,
    limit: usize,
    before_id: Option<i64>,
    offset: Option<i64>,
    search: Option<&str>,
    app_name: Option<&str>,
) -> Result<Vec<RecentEntry>> {
    let limit = limit.clamp(1, 500) as i64;
    let search = search.map(str::trim).filter(|s| !s.is_empty());
    let app_name = app_name.map(str::trim).filter(|s| !s.is_empty());
    let before = match before_id {
        Some(before_id) => match page_start(conn, before_id)? {
            Some(place) => Some(place),
            None => return Ok(Vec::new()),
        },
        None => None,
    };
    let offset = offset.unwrap_or(0);
    if search.is_some_and(fts_searchable) && history_fts_available(conn) {
        if let Ok(rows) = query_history_page(conn, true, limit, offset, before.as_ref(), search, app_name) {
            return Ok(rows);
        }
    }
    query_history_page(conn, false, limit, offset, before.as_ref(), search, app_name)
}

fn query_history_page(
    conn: &rusqlite::Connection,
    use_fts: bool,
    limit: i64,
    offset: i64,
    before: Option<&(String, i64)>,
    search: Option<&str>,
    app_name: Option<&str>,
) -> Result<Vec<RecentEntry>> {
    let mut sql = String::from(
        "SELECT id, clean_text, words, duration_ms, app_name, created_at, website_domain
           FROM transcriptions WHERE 1 = 1",
    );
    let mut values = Vec::<rusqlite::types::Value>::new();
    if let Some(app_name) = app_name {
        sql.push_str(" AND app_name = ?");
        values.push(app_name.to_string().into());
    }
    if let Some((created_at, id)) = before {
        sql.push_str(" AND (created_at, id) < (?, ?)");
        values.push(created_at.clone().into());
        values.push((*id).into());
    }
    for term in search.unwrap_or_default().split_whitespace() {
        let like = escape_like(term);
        if use_fts {
            sql.push_str(
                " AND (id IN (SELECT rowid FROM transcriptions_fts WHERE transcriptions_fts MATCH ?)
                 OR lower(website_domain) LIKE '%' || lower(?) || '%' ESCAPE '\\')",
            );
            values.push(format!("\"{}\"", term.replace('"', "\"\"")).into());
            values.push(like.into());
        } else {
            sql.push_str(
                " AND (lower(clean_text) LIKE '%' || lower(?) || '%' ESCAPE '\\'
                 OR lower(raw_text) LIKE '%' || lower(?) || '%' ESCAPE '\\'
                 OR lower(app_name) LIKE '%' || lower(?) || '%' ESCAPE '\\'
                 OR lower(website_domain) LIKE '%' || lower(?) || '%' ESCAPE '\\')",
            );
            values.extend(std::iter::repeat_n(rusqlite::types::Value::from(like), 4));
        }
    }
    sql.push_str(" ORDER BY created_at DESC, id DESC LIMIT ? OFFSET ?");
    values.push(limit.into());
    values.push(offset.into());

    let mut stmt = conn.prepare_cached(&sql)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(values), recent_entry_from_row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn query_distinct_apps(db: &Db) -> Result<Vec<String>> {
    query_all(
        &*lock_conn(db)?,
        "SELECT DISTINCT app_name FROM transcriptions \
         WHERE app_name IS NOT NULL AND app_name != '' ORDER BY app_name",
        [],
        |r| r.get(0),
    )
}

/// How many recent dictations look for a pattern. Enough to see one, and a bound on the work.
const GROUP_SUGGESTION_SAMPLE: i64 = 200;

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct DictatedPlace {
    pub app_name: Option<String>,
    pub website_domain: Option<String>,
    pub dictations: i64,
}

#[derive(Debug, Serialize, Clone, PartialEq)]
pub struct GroupSuggestionUsage {
    /// A group exists, or one did before. Ids are never used twice, so a deleted one still counts.
    pub had_groups: bool,
    /// Where the last dictations on this device went, most used first.
    pub places: Vec<DictatedPlace>,
}

/// What Home needs to offer fitting context groups. Dictations that synced from another device are
/// left out, because that device's apps are not the ones used here.
pub fn query_group_suggestion_usage(db: &Db) -> Result<GroupSuggestionUsage> {
    let conn = lock_conn(db)?;
    let had_groups = had_groups_conn(&conn)?;
    if had_groups {
        return Ok(GroupSuggestionUsage { had_groups, places: Vec::new() });
    }
    let places = query_all(
        &conn,
        "SELECT NULLIF(app_name, ''), NULLIF(website_domain, ''), COUNT(*) AS dictations
           FROM (SELECT app_name, website_domain FROM transcriptions t
                  WHERE NOT EXISTS (SELECT 1 FROM sync_log l
                                     WHERE l.table_name IN ('transcriptions', 'held_transcriptions', 'held_hourly_transcriptions') AND l.row_uuid = t.uuid
                                       AND l.origin <> (SELECT uuid FROM sync_identity))
                  ORDER BY id DESC LIMIT ?1)
          GROUP BY 1, 2 ORDER BY dictations DESC, 1, 2",
        params![GROUP_SUGGESTION_SAMPLE],
        |r| Ok(DictatedPlace { app_name: r.get(0)?, website_domain: r.get(1)?, dictations: r.get(2)? }),
    )?;
    Ok(GroupSuggestionUsage { had_groups, places })
}

/// Dictations that produced text. Deleting one from history lowers this.
pub fn completed_dictations(db: &Db) -> Result<i64> {
    Ok(lock_conn(db)?.query_row(
        "SELECT COALESCE(SUM(total_transcriptions), 0) FROM transcription_daily_stats",
        [],
        |row| row.get(0),
    )?)
}

pub fn query_stats(db: &Db) -> Result<Stats> {
    let conn = lock_conn(db)?;

    let (total_words, avg_wpm): (i64, f64) = conn.query_row(
        "SELECT
           (SELECT total_words FROM all_time_counts),
           COALESCE((SELECT wpm_sum / NULLIF(wpm_count, 0)
                       FROM lifetime_stats WHERE id = 1), 0.0)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;

    let words_today: i64 = conn.query_row(
        "SELECT COALESCE(SUM(total_words), 0) FROM transcription_daily_stats WHERE day = date('now','localtime')",
        [],
        |r| r.get(0),
    )?;

    let day_streak: i64 = conn.query_row(
        "WITH consecutive AS (
           SELECT day AS d
           FROM transcription_daily_stats
           WHERE total_transcriptions > 0
           ORDER BY day DESC
         )
         SELECT COUNT(*) FROM (
           SELECT d,
                  ROW_NUMBER() OVER (ORDER BY d DESC) AS rn,
                  julianday(date('now','localtime')) - julianday(d) AS gap
           FROM consecutive
         )
         WHERE gap = rn - 1",
        [],
        |r| r.get(0),
    )?;

    Ok(Stats {
        total_words,
        words_today,
        avg_wpm,
        day_streak,
    })
}

fn retention_cutoff(max_age_days: i64) -> String {
    (Utc::now().naive_utc() - Duration::days(max_age_days.max(1)))
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

pub fn count_transcriptions_older_than(db: &Db, max_age_days: i64) -> Result<i64> {
    Ok(lock_conn(db)?.query_row(
        "SELECT COUNT(*) FROM transcriptions WHERE created_at < ?1",
        [retention_cutoff(max_age_days)],
        |r| r.get(0),
    )?)
}

#[cfg(test)]
pub fn prune_transcriptions_older_than(db: &Db, max_age_days: i64) -> Result<usize> {
    let mut conn = lock_conn(db)?;
    prune_transcriptions_conn(&mut conn, max_age_days)
}

pub fn prune_transcriptions_for_retention(
    db: &Db,
    settings: &crate::data::store::SettingsHandle,
    expected_days: i64,
) -> Result<usize> {
    let mut conn = lock_conn(db)?;
    settings
        .with_snapshot(|current| {
            let days = current
                .get(crate::data::store::HISTORY_RETENTION)
                .and_then(|v| v.as_str())
                .unwrap_or("30 days");
            if crate::data::store::history_retention_days(days) != Some(expected_days) {
                return Ok(0);
            }
            prune_transcriptions_conn(&mut conn, expected_days).map_err(|e| e.to_string())
        })
        .map_err(anyhow::Error::msg)
}

fn prune_transcriptions_conn(conn: &mut Connection, max_age_days: i64) -> Result<usize> {
    let tx = conn.transaction()?;
    tx.execute(
        "UPDATE stats_maintenance SET retention_prune = 1 WHERE rowid = 1",
        [],
    )?;
    let cutoff = retention_cutoff(max_age_days);
    // Whole daily buckets are removed to avoid reporting partial days as complete.
    tx.execute("DELETE FROM library_usage_daily WHERE day <= date(?1, 'localtime')", [&cutoff])?;
    tx.execute("UPDATE library_usage_coverage SET started_at = MAX(started_at, datetime(?1, 'localtime', 'start of day', '+1 day', 'utc')) WHERE id = 1", [&cutoff])?;
    tx.execute(
        "INSERT OR IGNORE INTO transcription_receipts(uuid, day, hour, context_uuid, words, spoken_words, duration_ms, counted)
         SELECT t.uuid, COALESCE(t.activity_day, date(t.created_at, 'localtime')), COALESCE(t.activity_hour, CAST(strftime('%H', t.created_at, 'localtime') AS INTEGER)),
                COALESCE(c.uuid, p.context_uuid), t.words, t.spoken_words, t.duration_ms, NOT EXISTS(SELECT 1 FROM backup_held_history h WHERE h.uuid = t.uuid) AND NOT EXISTS(SELECT 1 FROM backup_preupgrade_history h WHERE h.uuid = t.uuid)
           FROM transcriptions t LEFT JOIN contexts c ON c.id = t.context_id
           LEFT JOIN pending_transcription_contexts p ON p.transcription_uuid = t.uuid
          WHERE t.created_at < ?1",
        [&cutoff],
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO call_receipts(uuid, transcription_uuid, day, context_uuid, model, provider, task, audio_ms, input_chars, output_chars, counted)
         SELECT a.uuid, t.uuid, COALESCE(a.activity_day, date(a.created_at, 'localtime')), COALESCE(c.uuid, p.context_uuid), a.model, a.provider, a.task,
                a.audio_ms, a.input_chars, a.output_chars, NOT EXISTS(SELECT 1 FROM backup_held_calls h WHERE h.uuid = a.uuid) AND NOT EXISTS(SELECT 1 FROM backup_preupgrade_history h WHERE h.uuid = t.uuid)
           FROM api_calls a LEFT JOIN transcriptions t ON t.id = a.transcription_id
           LEFT JOIN contexts c ON c.id = t.context_id
           LEFT JOIN pending_transcription_contexts p ON p.transcription_uuid = t.uuid
          WHERE a.created_at < ?1 OR t.created_at < ?1 OR t.id IS NULL",
        [&cutoff],
    )?;
    tx.execute(
        "INSERT INTO transcription_hourly_stats (day, hour, context_id, total_words)
         SELECT COALESCE(activity_day, date(created_at, 'localtime')), COALESCE(activity_hour, CAST(strftime('%H', created_at, 'localtime') AS INTEGER)),
                COALESCE(context_id, 0), SUM(words)
           FROM transcriptions
          WHERE created_at < ?1 AND NOT EXISTS(SELECT 1 FROM backup_held_history h WHERE h.uuid = transcriptions.uuid) AND NOT EXISTS(SELECT 1 FROM backup_held_hourly_receipts h WHERE h.uuid = transcriptions.uuid)
          GROUP BY 1, 2, 3
         ON CONFLICT(day, hour, context_id) DO UPDATE SET total_words = total_words + excluded.total_words",
        [&cutoff],
    )?;
    tx.execute(
        "INSERT INTO provider_daily_stats (day, context_id, model, provider, task, calls, audio_ms, input_chars, output_chars)
         SELECT COALESCE(a.activity_day, date(a.created_at, 'localtime')), COALESCE(t.context_id, 0), a.model, a.provider, a.task,
                COUNT(*), COALESCE(SUM(a.audio_ms), 0), COALESCE(SUM(a.input_chars), 0), COALESCE(SUM(a.output_chars), 0)
           FROM api_calls a LEFT JOIN transcriptions t ON t.id = a.transcription_id
          WHERE (a.created_at < ?1 OR t.created_at < ?1 OR t.id IS NULL)
            AND NOT EXISTS(SELECT 1 FROM backup_held_calls h WHERE h.uuid = a.uuid)
          GROUP BY 1, 2, 3, 4, 5
         ON CONFLICT(day, context_id, model, provider, task) DO UPDATE SET
           calls = calls + excluded.calls, audio_ms = audio_ms + excluded.audio_ms,
           input_chars = input_chars + excluded.input_chars, output_chars = output_chars + excluded.output_chars",
        [&cutoff],
    )?;
    let changed = tx.execute(
        "DELETE FROM transcriptions WHERE created_at < ?1",
        params![cutoff],
    )?;
    tx.execute(
        "DELETE FROM api_calls
          WHERE created_at < ?1
             OR NOT EXISTS (SELECT 1 FROM transcriptions t WHERE t.id = api_calls.transcription_id)",
        params![cutoff],
    )?;
    tx.execute(
        "DELETE FROM pending_transcription_contexts
          WHERE transcription_uuid NOT IN (SELECT uuid FROM transcriptions)
            AND transcription_uuid NOT IN (SELECT uuid FROM transcription_receipts)
            AND transcription_uuid NOT IN (SELECT transcription_uuid FROM call_receipts WHERE transcription_uuid IS NOT NULL)",
        [],
    )?;
    tx.execute("DELETE FROM backup_held_history WHERE uuid NOT IN (SELECT uuid FROM transcriptions)", [])?;
    tx.execute("DELETE FROM backup_held_calls WHERE uuid NOT IN (SELECT uuid FROM api_calls)", [])?;
    tx.execute(
        "UPDATE stats_maintenance SET retention_prune = 0 WHERE rowid = 1",
        [],
    )?;
    tx.commit()?;
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::db::tests::{remove_db, temp_db_path};

    fn say(db: &Db, raw: &str, clean: &str, app: Option<&str>) -> i64 {
        insert_transcription_returning(db, raw, clean, 0, 1000, "test", app, None).expect("insert").id
    }

    fn ids(page: &[RecentEntry]) -> Vec<i64> {
        page.iter().map(|entry| entry.id).collect()
    }

    #[test]
    fn dictation_log_is_local_to_its_entry_and_deleted_with_it() {
        let db = open(":memory:").expect("db");
        let entry = insert_transcription_returning(&db, "synthetic", "synthetic", 1, 1000, "test", None, None).unwrap();
        assert!(get_dictation_log(&db, entry.id).unwrap().is_none());
        let log = serde_json::json!({"entry_id": entry.id, "stages": [{"stage": "transcription", "duration_ms": 25}]});
        save_dictation_log(&db, entry.id, &log).unwrap();
        assert_eq!(get_dictation_log(&db, entry.id).unwrap(), Some(log));
        delete_history_entry(&db, entry.id).unwrap();
        assert!(get_dictation_log(&db, entry.id).unwrap().is_none());
        assert!(query_recent_page(&db, 10, 0, None, None).unwrap().is_empty());
    }

    #[test]
    fn dictation_log_prices_only_known_openrouter_usage() {
        let db = open(":memory:").unwrap();
        let entry = insert_transcription_returning(&db, "synthetic", "synthetic", 1, 1000, "test", None, None).unwrap();
        {
            let conn = lock_conn(&db).unwrap();
            conn.execute("INSERT INTO openrouter_pricing (model_id, prompt_usd_per_token, completion_usd_per_token, fetched_at) VALUES ('test/model', 0.001, 0.002, 1)", []).unwrap();
        }
        let log = serde_json::json!({"entry_id":entry.id,"stages":[
            {"provider":"openrouter","model":"test/model","input_tokens":10,"output_tokens":5},
            {"provider":"other","model":"test/model","input_tokens":10,"output_tokens":5},
            {"provider":"openrouter","model":"test/model","input_tokens":10}
        ]});
        save_dictation_log(&db, entry.id, &log).unwrap();
        let saved = get_dictation_log(&db, entry.id).unwrap().unwrap();
        assert!((saved["stages"][0]["cost_usd"].as_f64().unwrap() - 0.02).abs() < 1e-12);
        assert!(saved["stages"][1].get("cost_usd").is_none());
        assert!(saved["stages"][2].get("cost_usd").is_none());
        assert!(saved.get("estimated_cost_usd").is_none());
    }

    #[test]
    fn stats_wpm_summary_tracks_edits_and_deletes() {
        let db = open(":memory:").expect("db");
        say(&db, "hello world", "hello world", None);
        assert_eq!(query_stats(&db).expect("initial stats").avg_wpm, 120.0);
        for (change, expected) in [
            ("UPDATE transcriptions SET duration_ms = 2000", 60.0),
            ("DELETE FROM transcriptions", 0.0),
        ] {
            lock_conn(&db).unwrap().execute(change, []).expect(change);
            assert_eq!(query_stats(&db).expect("stats").avg_wpm, expected, "{change}");
        }
    }

    #[test]
    fn words_today_comes_from_the_day_totals_not_the_saved_rows() {
        let db = open(":memory:").expect("db");
        let old = say(&db, "one two three", "", None);
        say(&db, "four five", "", None);
        let backdate = "UPDATE transcriptions SET created_at = datetime('now', '-3 days') WHERE id = ?1";
        lock_conn(&db).unwrap().execute(backdate, [old]).expect("backdate");
        let stats = query_stats(&db).expect("stats");
        assert_eq!((stats.words_today, stats.total_words), (2, 5));
    }

    #[test]
    fn recent_pages_by_offset_and_by_a_cursor_that_new_rows_do_not_move() {
        let db = open(":memory:").expect("db");
        for _ in 0..5 {
            say(&db, "raw", "clean", None);
        }
        assert_eq!(ids(&query_recent_page(&db, 2, 0, None, None).unwrap()), [5, 4]);
        assert_eq!(ids(&query_recent_page(&db, 2, 2, None, None).unwrap()), [3, 2]);

        assert_eq!(ids(&query_recent_page_before(&db, 2, None, None, None).unwrap()), [5, 4]);
        say(&db, "raw new", "clean new", None);
        assert_eq!(ids(&query_recent_page_before(&db, 2, Some(4), None, None).unwrap()), [3, 2]);
    }

    #[test]
    fn cursor_history_keeps_app_filtering_across_pages() {
        let db = open(":memory:").expect("db");
        for i in 0..6 {
            say(&db, "raw", "clean", Some(if i % 2 == 0 { "code.exe" } else { "notes.exe" }));
        }
        let code = Some("code.exe");
        assert_eq!(ids(&query_recent_page_before(&db, 2, None, None, code).unwrap()), [5, 3]);
        assert_eq!(ids(&query_recent_page_before(&db, 2, Some(3), None, code).unwrap()), [1]);
        assert_eq!(ids(&query_recent_page(&db, 1, 1, Some("raw"), code).unwrap()), [3]);
        assert_eq!(ids(&query_recent_page_before(&db, 1, Some(5), Some("raw"), code).unwrap()), [3]);
    }

    #[test]
    fn history_is_ordered_by_when_it_was_spoken() {
        let db = open(":memory:").expect("db");
        // As sync delivers it: the newest first, and two spoken in the same second.
        for (hour, app) in [(9, "a"), (8, "b"), (8, "a"), (7, "b"), (6, "a"), (10, "a")] {
            lock_conn(&db).unwrap().execute(
                "INSERT INTO transcriptions(raw_text, clean_text, words, app_name, created_at) VALUES ('spoken text', ?1, 1, ?2, ?3)",
                params![format!("at {hour}"), app, format!("2026-01-01 {hour:02}:00:00")],
            ).unwrap();
        }
        let pages = |search: Option<&str>, app: Option<&str>| {
            let mut seen = Vec::new();
            let mut before = None;
            loop {
                let page = query_recent_page_before(&db, 2, before, search, app).unwrap();
                let Some(last) = page.last() else { break seen };
                before = Some(last.id);
                seen.extend(page.into_iter().map(|entry| entry.id));
            }
        };
        assert_eq!(pages(None, None), [6, 1, 3, 2, 4, 5]);
        assert_eq!(pages(Some("spoken"), None), [6, 1, 3, 2, 4, 5]);
        assert_eq!(pages(Some("at"), Some("a")), [6, 1, 3, 5]);
        assert_eq!(query_recent_page(&db, 1, 0, None, None).unwrap()[0].clean_text, "at 10");

        // The page after a dictation that was deleted in the meantime starts next to it.
        delete_history_entry(&db, 4).unwrap();
        let rest: Vec<i64> = query_recent_page_before(&db, 9, Some(4), None, None).unwrap().iter().map(|entry| entry.id).collect();
        assert_eq!(rest, [3, 2, 5]);
    }

    #[test]
    fn history_cursor_plans_seek_and_app_filter_uses_app_index() {
        let db = open(":memory:").expect("db");
        let conn = lock_conn(&db).expect("lock");
        for (filter, index) in [
            ("", "idx_transcriptions_created_at"),
            ("app_name = 'code.exe' AND ", "idx_transcriptions_app_created_at"),
        ] {
            let plan: Vec<String> = query_all(
                &conn,
                &format!(
                    "EXPLAIN QUERY PLAN SELECT id FROM transcriptions WHERE {filter}(created_at, id) < (?1, ?2)
                     ORDER BY created_at DESC, id DESC LIMIT ?3"
                ),
                ["2026-01-01 10:00:00", "10", "10"],
                |row| row.get(3),
            )
            .expect("plan");
            assert!(plan.iter().any(|step| step.contains("SEARCH") && step.contains(index)), "{plan:?}");
            assert!(!plan.iter().any(|step| step.contains("TEMP B-TREE")), "{plan:?}");
        }
    }

    #[test]
    fn website_search_matches_history_in_both_search_paths() {
        let db = open(":memory:").unwrap();
        insert_transcription_with_website(&db, "public words", "public words", 2, 1000, "test", Some("browser"), None, Some("docs.example.test")).unwrap();
        insert_transcription_returning(&db, "other", "other", 1, 1000, "test", Some("browser"), None).unwrap();
        for term in ["example", "EX", "public example"] {
            let hits = query_recent_page(&db, 50, 0, Some(term), Some("browser")).unwrap();
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].website_domain.as_deref(), Some("docs.example.test"));
        }
        assert!(query_recent_page(&db, 50, 0, Some("example"), Some("other-app")).unwrap().is_empty());
        let conn = db.lock().unwrap();
        conn.execute("UPDATE transcription_fts_meta SET populated = 0 WHERE name = 'history'", []).unwrap();
        drop(conn);
        assert_eq!(query_recent_page(&db, 50, 0, Some("public example"), None).unwrap().len(), 1);
    }

    #[test]
    fn website_migration_keeps_old_history_without_inventing_domains() {
        let path = temp_db_path("website-migration");
        let db = open(&path).unwrap();
        insert_transcription_returning(&db, "old words", "old words", 2, 1000, "test", Some("browser"), None).unwrap();
        {
            let conn = db.lock().unwrap();
            conn.execute_batch("ALTER TABLE transcriptions DROP COLUMN website_domain; PRAGMA user_version = 34;").unwrap();
        }
        drop(db);
        let migrated = open(&path).unwrap();
        let rows = query_recent(&migrated).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].clean_text, "old words");
        assert_eq!(rows[0].website_domain, None);
        drop(migrated);
        remove_db(&path);
    }

    #[test]
    fn history_search_matches_every_term_the_same_way_with_and_without_the_index() {
        let db = open(":memory:").expect("db");
        for (raw, clean, app) in [
            ("raw apple pie", "Send the quarterly report", Some("outlook.exe")),
            ("raw banana", "Send a follow-up to Dan", None),
            ("raw raisin", "Refactor the report module", Some("code.exe")),
            ("raw 100%", "Clean 100% Sure", Some("outlook.exe")),
            ("raw 1000", "One thousand", None),
        ] {
            say(&db, raw, clean, app);
        }
        let outlook = Some("outlook.exe");
        let cases: [(&str, Option<&str>, &[i64]); 17] = [
            ("", None, &[5, 4, 3, 2, 1]),
            ("BANANA", None, &[2]),
            ("uarter", None, &[1]),
            ("kiwi", None, &[]),
            ("send report", None, &[1]),
            ("REPORT send", None, &[1]),
            ("  send   report ", None, &[1]),
            ("send zzz", None, &[]),
            ("report code", None, &[3]),
            ("LOOK", None, &[4, 1]),
            ("100", None, &[5, 4]),
            ("100%", None, &[4]),
            ("w_a", None, &[]),
            ("", outlook, &[4, 1]),
            ("clean", outlook, &[4]),
            ("clean", Some("code.exe"), &[]),
            ("", Some("slack.exe"), &[]),
        ];
        let conn = lock_conn(&db).unwrap();
        assert!(history_fts_available(&conn));
        for (search, app, expected) in cases {
            for use_fts in [true, false] {
                let page = query_history_page(&conn, use_fts, 50, 0, None, Some(search), app).unwrap();
                assert_eq!(ids(&page), expected, "{search:?} in {app:?}, index {use_fts}");
            }
        }
    }

    #[test]
    fn query_distinct_apps_returns_non_empty_unique_names() {
        let db = open(":memory:").expect("db");
        for app in [Some("outlook.exe"), Some("outlook.exe"), Some("code.exe"), Some(""), None] {
            say(&db, "raw", "clean", app);
        }
        assert_eq!(query_distinct_apps(&db).expect("distinct apps"), ["code.exe", "outlook.exe"]);
    }

    fn place(app: Option<&str>, site: Option<&str>, dictations: i64) -> DictatedPlace {
        DictatedPlace { app_name: app.map(Into::into), website_domain: site.map(Into::into), dictations }
    }

    #[test]
    fn group_suggestion_usage_counts_places_dictated_into_on_this_device() {
        let db = open(":memory:").expect("db");
        for (app, site) in [(Some("chrome"), Some("mail.example.test")), (Some("chrome"), Some("mail.example.test")), (Some("code"), None), (Some("chrome"), None), (None, None)] {
            insert_transcription_with_website(&db, "synthetic", "synthetic", 1, 1000, "test", app, None, site).unwrap();
        }
        let tables = ["transcriptions", "held_transcriptions", "held_hourly_transcriptions"];
        let synced = tables.map(|table| (table, insert_transcription_returning(&db, "synthetic", "synthetic", 1, 1000, "test", Some("com.example.phone"), None).unwrap().id));
        {
            let conn = db.lock().unwrap();
            conn.execute("DELETE FROM sync_identity", []).unwrap();
            conn.execute("INSERT INTO sync_identity(uuid) VALUES ('this-device')", []).unwrap();
            conn.execute("UPDATE sync_log SET origin = 'this-device'", []).unwrap();
            for (table, id) in synced {
                conn.execute(
                    "INSERT INTO sync_log(table_name,row_uuid,op,ts_ms,origin,origin_seq) SELECT ?1,uuid,'upsert',1,'other-device',?2 FROM transcriptions WHERE id=?2",
                    params![table, id],
                ).unwrap();
            }
        }
        let usage = query_group_suggestion_usage(&db).unwrap();
        assert!(!usage.had_groups);
        assert_eq!(usage.places, vec![
            place(Some("chrome"), Some("mail.example.test"), 2),
            place(None, None, 1),
            place(Some("chrome"), None, 1),
            place(Some("code"), None, 1),
        ]);
    }

    #[test]
    fn group_suggestion_usage_remembers_a_deleted_group() {
        let db = open(":memory:").expect("db");
        insert_transcription_returning(&db, "synthetic", "synthetic", 1, 1000, "test", Some("code"), None).unwrap();
        assert!(!query_group_suggestion_usage(&db).unwrap().had_groups);
        db.lock().unwrap().execute("INSERT INTO contexts(name) VALUES ('Synthetic')", []).unwrap();
        assert!(query_group_suggestion_usage(&db).unwrap().had_groups);
        db.lock().unwrap().execute("DELETE FROM contexts WHERE name = 'Synthetic'", []).unwrap();
        let usage = query_group_suggestion_usage(&db).unwrap();
        assert!(usage.had_groups && usage.places.is_empty());
    }
}
