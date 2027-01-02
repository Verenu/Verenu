use std::collections::HashMap;

use anyhow::Result;
use chrono::{Duration, Local, NaiveDate, Utc};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};

use super::*;

mod detail;
pub use detail::*;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Insights {
    pub context_id: Option<i64>,
    pub range_days: i64,
    pub generated_at: String,
    pub totals: InsightsTotals,
    pub streak: InsightsStreak,
    pub daily: Vec<InsightsDay>,
    pub streak_daily: Vec<InsightsDay>,
    pub history_started_on: Option<String>,
    pub hourly: Vec<i64>,
    pub providers: Vec<InsightsProviderUsage>,
    pub cleanup: InsightsCleanup,
    pub words: InsightsWords,
    /// Words per context group in the range. Empty when the request is scoped to one context.
    #[serde(default)]
    pub contexts: Vec<InsightsContextUsage>,
    #[serde(flatten)]
    pub detail: InsightsDetail,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InsightsContextUsage {
    pub context_id: i64,
    pub words: i64,
    pub transcriptions: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InsightsTotals {
    pub total_words: i64,
    pub total_transcriptions: i64,
    pub total_speaking_ms: i64,
    pub avg_words_per_transcription: i64,
    pub avg_wpm: f64,
    pub best_wpm: i64,
    pub words_in_range: i64,
    pub words_prev_range: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InsightsStreak {
    pub current_days: i64,
    pub longest_days: i64,
    pub longest_started_on: Option<String>,
    pub longest_ended_on: Option<String>,
    pub longest_words: i64,
    pub active_days: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InsightsDay {
    pub day: String,
    pub words: i64,
    pub transcriptions: i64,
    pub speaking_ms: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InsightsProviderUsage {
    pub model: String,
    pub provider: String,
    pub task: String,
    pub calls: i64,
    pub audio_ms: i64,
    pub input_chars: i64,
    pub output_chars: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InsightsCleanup {
    pub raw_words: i64,
    pub clean_words: i64,
    pub edits_applied: i64,
    pub dictionary_fixes: i64,
    pub auto_learned_terms: i64,
    pub vocabulary_replacements: i64,
    pub snippet_expansions: i64,
    pub activity_incomplete: bool,
    pub activity_tracked_dictations: i64,
    /// Dictations in the range whose text is still saved. `raw_words`, `clean_words`,
    /// and `edits_applied` cover only these; compare with `total_transcriptions`.
    #[serde(default)]
    pub text_dictations: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InsightsWords {
    pub top: Vec<InsightsWordCount>,
    pub unique_words: i64,
    pub longest_word: Option<String>,
    pub avg_word_length: f64,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct InsightsWordCount {
    pub word: String,
    pub count: i64,
}

#[derive(Debug, Clone)]
pub struct ApiCall {
    pub transcription_id: i64,
    pub model: String,
    pub provider: String,
    pub task: String,
    pub audio_ms: i64,
    pub input_chars: i64,
    pub output_chars: i64,
    pub created_at: String,
}

const TOP_WORDS_LIMIT: usize = 12;
const MIN_WORD_CHARS: usize = 3;
#[derive(Debug, Clone)]
struct DateRange {
    start_day: NaiveDate,
    end_day: NaiveDate,
}

const STOPWORDS: &[&str] = &[
    "a", "about", "after", "all", "also", "am", "an", "and", "any", "are", "as", "at", "be",
    "because", "been", "before", "being", "but", "by", "could", "did", "do", "does", "for", "from",
    "had", "has", "have", "he", "her", "hers", "him", "his", "how", "i", "if", "in", "into", "is",
    "it", "its", "me", "more", "most", "my", "no", "not", "of", "off", "on", "or", "our", "ours",
    "out", "over", "own", "said", "she", "so", "some", "than", "that", "the", "their", "them",
    "then", "there", "these", "they", "this", "those", "through", "to", "too", "under", "up", "us",
    "was", "we", "were", "what", "when", "where", "which", "while", "who", "whom", "why", "will",
    "with", "would", "you", "your", "yours",
];

fn is_stopword(word: &str) -> bool {
    STOPWORDS.binary_search(&word).is_ok()
}

pub fn query_insights(db: &Db, days: i64, context_id: Option<i64>) -> Result<Insights> {
    let conn = lock_conn(db)?;
    let history_started_on = history_started_on_conn(&conn, context_id)?;
    let range = range_bounds(days, history_started_on.as_deref())?;
    let previous = previous_range(days);
    let totals = query_totals(&conn, &range, previous.as_ref(), context_id)?;
    let lifetime_range = range_bounds(0, history_started_on.as_deref())?;
    let aggregate_range = DateRange {
        start_day: range.start_day.min(lifetime_range.start_day),
        end_day: range.end_day,
    };
    let aggregate_daily = query_daily(&conn, &aggregate_range, context_id)?;
    let daily = slice_daily(&aggregate_daily, aggregate_range.start_day, &range);
    let lifetime_streak_daily =
        slice_daily(&aggregate_daily, aggregate_range.start_day, &lifetime_range);
    let streak_daily = compact_streak_daily(&lifetime_streak_daily);
    let hourly = query_hourly(&conn, &range, context_id)?;
    let providers = query_providers(&conn, &range, context_id)?;
    let (dictionary_fixes, auto_learned_terms) = query_cleanup_lifetime(&conn, context_id)?;
    let activity = query_cleanup_activity(&conn, &range, context_id)?;
    let contexts = if context_id.is_none() {
        query_context_usage(&conn, &range)?
    } else {
        Vec::new()
    };
    let text_dictations = query_text_dictations(&conn, &range, context_id)?;
    drop(conn);

    let (words, raw_words, clean_words, changed_words) = query_text_metrics(db, &range, context_id)?;
    let cleanup = InsightsCleanup {
        raw_words,
        clean_words,
        edits_applied: changed_words,
        dictionary_fixes,
        auto_learned_terms,
        vocabulary_replacements: activity.0,
        snippet_expansions: activity.1,
        activity_incomplete: activity.2 || totals.total_transcriptions > activity.4,
        activity_tracked_dictations: activity.3,
        text_dictations,
    };
    let streak = compute_streak(&lifetime_streak_daily);
    let detail = query_detail(db, &range, previous.as_ref(), context_id, &lifetime_streak_daily)?;

    Ok(Insights {
        context_id,
        range_days: days,
        generated_at: Utc::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        totals,
        streak,
        daily,
        streak_daily,
        history_started_on,
        hourly,
        providers,
        cleanup,
        words,
        contexts,
        detail,
    })
}

/// Counts saved dictations that the daily totals also count, so the two compare directly.
/// Rows held from a backup restore are excluded from the totals and so are excluded here.
fn query_text_dictations(conn: &Connection, range: &DateRange, context_id: Option<i64>) -> Result<i64> {
    conn.query_row(
        "SELECT COUNT(*) FROM transcriptions
         WHERE (activity_day BETWEEN ?1 AND ?2
           OR (activity_day IS NULL AND date(created_at, 'localtime') BETWEEN ?1 AND ?2))
           AND (?3 IS NULL OR context_id = ?3)
           AND NOT EXISTS (SELECT 1 FROM backup_held_history h WHERE h.uuid = transcriptions.uuid)",
        params![range.start_day.to_string(), range.end_day.to_string(), context_id],
        |r| r.get(0),
    )
    .map_err(Into::into)
}

fn query_context_usage(conn: &Connection, range: &DateRange) -> Result<Vec<InsightsContextUsage>> {
    query_all(
        conn,
        "SELECT c.id, SUM(s.total_words), SUM(s.total_transcriptions)
           FROM transcription_context_daily_stats s
           JOIN contexts c ON c.uuid = s.context_uuid
          WHERE s.day >= ?1 AND s.day <= ?2
          GROUP BY c.id
         HAVING SUM(s.total_words) > 0 OR SUM(s.total_transcriptions) > 0
          ORDER BY SUM(s.total_words) DESC, c.id ASC",
        params![range.start_day.to_string(), range.end_day.to_string()],
        |r| {
            Ok(InsightsContextUsage {
                context_id: r.get(0)?,
                words: r.get(1)?,
                transcriptions: r.get(2)?,
            })
        },
    )
}

pub fn insert_api_calls(db: &Db, calls: &[ApiCall]) -> Result<()> {
    if calls.is_empty() {
        return Ok(());
    }
    let mut conn = lock_conn(db)?;
    let tx = conn.transaction()?;
    {
        let mut stmt = tx.prepare(
            "INSERT INTO api_calls \
             (transcription_id, model, provider, task, audio_ms, input_chars, output_chars, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        )?;
        for call in calls {
            stmt.execute(params![
                call.transcription_id,
                call.model,
                call.provider,
                call.task,
                call.audio_ms,
                call.input_chars,
                call.output_chars,
                call.created_at,
            ])?;
        }
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn build_api_calls(
    transcription_id: i64,
    created_at: &str,
    api_used: &str,
    duration_ms: i64,
    raw: &str,
    clean: &str,
) -> Vec<ApiCall> {
    let (transcription_models, cleanup_models) = parse_api_usage(api_used);
    let call = |(provider, model), task: &str, audio_ms, input_chars, output_chars| ApiCall {
        transcription_id,
        model,
        provider,
        task: task.to_string(),
        audio_ms,
        input_chars,
        output_chars,
        created_at: created_at.to_string(),
    };
    let input_chars = raw.chars().count() as i64;
    let output_chars = clean.chars().count() as i64;
    transcription_models
        .into_iter()
        .map(|used| call(used, "transcription", duration_ms, 0, 0))
        .chain(
            cleanup_models
                .into_iter()
                .map(|used| call(used, "cleanup", 0, input_chars, output_chars)),
        )
        .collect()
}

type UsedModel = (String, String);

fn parse_api_usage(api_used: &str) -> (Vec<UsedModel>, Option<UsedModel>) {
    let used_model = |segment: &str, suffix: &str| -> Option<UsedModel> {
        let (provider, model) = segment.split_once('/')?;
        let model = model.strip_suffix(suffix).unwrap_or(model);
        (!provider.is_empty() && !model.is_empty())
            .then(|| (provider.to_string(), model.to_string()))
    };
    let (transcription, cleanup) = match api_used.split_once(";cleanup=") {
        Some((before, after)) => (before, used_model(after, "")),
        None => (api_used, None),
    };
    let transcription = match transcription.strip_prefix("primary=") {
        Some(models) => models
            .split(';')
            .map(|segment| segment.strip_prefix("secondary=").unwrap_or(segment))
            .filter_map(|segment| used_model(segment, "/transcription"))
            .collect(),
        None => used_model(transcription, "/transcription").into_iter().collect(),
    };
    (transcription, cleanup)
}

fn history_started_on_conn(conn: &Connection, context_id: Option<i64>) -> Result<Option<String>> {
    let sql = if context_id.is_some() {
        "SELECT MIN(day) FROM transcription_context_daily_stats
         WHERE context_uuid = (SELECT uuid FROM contexts WHERE id = ?1)"
    } else {
        "SELECT MIN(day) FROM transcription_daily_stats WHERE ?1 IS NULL"
    };
    conn.prepare_cached(sql)?
        .query_row(params![context_id], |row| row.get(0))
        .map_err(Into::into)
}

fn range_bounds(days: i64, history_started_on: Option<&str>) -> Result<DateRange> {
    let today = Local::now().date_naive();
    let start_day = if days > 0 {
        today - Duration::days((days - 1).max(0))
    } else {
        history_started_on
            .map(|day| NaiveDate::parse_from_str(day, "%Y-%m-%d"))
            .transpose()?
            .unwrap_or(today)
    };
    Ok(DateRange { start_day, end_day: today })
}

fn previous_range(days: i64) -> Option<DateRange> {
    if days <= 0 {
        return None;
    }
    let today = Local::now().date_naive();
    let end_day = today - Duration::days(days);
    Some(DateRange { start_day: end_day - Duration::days(days - 1), end_day })
}

fn query_totals(
    conn: &Connection,
    range: &DateRange,
    previous: Option<&DateRange>,
    context_id: Option<i64>,
) -> Result<InsightsTotals> {
    let source = if context_id.is_none() {
        "transcription_daily_stats WHERE ?5 IS NULL"
    } else {
        "transcription_context_daily_stats WHERE context_uuid = (SELECT uuid FROM contexts WHERE id = ?5)"
    };
    let sql = format!("SELECT
       COALESCE(SUM(CASE WHEN day >= ?1 AND day <= ?2 THEN total_transcriptions ELSE 0 END), 0),
       COALESCE(SUM(CASE WHEN day >= ?1 AND day <= ?2 THEN total_words ELSE 0 END), 0),
       COALESCE(SUM(CASE WHEN day >= ?1 AND day <= ?2 THEN speaking_ms ELSE 0 END), 0),
       COALESCE(SUM(CASE WHEN day >= ?1 AND day <= ?2 THEN wpm_sum ELSE 0 END), 0),
       COALESCE(SUM(CASE WHEN day >= ?1 AND day <= ?2 THEN wpm_count ELSE 0 END), 0),
       COALESCE(MAX(CASE WHEN day >= ?1 AND day <= ?2 THEN best_wpm ELSE 0 END), 0),
       COALESCE(SUM(CASE WHEN ?3 IS NOT NULL AND day >= ?3 AND day <= ?4 THEN total_words ELSE 0 END), 0)
     FROM {source}");
    let (
        total_transcriptions,
        words_in_range,
        total_speaking_ms,
        wpm_sum,
        wpm_count,
        best_wpm,
        words_prev_range,
    ): (i64, i64, i64, f64, i64, f64, i64) = conn.query_row(
        &sql,
        params![
            range.start_day.to_string(),
            range.end_day.to_string(),
            previous.map(|r| r.start_day.to_string()),
            previous.map(|r| r.end_day.to_string()),
            context_id
        ],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        },
    )?;
    let total_words: i64 = if context_id.is_none() {
        super::word_counts::all_time_words(conn)?
    } else {
        conn.query_row(
            "SELECT COALESCE(SUM(total_words), 0) FROM transcription_context_daily_stats
              WHERE context_uuid = (SELECT uuid FROM contexts WHERE id = ?1)",
            params![context_id], |r| r.get(0),
        )?
    };
    Ok(InsightsTotals {
        total_words,
        total_transcriptions,
        total_speaking_ms,
        avg_words_per_transcription: if total_transcriptions > 0 {
            (words_in_range as f64 / total_transcriptions as f64).round() as i64
        } else {
            0
        },
        avg_wpm: if wpm_count > 0 {
            wpm_sum / wpm_count as f64
        } else {
            0.0
        },
        best_wpm: best_wpm as i64,
        words_in_range,
        words_prev_range,
    })
}

fn query_daily(
    conn: &Connection,
    range: &DateRange,
    context_id: Option<i64>,
) -> Result<Vec<InsightsDay>> {
    let sql = if context_id.is_none() {
        "SELECT day, total_words, total_transcriptions, speaking_ms
           FROM transcription_daily_stats
          WHERE day >= ?1 AND day <= ?2 AND ?3 IS NULL"
    } else {
        "SELECT day, total_words, total_transcriptions, speaking_ms
           FROM transcription_context_daily_stats
          WHERE day >= ?1 AND day <= ?2
            AND context_uuid = (SELECT uuid FROM contexts WHERE id = ?3)"
    };
    let days = query_all(
        conn,
        sql,
        params![range.start_day.to_string(), range.end_day.to_string(), context_id],
        |r| {
            Ok(InsightsDay {
                day: r.get(0)?,
                words: r.get(1)?,
                transcriptions: r.get(2)?,
                speaking_ms: r.get(3)?,
            })
        },
    )?;
    Ok(fill_days(&days, range))
}

fn fill_days(days: &[InsightsDay], range: &DateRange) -> Vec<InsightsDay> {
    let by_day: HashMap<&str, &InsightsDay> =
        days.iter().map(|day| (day.day.as_str(), day)).collect();
    range
        .start_day
        .iter_days()
        .take_while(|day| *day <= range.end_day)
        .map(|day| {
            let day = day.to_string();
            match by_day.get(day.as_str()) {
                Some(found) => InsightsDay::clone(found),
                None => InsightsDay { day, words: 0, transcriptions: 0, speaking_ms: 0 },
            }
        })
        .collect()
}

fn slice_daily(full: &[InsightsDay], full_start: NaiveDate, range: &DateRange) -> Vec<InsightsDay> {
    let start = (range.start_day - full_start).num_days().max(0) as usize;
    let len = (range.end_day - range.start_day).num_days().max(0) as usize + 1;
    full.iter().skip(start).take(len).cloned().collect()
}

fn compact_streak_daily(lifetime_daily: &[InsightsDay]) -> Vec<InsightsDay> {
    let end_day = Local::now().date_naive();
    fill_days(lifetime_daily, &DateRange { start_day: end_day - Duration::days(364), end_day })
}

fn query_hourly(conn: &Connection, range: &DateRange, context_id: Option<i64>) -> Result<Vec<i64>> {
    let mut hourly = vec![0i64; 24];
    for sql in [
        "SELECT COALESCE(activity_hour, CAST(strftime('%H', created_at, 'localtime') AS INTEGER)), SUM(words)
         FROM transcriptions
         WHERE COALESCE(activity_day, date(created_at, 'localtime')) >= ?1 AND COALESCE(activity_day, date(created_at, 'localtime')) <= ?2
           AND NOT EXISTS(SELECT 1 FROM backup_held_history h WHERE h.uuid = transcriptions.uuid)
           AND NOT EXISTS(SELECT 1 FROM backup_held_hourly_receipts h WHERE h.uuid = transcriptions.uuid)
           AND (?3 IS NULL OR context_id = ?3)
         GROUP BY 1",
        "SELECT hour, SUM(total_words)
           FROM transcription_hourly_stats
          WHERE day >= ?1 AND day <= ?2
            AND (?3 IS NULL OR context_id = COALESCE(?3, 0))
          GROUP BY hour",
    ] {
        let rows = query_all(
            conn,
            sql,
            params![range.start_day.to_string(), range.end_day.to_string(), context_id],
            |r| Ok((r.get::<_, u32>(0)? as usize, r.get::<_, i64>(1)?)),
        )?;
        for (hour, words) in rows {
            if let Some(slot) = hourly.get_mut(hour) {
                *slot += words;
            }
        }
    }
    Ok(hourly)
}

fn query_providers(
    conn: &Connection,
    range: &DateRange,
    context_id: Option<i64>,
) -> Result<Vec<InsightsProviderUsage>> {
    let mut by_key: HashMap<(String, String, String), InsightsProviderUsage> = HashMap::new();
    for sql in [
        "SELECT a.model, a.provider, a.task, COUNT(*),
                COALESCE(SUM(a.audio_ms), 0),
                COALESCE(SUM(a.input_chars), 0),
                COALESCE(SUM(a.output_chars), 0)
         FROM api_calls a
         LEFT JOIN transcriptions t ON t.id = a.transcription_id
         WHERE COALESCE(a.activity_day, date(a.created_at, 'localtime')) >= ?1 AND COALESCE(a.activity_day, date(a.created_at, 'localtime')) <= ?2
           AND NOT EXISTS(SELECT 1 FROM backup_held_calls h WHERE h.uuid = a.uuid)
           AND (?3 IS NULL OR t.context_id = ?3)
         GROUP BY a.model, a.provider, a.task",
        "SELECT model, provider, task, SUM(calls), SUM(audio_ms), SUM(input_chars), SUM(output_chars)
           FROM provider_daily_stats
          WHERE day >= ?1 AND day <= ?2
            AND (?3 IS NULL OR context_id = COALESCE(?3, 0))
          GROUP BY model, provider, task",
    ] {
        let rows = query_all(
            conn,
            sql,
            params![range.start_day.to_string(), range.end_day.to_string(), context_id],
            |r| {
                Ok(InsightsProviderUsage {
                    model: r.get(0)?,
                    provider: r.get(1)?,
                    task: r.get(2)?,
                    calls: r.get(3)?,
                    audio_ms: r.get(4)?,
                    input_chars: r.get(5)?,
                    output_chars: r.get(6)?,
                })
            },
        )?;
        for value in rows {
            by_key
                .entry((value.model.clone(), value.provider.clone(), value.task.clone()))
                .and_modify(|entry| {
                    entry.calls += value.calls;
                    entry.audio_ms += value.audio_ms;
                    entry.input_chars += value.input_chars;
                    entry.output_chars += value.output_chars;
                })
                .or_insert(value);
        }
    }
    let mut usage: Vec<_> = by_key.into_values().collect();
    usage.sort_by(|a, b| b.calls.cmp(&a.calls).then_with(|| a.model.cmp(&b.model)));
    Ok(usage)
}

fn query_cleanup_lifetime(conn: &Connection, context_id: Option<i64>) -> Result<(i64, i64)> {
    let dictionary_fixes = if context_id.is_none() {
        "SELECT dictionary_fixes FROM all_time_counts"
    } else {
        "SELECT COALESCE((SELECT dictionary_fixes FROM lifetime_stats WHERE id = 1), 0)"
    };
    let auto_learned_terms = "SELECT COUNT(*) FROM dictionary d WHERE
           EXISTS (SELECT 1 FROM dictionary_corrections c WHERE c.dictionary_id = d.id AND c.auto_learned = 1)
           OR (d.auto_learned = 1 AND NOT EXISTS (SELECT 1 FROM dictionary_corrections c WHERE c.dictionary_id = d.id))";
    let count = |sql: &str| conn.query_row(sql, [], |r| r.get(0));
    Ok((count(dictionary_fixes)?, count(auto_learned_terms)?))
}

fn query_cleanup_activity(conn: &Connection, range: &DateRange, context_id: Option<i64>) -> Result<(i64, i64, bool, i64, i64)> {
    conn.query_row(
        "SELECT COALESCE(SUM(vocabulary_replacements), 0), COALESCE(SUM(snippet_expansions), 0),
                COALESCE(MAX(vocabulary_replacements IS NULL OR snippet_expansions IS NULL), 0),
                COUNT(CASE WHEN vocabulary_replacements IS NOT NULL AND snippet_expansions IS NOT NULL THEN 1 END),
                COUNT(CASE WHEN NOT EXISTS (SELECT 1 FROM backup_held_history h WHERE h.uuid = transcriptions.uuid) THEN 1 END)
           FROM transcriptions WHERE (activity_day BETWEEN ?1 AND ?2
            OR (activity_day IS NULL AND date(created_at, 'localtime') BETWEEN ?1 AND ?2))
            AND (?3 IS NULL OR context_id = ?3)",
        params![range.start_day.to_string(), range.end_day.to_string(), context_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
    ).map_err(Into::into)
}

/// Text rows read per lock.
const METRICS_BATCH: i64 = 500;

/// Reads raw and cleaned text in rowid order, taking the lock only to fetch each batch.
struct TextBatches {
    start: String,
    end: String,
    context_id: Option<i64>,
    last_id: i64,
    more: bool,
    rows: std::vec::IntoIter<(i64, String, String)>,
}

impl TextBatches {
    fn new(start: String, end: String, context_id: Option<i64>) -> Self {
        Self { start, end, context_id, last_id: i64::MIN, more: true, rows: Vec::new().into_iter() }
    }

    fn next(&mut self, db: &Db) -> Result<Option<(String, String)>> {
        loop {
            if let Some((id, raw, clean)) = self.rows.next() {
                self.last_id = id;
                return Ok(Some((raw, clean)));
            }
            if !self.more {
                return Ok(None);
            }
            let rows = {
                let conn = lock_conn(db)?;
                let mut stmt = conn.prepare_cached(
                    "SELECT id, raw_text, clean_text FROM transcriptions
                      WHERE id > ?4
                        AND (activity_day BETWEEN ?1 AND ?2
                          OR (activity_day IS NULL AND date(created_at, 'localtime') BETWEEN ?1 AND ?2))
                        AND (?3 IS NULL OR context_id = ?3)
                      ORDER BY id LIMIT ?5",
                )?;
                let rows = stmt.query_map(
                    params![self.start, self.end, self.context_id, self.last_id, METRICS_BATCH],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            };
            self.more = rows.len() as i64 == METRICS_BATCH;
            self.rows = rows.into_iter();
        }
    }
}

/// Counts words over saved text. Tokenizing thousands of dictations takes far longer than reading
/// them, so it runs between batches with the lock free. Every page shares that one connection.
fn query_text_metrics(
    db: &Db,
    range: &DateRange,
    context_id: Option<i64>,
) -> Result<(InsightsWords, i64, i64, i64)> {
    let (start, end) = (range.start_day.to_string(), range.end_day.to_string());
    let mut index = WordIndex::default();
    let mut raw_ids = Vec::new();
    let mut clean_ids = Vec::new();
    // Uses in clean text by word id. Words found only in raw text stay at zero.
    let mut counts: Vec<i64> = Vec::new();
    let mut longest_id = None;
    let mut longest_len = 0;
    let mut raw_words = 0i64;
    let mut clean_words = 0i64;
    let mut changed_words = 0i64;

    let mut batch = TextBatches::new(start, end, context_id);
    while let Some((raw_text, clean_text)) = batch.next(db)? {
        raw_words += raw_text.split_whitespace().count() as i64;
        index.read_words(&raw_text, &mut raw_ids);
        index.read_words(&clean_text, &mut clean_ids);
        clean_words += clean_ids.len() as i64;
        changed_words += count_changed_words(&raw_ids, &clean_ids);
        counts.resize(index.lengths.len(), 0);
        for &id in &clean_ids {
            counts[id] += 1;
            if index.lengths[id] > longest_len {
                longest_id = Some(id);
                longest_len = index.lengths[id];
            }
        }
    }

    let mut longest = None;
    let mut length_sum = 0u64;
    let mut length_count = 0u64;
    let mut top = Vec::new();
    for (word, id) in index.ids {
        let (count, char_len) = (counts[id], index.lengths[id]);
        if count == 0 || char_len == 0 {
            continue;
        }
        if longest_id == Some(id) {
            longest = Some(word.clone());
        }
        length_sum += char_len as u64 * count as u64;
        length_count += count as u64;
        top.push(InsightsWordCount { word, count });
    }
    let unique_words = top.len() as i64;
    let compare = |a: &InsightsWordCount, b: &InsightsWordCount| {
        b.count.cmp(&a.count).then_with(|| a.word.cmp(&b.word))
    };
    if top.len() > TOP_WORDS_LIMIT {
        top.select_nth_unstable_by(TOP_WORDS_LIMIT, compare);
    }
    top.truncate(TOP_WORDS_LIMIT);
    top.sort_by(compare);
    Ok((
        InsightsWords {
            top,
            unique_words,
            longest_word: longest,
            avg_word_length: if length_count > 0 {
                length_sum as f64 / length_count as f64
            } else {
                0.0
            },
        },
        raw_words,
        clean_words,
        changed_words,
    ))
}

/// Numbers each distinct normalized word so repeats compare as integers, not strings.
#[derive(Default)]
struct WordIndex {
    ids: HashMap<String, usize>,
    /// Characters per word id, or zero for short words and stopwords, which word stats skip.
    lengths: Vec<usize>,
    buffer: String,
}

impl WordIndex {
    /// Replaces `out` with the id of every word in `text` that has a letter or digit.
    fn read_words(&mut self, text: &str, out: &mut Vec<usize>) {
        out.clear();
        for token in text.split_whitespace() {
            normalize_word_into(token, &mut self.buffer);
            if self.buffer.is_empty() {
                continue;
            }
            let id = match self.ids.get(&self.buffer) {
                Some(&id) => id,
                None => {
                    let id = self.lengths.len();
                    let char_len = self.buffer.chars().count();
                    let skipped = char_len < MIN_WORD_CHARS || is_stopword(&self.buffer);
                    self.lengths.push(if skipped { 0 } else { char_len });
                    self.ids.insert(self.buffer.clone(), id);
                    id
                }
            };
            out.push(id);
        }
    }
}

fn count_changed_words(raw_words: &[usize], clean_words: &[usize]) -> i64 {
    let prefix = raw_words.iter().zip(clean_words)
        .take_while(|(a, b)| a == b).count();
    let raw_words = &raw_words[prefix..];
    let clean_words = &clean_words[prefix..];
    let suffix = raw_words.iter().rev().zip(clean_words.iter().rev())
        .take_while(|(a, b)| a == b).count();
    let raw_words = &raw_words[..raw_words.len() - suffix];
    let clean_words = &clean_words[..clean_words.len() - suffix];
    let (longer, shorter) = if raw_words.len() >= clean_words.len() {
        (raw_words, clean_words)
    } else {
        (clean_words, raw_words)
    };
    if shorter.is_empty() {
        return longer.len() as i64;
    }

    let mut distances: Vec<usize> = (0..=shorter.len()).collect();
    for (row, word) in longer.iter().enumerate() {
        let mut diagonal = distances[0];
        distances[0] = row + 1;
        for (column, other) in shorter.iter().enumerate() {
            let above = distances[column + 1];
            distances[column + 1] = (diagonal + usize::from(word != other))
                .min(distances[column] + 1)
                .min(above + 1);
            diagonal = above;
        }
    }
    distances[shorter.len()] as i64
}

fn normalize_word_into(word: &str, out: &mut String) {
    out.clear();
    out.extend(
        word.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(|c| c.to_lowercase()),
    );
}

fn compute_streak(daily: &[InsightsDay]) -> InsightsStreak {
    let active_days = daily.iter().filter(|d| d.words > 0).count() as i64;

    let quiet_today = daily.last().is_some_and(|day| day.words <= 0);
    let current_days = daily
        .iter()
        .rev()
        .skip(usize::from(quiet_today))
        .take_while(|day| day.words > 0)
        .count() as i64;

    let mut longest_days = 0i64;
    let mut longest_words = 0i64;
    let mut longest_started_on = None;
    let mut longest_ended_on = None;
    let mut run = 0i64;
    let mut run_words = 0i64;
    let mut run_start: Option<&str> = None;
    for day in daily {
        if day.words > 0 {
            if run == 0 {
                run_start = Some(day.day.as_str());
            }
            run += 1;
            run_words += day.words;
        } else {
            run = 0;
            run_words = 0;
            run_start = None;
        }
        if run > longest_days {
            longest_days = run;
            longest_words = run_words;
            longest_started_on = run_start.map(str::to_string);
            longest_ended_on = Some(day.day.clone());
        }
    }

    InsightsStreak {
        current_days,
        longest_days,
        longest_started_on,
        longest_ended_on,
        longest_words,
        active_days,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, Local, TimeZone};

    fn test_db() -> Db {
        open(":memory:").expect("test db")
    }

    fn changed_words_between(raw: &str, clean: &str) -> i64 {
        let mut index = WordIndex::default();
        let (mut raw_ids, mut clean_ids) = (Vec::new(), Vec::new());
        index.read_words(raw, &mut raw_ids);
        index.read_words(clean, &mut clean_ids);
        count_changed_words(&raw_ids, &clean_ids)
    }

    fn utc_for_local_day(days_ago: i64, hour: u32, minute: u32) -> String {
        let local_date = Local::now().date_naive() - Duration::days(days_ago);
        let wall = local_date
            .and_hms_opt(hour, minute, 0)
            .expect("valid wall time");
        let utc = Local
            .from_local_datetime(&wall)
            .single()
            .expect("local to utc")
            .naive_utc();
        utc.format("%Y-%m-%d %H:%M:%S").to_string()
    }

    fn local_day_string(days_ago: i64) -> String {
        (Local::now().date_naive() - Duration::days(days_ago)).to_string()
    }

    fn insert_on_day(db: &Db, days_ago: i64, text: &str, words: i64, duration_ms: i64) -> i64 {
        let entry = insert_transcription_returning(
            db,
            text,
            text,
            words,
            duration_ms,
            "groq/whisper-large-v3-turbo",
            None,
            None,
        )
        .expect("insert transcription");
        {
            let conn = lock_conn(db).expect("lock");
            conn.execute(
                "UPDATE transcriptions SET created_at = ?1 WHERE id = ?2",
                params![utc_for_local_day(days_ago, 10, 0), entry.id],
            )
            .expect("backdate transcription");
        }
        entry.id
    }

    fn days_in(insights: &Insights) -> Vec<String> {
        insights.daily.iter().map(|d| d.day.clone()).collect()
    }

    fn set_context(db: &Db, transcription_id: i64, context_id: i64) {
        let conn = lock_conn(db).expect("lock");
        conn.execute(
            "UPDATE transcriptions SET context_id = ?1 WHERE id = ?2",
            params![context_id, transcription_id],
        )
        .expect("set context");
    }

    #[test]
    fn context_filter_scopes_per_dictation_figures_but_not_lifetime_counters() {
        let db = test_db();
        let work = insert_context_returning(&db, "Work", None, None, None, None, false)
            .expect("context")
            .id;

        let a = insert_on_day(&db, 1, "alpha bravo charlie delta", 4, 2_000);
        set_context(&db, a, work);
        let b = insert_on_day(&db, 2, "echo foxtrot", 2, 2_000);
        set_context(&db, b, work);
        let other = insert_on_day(&db, 1, "golf hotel india juliet kilo", 5, 1_000);
        set_context(&db, other, 999);
        insert_on_day(&db, 1, "unattributed words here", 3, 1_000);

        let all = query_insights(&db, 30, None).expect("unscoped");
        assert_eq!(all.context_id, None);
        assert_eq!(all.totals.total_transcriptions, 4);
        assert_eq!(all.totals.words_in_range, 14);

        let scoped = query_insights(&db, 30, Some(work)).expect("scoped");
        assert_eq!(scoped.context_id, Some(work));
        assert_eq!(scoped.totals.total_transcriptions, 2);
        assert_eq!(scoped.totals.words_in_range, 6);
        assert!(
            (scoped.totals.avg_wpm - 90.0).abs() < 0.001,
            "{}",
            scoped.totals.avg_wpm
        );
        assert_eq!(scoped.totals.best_wpm, 120);
        let scoped_words: i64 = scoped.daily.iter().map(|d| d.words).sum();
        assert_eq!(scoped_words, 6);
        assert!(scoped.words.top.iter().all(|w| w.word != "golf"));
        assert!(all.words.top.iter().any(|w| w.word == "golf"));

        assert_eq!(
            scoped.cleanup.dictionary_fixes,
            all.cleanup.dictionary_fixes
        );
        assert_eq!(
            scoped.cleanup.auto_learned_terms,
            all.cleanup.auto_learned_terms
        );
        assert_eq!(scoped.totals.total_words, 6);
    }

    #[test]
    fn unscoped_insights_break_words_down_by_context_in_range() {
        let db = test_db();
        let work = insert_context_returning(&db, "Work", None, None, None, None, false)
            .expect("context")
            .id;
        let chat = insert_context_returning(&db, "Chat", None, None, None, None, false)
            .expect("context")
            .id;
        let a = insert_on_day(&db, 1, "alpha bravo charlie delta", 4, 2_000);
        set_context(&db, a, work);
        let b = insert_on_day(&db, 2, "echo foxtrot", 2, 2_000);
        set_context(&db, b, chat);
        let c = insert_on_day(&db, 3, "golf hotel india", 3, 2_000);
        set_context(&db, c, chat);
        let old = insert_on_day(&db, 40, "outside the range entirely here", 5, 2_000);
        set_context(&db, old, work);
        insert_on_day(&db, 1, "unattributed", 1, 1_000);

        let all = query_insights(&db, 30, None).expect("unscoped");
        let pairs: Vec<(i64, i64, i64)> = all
            .contexts
            .iter()
            .map(|c| (c.context_id, c.words, c.transcriptions))
            .collect();
        assert_eq!(pairs, vec![(chat, 5, 2), (work, 4, 1)]);
        assert_eq!(all.cleanup.text_dictations, all.totals.total_transcriptions);
        assert_eq!(all.cleanup.text_dictations, 4);

        // A row held from a backup restore must not stand in for a counted dictation.
        {
            let conn = lock_conn(&db).expect("lock");
            conn.execute(
                "INSERT INTO backup_held_history(uuid) SELECT uuid FROM transcriptions WHERE id = ?1",
                params![a],
            )
            .expect("hold row");
        }
        let held = query_insights(&db, 30, None).expect("with held row");
        assert_eq!(held.cleanup.text_dictations, 3);

        let scoped = query_insights(&db, 30, Some(work)).expect("scoped");
        assert!(scoped.contexts.is_empty());
    }

    #[test]
    fn empty_db_serializes_every_field_the_frontend_reads_as_zero() {
        let json = serde_json::to_value(query_insights(&test_db(), 30, None).unwrap()).unwrap();
        assert_eq!(json["range_days"], 30);
        assert_eq!(json["totals"], serde_json::json!({
            "total_words": 0, "total_transcriptions": 0, "total_speaking_ms": 0,
            "avg_words_per_transcription": 0, "avg_wpm": 0.0, "best_wpm": 0,
            "words_in_range": 0, "words_prev_range": 0
        }));
        assert_eq!(json["streak"], serde_json::json!({
            "current_days": 0, "longest_days": 0, "longest_started_on": null,
            "longest_ended_on": null, "longest_words": 0, "active_days": 0
        }));
        assert_eq!(json["cleanup"], serde_json::json!({
            "raw_words": 0, "clean_words": 0, "edits_applied": 0, "dictionary_fixes": 0,
            "auto_learned_terms": 0, "vocabulary_replacements": 0, "snippet_expansions": 0,
            "activity_incomplete": false, "activity_tracked_dictations": 0, "text_dictations": 0
        }));
        assert_eq!(json["words"], serde_json::json!({
            "top": [], "unique_words": 0, "longest_word": null, "avg_word_length": 0.0
        }));
        assert_eq!(json["hourly"], serde_json::json!(vec![0; 24]));
        assert_eq!(json["providers"], serde_json::json!([]));
        let daily = json["daily"].as_array().unwrap();
        assert_eq!(daily.len(), 30);
        for (index, day) in daily.iter().enumerate() {
            assert_eq!(*day, serde_json::json!({
                "day": local_day_string(29 - index as i64), "words": 0, "transcriptions": 0, "speaking_ms": 0
            }));
        }
        for key in [
            "generated_at", "streak_daily", "history_started_on", "places", "records", "fillers",
            "vocabulary", "speed",
        ] {
            assert!(json.get(key).is_some(), "missing top-level key: {key}");
        }
    }

    #[test]
    fn all_time_range_spans_first_transcription_through_today() {
        let db = test_db();
        insert_on_day(&db, 5, "hello world", 2, 1000);
        insert_on_day(&db, 2, "more dictation", 2, 1000);

        let insights = query_insights(&db, 0, None).expect("insights all time");
        let expected = (0..=5).rev().map(local_day_string).collect::<Vec<_>>();
        assert_eq!(days_in(&insights), expected);
        assert_eq!(insights.range_days, 0);
        assert_eq!(insights.totals.words_in_range, 4);
        assert_eq!(insights.totals.words_prev_range, 0);
    }

    #[test]
    fn daily_zero_fills_a_gap_day_and_stays_ascending() {
        let db = test_db();
        insert_on_day(&db, 3, "day one", 2, 1000);
        insert_on_day(&db, 1, "day three", 2, 1500);

        let insights = query_insights(&db, 7, None).expect("insights");
        let expected = (0..7).rev().map(local_day_string).collect::<Vec<_>>();
        assert_eq!(days_in(&insights), expected);

        let gap = insights
            .daily
            .iter()
            .find(|d| d.day == local_day_string(2))
            .expect("gap day present");
        assert_eq!(gap.words, 0);
        assert_eq!(gap.transcriptions, 0);
        assert_eq!(gap.speaking_ms, 0);

        let active: Vec<_> = insights.daily.iter().filter(|d| d.words > 0).collect();
        assert_eq!(active.len(), 2);
        assert_eq!(active[0].day, local_day_string(3));
        assert_eq!(active[0].words, 2);
        assert_eq!(active[1].day, local_day_string(1));
        assert_eq!(active[1].words, 2);
        assert_eq!(active[1].speaking_ms, 1500);
    }

    #[test]
    fn streak_calendar_retains_one_compact_year() {
        let db = test_db();
        insert_on_day(&db, 2, "recent activity", 2, 1_500);

        let insights = query_insights(&db, 7, None).expect("insights");
        assert_eq!(insights.daily.len(), 7, "page data respects the selected range");
        let calendar: Vec<_> = insights.streak_daily.iter().map(|d| d.day.clone()).collect();
        let expected: Vec<_> = (0..365).rev().map(local_day_string).collect();
        assert_eq!(calendar, expected);
        assert_eq!(insights.streak_daily[362].words, 2);
    }

    #[test]
    fn streak_counts_a_three_day_run_followed_by_a_gap() {
        let db = test_db();
        insert_on_day(&db, 6, "run one", 2, 1000);
        insert_on_day(&db, 5, "run two", 2, 1000);
        insert_on_day(&db, 4, "run three", 2, 2000);

        let insights = query_insights(&db, 7, None).expect("insights");

        assert_eq!(insights.streak.longest_days, 3);
        assert_eq!(
            insights.streak.longest_started_on.as_deref(),
            Some(local_day_string(6).as_str())
        );
        assert_eq!(
            insights.streak.longest_ended_on.as_deref(),
            Some(local_day_string(4).as_str())
        );
        assert_eq!(insights.streak.longest_words, 6);
        assert_eq!(
            insights.streak.current_days, 0,
            "gap at the range end breaks the current streak"
        );
        assert_eq!(insights.streak.active_days, 3);
    }

    #[test]
    fn current_streak_survives_a_quiet_today_but_not_a_gap() {
        let cases: [(&[i64], i64); 3] = [(&[1, 2], 2), (&[2], 0), (&[0, 2], 1)];
        for (active_days_ago, expected) in cases {
            let db = test_db();
            for days_ago in active_days_ago {
                insert_on_day(&db, *days_ago, "synthetic words", 2, 1000);
            }
            let streak = query_insights(&db, 7, None).expect("insights").streak;
            assert_eq!(streak.current_days, expected, "active {active_days_ago:?} days ago");
        }
    }

    #[test]
    fn transcription_just_before_local_midnight_buckets_to_the_local_day() {
        let db = test_db();
        let entry = insert_transcription_returning(
            &db,
            "late night words",
            "late night words",
            3,
            1000,
            "groq/whisper-large-v3-turbo",
            None,
            None,
        )
        .expect("insert transcription");
        let created_at = utc_for_local_day(2, 23, 50);
        {
            let conn = lock_conn(&db).expect("lock");
            conn.execute(
                "UPDATE transcriptions SET created_at = ?1 WHERE id = ?2",
                params![created_at, entry.id],
            )
            .expect("set boundary timestamp");
        }

        let insights = query_insights(&db, 0, None).expect("insights");

        let expected_local_day = local_day_string(2);
        let bucket = insights
            .daily
            .iter()
            .find(|d| d.words > 0)
            .expect("transcription bucketed somewhere");
        assert_eq!(bucket.day, expected_local_day);

        let utc_day = created_at[..10].to_string();
        if utc_day != expected_local_day {
            assert!(
                !insights
                    .daily
                    .iter()
                    .any(|d| d.day == utc_day && d.words > 0),
                "must bucket to the local day, not the UTC one"
            );
        }
    }

    #[test]
    fn text_metrics_read_every_row_once_across_batches() {
        let db = test_db();
        let rows = METRICS_BATCH * 2 + 1;
        let range = {
            let mut conn = lock_conn(&db).expect("lock");
            let tx = conn.transaction().expect("transaction");
            for _ in 0..rows {
                tx.execute(
                    "INSERT INTO transcriptions (raw_text, clean_text, words) VALUES ('um synthetic', 'synthetic', 1)",
                    [],
                )
                .expect("insert");
            }
            tx.commit().expect("commit");
            range_bounds(7, None).expect("range")
        };
        let (words, raw, clean, changed) = query_text_metrics(&db, &range, None).expect("metrics");
        assert_eq!((raw, clean, changed), (rows * 2, rows, rows));
        assert_eq!(words.top[0].count, rows);
    }

    #[test]
    fn streaming_metrics_preserve_word_rules_and_count_excluded_tokens() {
        let db = test_db();
        let conn = lock_conn(&db).expect("lock");
        conn.execute(
            "INSERT INTO transcriptions (raw_text, clean_text, words, spoken_words)
             VALUES ('synthetic', ?1, 4, NULL)",
            ["re-enter reenter café café foo !!!"],
        )
        .expect("insert");
        let history_started_on = history_started_on_conn(&conn, None).expect("history start");
        let range = range_bounds(0, history_started_on.as_deref()).expect("range");
        drop(conn);
        let (words, raw, clean, changed) =
            query_text_metrics(&db, &range, None).expect("metrics");
        assert_eq!((raw, clean), (1, 5));
        assert_eq!(changed, 5);
        assert_eq!(words.unique_words, 3);
        assert_eq!(words.longest_word.as_deref(), Some("reenter"));
        assert_eq!(words.avg_word_length, 5.0);
        assert!(words
            .top
            .iter()
            .any(|word| word.word == "café" && word.count == 2));
        assert!(words
            .top
            .iter()
            .any(|word| word.word == "reenter" && word.count == 2));
    }

    #[test]
    fn top_words_limit_preserves_frequency_and_alphabetical_ties() {
        let db = test_db();
        let text = "zebra zebra zebra kiwi kiwi kiwi mango mango apple banana cherry coconut date fig grape lemon orange peach pear plum";
        insert_transcription_returning(&db, text, text, 0, 1000, "test", None, None)
            .expect("insert");
        let insights = query_insights(&db, 7, None).expect("insights");
        let top: Vec<_> = insights.words.top.iter().map(|entry| (entry.word.as_str(), entry.count)).collect();
        assert_eq!(top, vec![
            ("kiwi", 3), ("zebra", 3), ("mango", 2), ("apple", 1),
            ("banana", 1), ("cherry", 1), ("coconut", 1), ("date", 1),
            ("fig", 1), ("grape", 1), ("lemon", 1), ("orange", 1),
        ]);
        assert_eq!(insights.words.unique_words, 15);
    }

    #[test]
    fn api_calls_round_trip_and_aggregate_per_model_and_task() {
        let db = test_db();
        let id = insert_on_day(&db, 1, "cost test", 2, 1000);
        let calls = build_api_calls(
            id,
            &utc_for_local_day(1, 10, 0),
            "groq/whisper-large-v3-turbo;cleanup=groq/llama-3.3-70b-versatile",
            1234,
            "raw words",
            "clean words",
        );
        insert_api_calls(&db, &calls).expect("insert api calls");

        let providers = query_insights(&db, 7, None).expect("insights").providers;
        assert_eq!(serde_json::to_value(providers).unwrap(), serde_json::json!([
            {"model": "llama-3.3-70b-versatile", "provider": "groq", "task": "cleanup",
             "calls": 1, "audio_ms": 0, "input_chars": 9, "output_chars": 11},
            {"model": "whisper-large-v3-turbo", "provider": "groq", "task": "transcription",
             "calls": 1, "audio_ms": 1234, "input_chars": 0, "output_chars": 0}
        ]));
    }

    #[test]
    fn all_time_avg_wpm_matches_query_stats_on_the_same_data() {
        let db = test_db();
        insert_on_day(&db, 1, "two words", 2, 1000);
        insert_on_day(&db, 2, "also two", 2, 2000);

        let stats = query_stats(&db).expect("stats");
        let insights = query_insights(&db, 0, None).expect("insights");

        assert!(stats.avg_wpm > 0.0);
        assert!(
            (insights.totals.avg_wpm - stats.avg_wpm).abs() < 1e-9,
            "all-time insights avg_wpm ({}) must equal query_stats avg_wpm ({})",
            insights.totals.avg_wpm,
            stats.avg_wpm
        );
    }

    #[test]
    fn cleanup_headline_counts_changed_words_in_raw_vs_final_text() {
        let db = test_db();
        insert_transcription_returning(
            &db,
            "send the report to accouting tomorrow",
            "Send the report to accounting tomorrow, please.",
            7,
            1000,
            "test",
            None,
            None,
        )
        .expect("insert transcription");
        increment_lifetime_dictionary_fixes(&db, 3).expect("increment");

        let insights = query_insights(&db, 7, None).expect("insights");
        assert_eq!(insights.cleanup.dictionary_fixes, 3);
        assert_eq!(insights.cleanup.edits_applied, 2);

        increment_lifetime_dictionary_fixes(&db, 2).expect("increment again");
        let insights = query_insights(&db, 7, None).expect("insights");
        assert_eq!(insights.cleanup.dictionary_fixes, 5);
        assert_eq!(insights.cleanup.edits_applied, 2);
    }

    #[test]
    fn cleanup_activity_respects_range_and_context_and_marks_legacy_history() {
        let db = test_db();
        let work = insert_context_returning(&db, "Work", None, None, None, None, false).expect("context");
        let other = insert_context_returning(&db, "Other", None, None, None, None, false).expect("context");
        let recent = insert_on_day(&db, 0, "synthetic words", 2, 1000);
        let legacy = insert_on_day(&db, 0, "older synthetic words", 3, 1000);
        let outside = insert_on_day(&db, 10, "outside range", 2, 1000);
        let elsewhere = insert_on_day(&db, 0, "other context", 2, 1000);
        {
            let conn = lock_conn(&db).unwrap();
            for (id, context, fixes, snippets) in [
                (recent, work.id, Some(3), Some(2)),
                (legacy, work.id, None, None),
                (outside, work.id, Some(20), Some(20)),
                (elsewhere, other.id, Some(4), Some(5)),
            ] {
                conn.execute("UPDATE transcriptions SET context_id=?1, vocabulary_replacements=?2, snippet_expansions=?3 WHERE id=?4", params![context, fixes, snippets, id]).unwrap();
            }
        }
        let scoped = query_insights(&db, 7, Some(work.id)).unwrap().cleanup;
        assert_eq!((scoped.vocabulary_replacements, scoped.snippet_expansions), (3, 2));
        assert!(scoped.activity_incomplete);
        let all = query_insights(&db, 7, None).unwrap().cleanup;
        assert_eq!((all.vocabulary_replacements, all.snippet_expansions), (7, 7));
        assert!(all.activity_incomplete);
        let other = query_insights(&db, 7, Some(other.id)).unwrap().cleanup;
        assert_eq!((other.vocabulary_replacements, other.snippet_expansions), (4, 5));
        assert!(!other.activity_incomplete);
    }

    #[test]
    fn learned_terms_include_corrections_added_to_existing_manual_terms() {
        let db = test_db();
        let work = insert_context_returning(&db, "Work", None, None, None, None, false).unwrap();
        let other = insert_context_returning(&db, "Other", None, None, None, None, false).unwrap();
        insert_dictionary_entry_returning(&db, "Kubernetes", Some("kubernetes typo"), Some(work.id)).unwrap();
        insert_dictionary_entry_auto_learned_for_context(&db, other.id, "Kubernetes", Some("kubernetez"), "high").unwrap();
        assert_eq!(query_insights(&db, 7, None).unwrap().cleanup.auto_learned_terms, 1);
    }

    #[test]
    fn cleanup_activity_marks_pruned_history_as_incomplete() {
        let db = test_db();
        let entry = insert_on_day(&db, 10, "synthetic words", 2, 1000);
        lock_conn(&db).unwrap().execute("UPDATE transcriptions SET vocabulary_replacements=2, snippet_expansions=1 WHERE id=?1", [entry]).unwrap();
        assert_eq!(prune_transcriptions_older_than(&db, 1).unwrap(), 1);
        let cleanup = query_insights(&db, 30, None).unwrap().cleanup;
        assert!(cleanup.activity_incomplete);
        assert_eq!(cleanup.activity_tracked_dictations, 0);
    }

    #[test]
    fn cleanup_activity_uses_preserved_day_for_imported_history() {
        let db = test_db();
        let entry = insert_on_day(&db, 10, "synthetic raw", 2, 1000);
        let today = local_day_string(0);
        lock_conn(&db).unwrap().execute("UPDATE transcriptions SET activity_day=?1, vocabulary_replacements=3, snippet_expansions=2 WHERE id=?2", params![today, entry]).unwrap();
        let cleanup = query_insights(&db, 1, None).unwrap().cleanup;
        assert_eq!((cleanup.vocabulary_replacements, cleanup.snippet_expansions), (3, 2));
        assert_eq!(cleanup.raw_words, 2);
    }

    #[test]
    fn learned_term_edited_to_manual_is_not_counted_as_learned() {
        let db = test_db();
        insert_dictionary_entry_auto_learned_for_context(&db, EVERYWHERE_CONTEXT_ID, "Kubernetes", Some("kubernetez"), "high").unwrap();
        let entry = query_dictionary_for_context(&db, EVERYWHERE_CONTEXT_ID).unwrap().into_iter().find(|entry| entry.term == "Kubernetes").unwrap();
        update_dictionary_entry_for_context(&db, EVERYWHERE_CONTEXT_ID, entry.id, "Kubernetes", Some("kubernetez")).unwrap();
        assert_eq!(query_insights(&db, 7, None).unwrap().cleanup.auto_learned_terms, 0);
    }

    #[test]
    fn word_metrics_handle_unicode_empty_repeated_and_raw_only_words() {
        let db = test_db();
        for (raw, clean) in [
            ("", ""),
            // "mountains" is raw-only here, so its later clean use must not win the length tie.
            ("!!! mountains extraordinarily um", "... —"),
            ("İSTANBUL straße", "İstanbul, Straße! the ab"),
            ("ΟΔΟΣ οδός ΟΔΟΣ", "ΟΔΟΣ οδοσ mountains"),
            ("世界 你好世界 echo echo", "你好世界 echo echo echo 42"),
        ] {
            insert_transcription_returning(&db, raw, clean, 0, 1000, "test", None, None)
                .expect("insert transcription");
        }

        let insights = query_insights(&db, 7, None).expect("insights");

        assert_eq!(insights.cleanup.raw_words, 13);
        assert_eq!(insights.cleanup.clean_words, 12);
        assert_eq!(insights.cleanup.edits_applied, 10);
        let top: Vec<_> = insights
            .words
            .top
            .iter()
            .map(|w| (w.word.as_str(), w.count))
            .collect();
        assert_eq!(
            top,
            [("echo", 3), ("οδοσ", 2), ("i\u{307}stanbul", 1), ("mountains", 1), ("straße", 1), ("你好世界", 1)]
        );
        assert_eq!(insights.words.unique_words, 6);
        assert_eq!(insights.words.longest_word.as_deref(), Some("i\u{307}stanbul"));
        assert_eq!(insights.words.avg_word_length, 48.0 / 9.0);
    }

    #[test]
    fn changed_word_count_matches_full_matrix_for_repeated_words() {
        let mut sequences = vec![Vec::<&str>::new()];
        for length in 1..=4 {
            for bits in 0..(1 << length) {
                sequences.push((0..length).map(|bit| if bits & (1 << bit) == 0 { "alpha" } else { "beta" }).collect());
            }
        }
        for raw in &sequences {
            for clean in &sequences {
                let mut matrix = vec![vec![0; clean.len() + 1]; raw.len() + 1];
                for (row, values) in matrix.iter_mut().enumerate() {
                    values[0] = row;
                }
                for (column, value) in matrix[0].iter_mut().enumerate() {
                    *value = column;
                }
                for row in 1..=raw.len() {
                    for column in 1..=clean.len() {
                        matrix[row][column] = (matrix[row - 1][column - 1] + usize::from(raw[row - 1] != clean[column - 1]))
                            .min(matrix[row - 1][column] + 1)
                            .min(matrix[row][column - 1] + 1);
                    }
                }
                assert_eq!(changed_words_between(&raw.join(" "), &clean.join(" ")), matrix[raw.len()][clean.len()] as i64);
            }
        }
        assert_eq!(changed_words_between("café, !!! 世界", "CAFÉ 世界!"), 0);
    }

    #[test]
    fn stopwords_stay_sorted_for_binary_search() {
        assert!(STOPWORDS.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn parse_api_usage_handles_all_pipeline_formats() {
        let models = |names: &[(&str, &str)]| -> Vec<UsedModel> {
            names.iter().map(|(provider, model)| (provider.to_string(), model.to_string())).collect()
        };
        type Names = &'static [(&'static str, &'static str)];
        let cases: [(&str, Names, Names); 4] = [
            ("groq/whisper/transcription", &[("groq", "whisper")], &[]),
            ("primary=groq/whisper/transcription", &[("groq", "whisper")], &[]),
            (
                "primary=groq/whisper;secondary=openai/gpt-4o-transcribe;cleanup=groq/llama-3.3",
                &[("groq", "whisper"), ("openai", "gpt-4o-transcribe")],
                &[("groq", "llama-3.3")],
            ),
            ("garbage", &[], &[]),
        ];
        for (used, transcription, cleanup) in cases {
            let parsed = parse_api_usage(used);
            assert_eq!(parsed.0, models(transcription), "{used}");
            assert_eq!(parsed.1.into_iter().collect::<Vec<_>>(), models(cleanup), "{used}");
        }
    }
}
