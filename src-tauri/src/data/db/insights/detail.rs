//! The explorable half of Insights: places, records, fillers, vocabulary, and pipeline speed.
//!
//! Each part takes the database lock for one short read and does its counting after letting
//! go, so opening Insights never holds up a dictation that is being saved.

use std::collections::HashMap;

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::{lock_conn, DateRange, Db, InsightsDay};

const PLACES_LIMIT: usize = 12;
const VOCABULARY_LIMIT: i64 = 6;
const CORRECTIONS_LIMIT: i64 = 5;
/// Text rows read per lock.
const TEXT_BATCH: i64 = 500;
/// Newest dictation logs read for speed. Medians stop moving long before this.
const LOG_LIMIT: i64 = 2_000;
pub const WAIT_BUCKET_MS: u64 = 500;
pub const WAIT_BUCKETS: usize = 11;
/// A pace record needs enough speech to mean something.
const PACE_RECORD_MIN_WORDS: i64 = 20;
const PACE_RECORD_MIN_MS: i64 = 5_000;

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct InsightsDetail {
    pub places: InsightsPlaces,
    pub records: InsightsRecords,
    pub fillers: InsightsFillers,
    pub vocabulary: InsightsVocabulary,
    pub speed: InsightsSpeed,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct InsightsPlaces {
    pub top: Vec<InsightsPlace>,
    /// Distinct apps and sites, including those past the end of `top`.
    pub count: i64,
    /// Saved dictations these figures cover. Pruned history leaves no app or site behind.
    pub dictations: i64,
    /// Saved dictations where Verenu could not tell the app or site.
    pub unknown: i64,
    /// Whether the previous period is still fully saved, so `prev_words` is a fair comparison.
    pub prev_comparable: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct InsightsPlace {
    pub name: String,
    /// `app` or `site`.
    pub kind: String,
    pub words: i64,
    pub transcriptions: i64,
    pub speaking_ms: i64,
    pub prev_words: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct InsightsRecords {
    pub best_day: Option<InsightsRecord>,
    pub longest: Option<InsightsRecord>,
    pub fastest: Option<InsightsRecord>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct InsightsRecord {
    pub day: String,
    pub words: i64,
    pub duration_ms: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct InsightsFillers {
    pub top: Vec<InsightsFiller>,
    pub said: i64,
    pub removed: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct InsightsFiller {
    pub word: String,
    pub said: i64,
    pub removed: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct InsightsVocabulary {
    pub terms: i64,
    pub added_in_range: i64,
    /// Terms and snippets that changed the most dictations in range, on this device.
    pub used: Vec<InsightsLibraryUse>,
    /// Corrections made by hand more than once and not in the vocabulary yet.
    pub suggestions: Vec<InsightsCorrection>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct InsightsLibraryUse {
    /// `dictionary` or `snippet`.
    pub kind: String,
    pub text: String,
    pub hits: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct InsightsCorrection {
    pub context_id: i64,
    pub wrong: String,
    pub correct: String,
    pub seen: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct InsightsSpeed {
    /// Dictations with a saved log.
    pub measured: i64,
    /// From letting go of the shortcut to the text being inserted.
    pub median_ms: i64,
    pub p90_ms: i64,
    /// Dictations per half second of waiting. The last bucket holds everything slower.
    pub waits: Vec<i64>,
    pub models: Vec<InsightsModelSpeed>,
    pub fallbacks: i64,
    pub cleanup_failures: i64,
    pub insert_failures: i64,
    /// Dictations with none of the problems above.
    pub smooth: i64,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct InsightsModelSpeed {
    pub task: String,
    pub provider: String,
    pub model: String,
    pub dictations: i64,
    pub median_ms: i64,
    pub p90_ms: i64,
}

pub(super) fn query_detail(
    db: &Db,
    range: &DateRange,
    previous: Option<&DateRange>,
    context_id: Option<i64>,
    lifetime_daily: &[InsightsDay],
) -> Result<InsightsDetail> {
    let (places, mut records, vocabulary) = {
        let conn = lock_conn(db)?;
        (
            query_places(&conn, range, previous, context_id)?,
            query_records(&conn, context_id)?,
            query_vocabulary(&conn, range, context_id)?,
        )
    };
    records.best_day = lifetime_daily
        .iter()
        .filter(|day| day.words > 0)
        .reduce(|best, day| if day.words > best.words { day } else { best })
        .map(|day| InsightsRecord {
            day: day.day.clone(),
            words: day.words,
            duration_ms: day.speaking_ms,
        });
    Ok(InsightsDetail {
        places,
        records,
        fillers: query_fillers(db, range, context_id)?,
        vocabulary,
        speed: query_speed(db, range, context_id)?,
    })
}

/// Rows the daily totals count too, in the range `?1..?2` and the context `?3`.
const IN_RANGE: &str = "(t.activity_day BETWEEN ?1 AND ?2
       OR (t.activity_day IS NULL AND date(t.created_at, 'localtime') BETWEEN ?1 AND ?2))
   AND (?3 IS NULL OR t.context_id = ?3)
   AND NOT EXISTS (SELECT 1 FROM backup_held_history h WHERE h.uuid = t.uuid)";

type PlaceKey = (bool, String);

fn read_places(
    conn: &Connection,
    range: &DateRange,
    context_id: Option<i64>,
) -> Result<(HashMap<PlaceKey, InsightsPlace>, i64, i64)> {
    let mut stmt = conn.prepare(&format!(
        "SELECT NULLIF(TRIM(t.website_domain), ''), NULLIF(TRIM(t.app_name), ''),
                SUM(t.words), COUNT(*), SUM(t.duration_ms)
           FROM transcriptions t WHERE {IN_RANGE} GROUP BY 1, 2 ORDER BY 3 DESC, 2, 1"
    ))?;
    let mut rows = stmt.query(params![
        range.start_day.to_string(),
        range.end_day.to_string(),
        context_id
    ])?;
    let mut places: HashMap<PlaceKey, InsightsPlace> = HashMap::new();
    let (mut dictations, mut unknown) = (0, 0);
    while let Some(row) = rows.next()? {
        let site: Option<String> = row.get(0)?;
        let app: Option<String> = row.get(1)?;
        let is_site = site.is_some();
        let count: i64 = row.get(3)?;
        let Some(name) = site.or(app) else {
            unknown += count;
            continue;
        };
        dictations += count;
        let lower = name.to_lowercase();
        let key = lower.strip_suffix(".exe").unwrap_or(&lower).to_string();
        let place = places
            .entry((is_site, key))
            .or_insert_with(|| InsightsPlace {
                name,
                kind: if is_site { "site" } else { "app" }.to_string(),
                words: 0,
                transcriptions: 0,
                speaking_ms: 0,
                prev_words: 0,
            });
        place.words += row.get::<_, i64>(2)?;
        place.transcriptions += count;
        place.speaking_ms += row.get::<_, i64>(4)?;
    }
    Ok((places, dictations, unknown))
}

fn query_places(
    conn: &Connection,
    range: &DateRange,
    previous: Option<&DateRange>,
    context_id: Option<i64>,
) -> Result<InsightsPlaces> {
    let (mut places, dictations, unknown) = read_places(conn, range, context_id)?;
    let mut prev_comparable = false;
    if let Some(previous) = previous {
        let saved: i64 = conn.query_row(
            &format!("SELECT COUNT(*) FROM transcriptions t WHERE {IN_RANGE}"),
            params![
                previous.start_day.to_string(),
                previous.end_day.to_string(),
                context_id
            ],
            |r| r.get(0),
        )?;
        let counted: i64 = conn.query_row(
            if context_id.is_none() {
                "SELECT COALESCE(SUM(total_transcriptions), 0) FROM transcription_daily_stats
                  WHERE day BETWEEN ?1 AND ?2 AND ?3 IS NULL"
            } else {
                "SELECT COALESCE(SUM(total_transcriptions), 0) FROM transcription_context_daily_stats
                  WHERE day BETWEEN ?1 AND ?2 AND context_uuid = (SELECT uuid FROM contexts WHERE id = ?3)"
            },
            params![previous.start_day.to_string(), previous.end_day.to_string(), context_id],
            |r| r.get(0),
        )?;
        prev_comparable = counted > 0 && saved >= counted;
        if prev_comparable {
            for (key, before) in read_places(conn, previous, context_id)?.0 {
                if let Some(place) = places.get_mut(&key) {
                    place.prev_words = before.words;
                }
            }
        }
    }
    let count = places.len() as i64;
    let mut top: Vec<_> = places.into_values().collect();
    top.sort_by(|a, b| b.words.cmp(&a.words).then_with(|| a.name.cmp(&b.name)));
    top.truncate(PLACES_LIMIT);
    Ok(InsightsPlaces {
        top,
        count,
        dictations,
        unknown,
        prev_comparable,
    })
}

/// Records come from saved dictations and from the receipts that pruned ones leave behind.
fn query_records(conn: &Connection, context_id: Option<i64>) -> Result<InsightsRecords> {
    let everything = "SELECT COALESCE(t.activity_day, date(t.created_at, 'localtime')) AS day,
                COALESCE(t.spoken_words, t.words) AS words, t.duration_ms AS duration_ms
           FROM transcriptions t
          WHERE (?1 IS NULL OR t.context_id = ?1)
            AND NOT EXISTS (SELECT 1 FROM backup_held_history h WHERE h.uuid = t.uuid)
         UNION ALL
         SELECT r.day, COALESCE(r.spoken_words, r.words), r.duration_ms
           FROM transcription_receipts r
          WHERE r.counted = 1
            AND (?1 IS NULL OR r.context_uuid = (SELECT uuid FROM contexts WHERE id = ?1))";
    let read = |tail: &str| -> Result<Option<InsightsRecord>> {
        conn.query_row(
            &format!("SELECT day, words, duration_ms FROM ({everything}) WHERE {tail} LIMIT 1"),
            params![context_id],
            |r| {
                Ok(InsightsRecord {
                    day: r.get(0)?,
                    words: r.get(1)?,
                    duration_ms: r.get(2)?,
                })
            },
        )
        .optional()
        .map_err(Into::into)
    };
    Ok(InsightsRecords {
        best_day: None,
        longest: read("words > 0 ORDER BY words DESC, day ASC")?,
        fastest: read(&format!(
            "words >= {PACE_RECORD_MIN_WORDS} AND duration_ms >= {PACE_RECORD_MIN_MS}
             ORDER BY CAST(words AS REAL) / duration_ms DESC, day ASC"
        ))?,
    })
}

fn query_vocabulary(
    conn: &Connection,
    range: &DateRange,
    context_id: Option<i64>,
) -> Result<InsightsVocabulary> {
    let (start, end) = (range.start_day.to_string(), range.end_day.to_string());
    let (terms, added_in_range) = conn.query_row(
        "SELECT COUNT(*), COUNT(CASE WHEN date(d.created_at, 'localtime') BETWEEN ?1 AND ?2 THEN 1 END)
           FROM dictionary d
          WHERE ?3 IS NULL OR EXISTS (SELECT 1 FROM dictionary_contexts c WHERE c.dictionary_id = d.id AND c.context_id = ?3)",
        params![start, end, context_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    // The usage ledger does not record which context a match happened in.
    let used = if context_id.is_none() {
        let mut stmt = conn.prepare(
            "SELECT u.kind, COALESCE(d.term, s.trigger) AS text, SUM(u.hits) AS hits
               FROM library_usage_daily u
               LEFT JOIN dictionary d ON u.kind = 'dictionary' AND d.uuid = u.item_uuid
               LEFT JOIN snippets s ON u.kind = 'snippet' AND s.uuid = u.item_uuid
              WHERE u.day BETWEEN ?1 AND ?2 AND COALESCE(d.term, s.trigger) IS NOT NULL
              GROUP BY u.kind, u.item_uuid ORDER BY hits DESC, text ASC LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![start, end, VOCABULARY_LIMIT], |r| {
            Ok(InsightsLibraryUse {
                kind: r.get(0)?,
                text: r.get(1)?,
                hits: r.get(2)?,
            })
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()?
    } else {
        Vec::new()
    };
    // Skip anything the vocabulary already covers here or everywhere: adding it again would fail.
    let mut stmt = conn.prepare(
        "SELECT a.context_id, a.wrong_word, a.correct_word, a.seen_count
           FROM auto_learn_candidates a
          WHERE a.promoted_at IS NULL AND a.seen_count >= 2 AND (?1 IS NULL OR a.context_id = ?1)
            AND NOT EXISTS (
              SELECT 1 FROM dictionary d
                JOIN dictionary_contexts dc ON dc.dictionary_id = d.id
                JOIN contexts c ON c.id = dc.context_id
               WHERE d.term = a.correct_word COLLATE NOCASE AND (c.id = a.context_id OR c.is_everywhere = 1))
            AND NOT EXISTS (
              SELECT 1 FROM dictionary_corrections x WHERE x.context_id = a.context_id AND x.mistake = a.wrong_word)
          ORDER BY a.seen_count DESC, a.last_seen_at DESC, a.id ASC LIMIT ?2",
    )?;
    let rows = stmt.query_map(params![context_id, CORRECTIONS_LIMIT], |r| {
        Ok(InsightsCorrection {
            context_id: r.get(0)?,
            wrong: r.get(1)?,
            correct: r.get(2)?,
            seen: r.get(3)?,
        })
    })?;
    let suggestions = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(InsightsVocabulary {
        terms,
        added_in_range,
        used,
        suggestions,
    })
}

/// Sounds and asides that carry no meaning on their own. Words such as "like" or "so" are left out,
/// because a changed one is as often an edit as a removed filler. Pairs are matched as neighbors.
const FILLERS: &[(&str, &str)] = &[
    ("um", ""),
    ("uh", ""),
    ("er", ""),
    ("hmm", ""),
    ("ah", ""),
    ("you", "know"),
    ("i", "mean"),
];

/// Drawn-out spellings of the same sound: "ummm" is "um".
fn squash_filler(word: &str) -> &str {
    let Some(first) = word.chars().next() else {
        return word;
    };
    let rest = word[first.len_utf8()..].trim_start_matches(first);
    let all = |c: char| !rest.is_empty() && rest.chars().all(|x| x == c);
    match first {
        'u' if all('m') => "um",
        'u' if all('h') => "uh",
        'e' if all('r') || matches!(rest, "rm" | "rrm") => "er",
        'a' if all('h') => "ah",
        'h' if all('m') => "hmm",
        _ => word,
    }
}

fn count_fillers(text: &str, word: &mut String, counts: &mut [i64; FILLERS.len()]) {
    counts.fill(0);
    // The filler whose first word was just read and whose second word is still to come.
    let mut open: Option<usize> = None;
    for token in text.split_whitespace() {
        word.clear();
        word.extend(
            token
                .chars()
                .filter(|c| c.is_alphanumeric())
                .flat_map(char::to_lowercase),
        );
        if word.is_empty() {
            continue;
        }
        if let Some(i) = open.take() {
            if FILLERS[i].1 == word.as_str() {
                counts[i] += 1;
                continue;
            }
        }
        if word.len() > 12 {
            continue;
        }
        let squashed = squash_filler(word);
        if let Some(i) = FILLERS.iter().position(|(first, _)| *first == squashed) {
            if FILLERS[i].1.is_empty() {
                counts[i] += 1;
            } else {
                open = Some(i);
            }
        }
    }
}

fn query_fillers(db: &Db, range: &DateRange, context_id: Option<i64>) -> Result<InsightsFillers> {
    let sql = format!(
        "SELECT t.id, t.raw_text, t.clean_text FROM transcriptions t
          WHERE t.id > ?4 AND {IN_RANGE} ORDER BY t.id LIMIT {TEXT_BATCH}"
    );
    let (start, end) = (range.start_day.to_string(), range.end_day.to_string());
    let mut said = [0i64; FILLERS.len()];
    let mut removed = [0i64; FILLERS.len()];
    let (mut raw_counts, mut clean_counts) = ([0i64; FILLERS.len()], [0i64; FILLERS.len()]);
    let mut word = String::new();
    let mut last_id = i64::MIN;
    loop {
        let batch: Vec<(i64, String, String)> = {
            let conn = lock_conn(db)?;
            let mut stmt = conn.prepare_cached(&sql)?;
            let rows = stmt.query_map(params![start, end, context_id, last_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let Some(last) = batch.last() else { break };
        last_id = last.0;
        for (_, raw, clean) in &batch {
            count_fillers(raw, &mut word, &mut raw_counts);
            if raw_counts.iter().all(|n| *n == 0) {
                continue;
            }
            count_fillers(clean, &mut word, &mut clean_counts);
            for i in 0..FILLERS.len() {
                said[i] += raw_counts[i];
                removed[i] += (raw_counts[i] - clean_counts[i]).max(0);
            }
        }
        if (batch.len() as i64) < TEXT_BATCH {
            break;
        }
    }
    let mut top: Vec<_> = FILLERS
        .iter()
        .enumerate()
        .filter(|(i, _)| removed[*i] > 0)
        .map(|(i, (first, second))| InsightsFiller {
            word: if second.is_empty() {
                first.to_string()
            } else {
                format!("{first} {second}")
            },
            said: said[i],
            removed: removed[i],
        })
        .collect();
    top.sort_by(|a, b| b.removed.cmp(&a.removed).then_with(|| a.word.cmp(&b.word)));
    top.truncate(8);
    Ok(InsightsFillers {
        top,
        said: said.iter().sum(),
        removed: removed.iter().sum(),
    })
}

#[derive(Deserialize)]
struct SavedLog {
    total_ms: Option<u64>,
    #[serde(default)]
    stages: Vec<SavedStage>,
    #[serde(default)]
    failures: Vec<SavedFailure>,
}

#[derive(Deserialize)]
struct SavedStage {
    #[serde(default)]
    stage: String,
    provider: Option<String>,
    model: Option<String>,
    duration_ms: Option<u64>,
}

#[derive(Deserialize)]
struct SavedFailure {
    #[serde(default)]
    stage: String,
    #[serde(default)]
    message: String,
}

fn query_speed(db: &Db, range: &DateRange, context_id: Option<i64>) -> Result<InsightsSpeed> {
    let payloads: Vec<String> = {
        let conn = lock_conn(db)?;
        let mut stmt = conn.prepare(&format!(
            "SELECT l.payload FROM transcriptions t JOIN dictation_logs l ON l.transcription_id = t.id
              WHERE {IN_RANGE} ORDER BY t.id DESC LIMIT {LOG_LIMIT}"
        ))?;
        let rows = stmt.query_map(
            params![
                range.start_day.to_string(),
                range.end_day.to_string(),
                context_id
            ],
            |r| r.get(0),
        )?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut speed = InsightsSpeed {
        waits: vec![0; WAIT_BUCKETS],
        ..Default::default()
    };
    let mut waits = Vec::with_capacity(payloads.len());
    let mut by_model: HashMap<(String, String, String), Vec<u64>> = HashMap::new();
    for payload in &payloads {
        // An unreadable log is a missing measurement, not a reason to lose the page.
        let Ok(log) = serde_json::from_str::<SavedLog>(payload) else {
            continue;
        };
        speed.measured += 1;
        if let Some(total) = log.total_ms {
            waits.push(total);
            speed.waits[((total / WAIT_BUCKET_MS) as usize).min(WAIT_BUCKETS - 1)] += 1;
        }
        let fallback = log
            .failures
            .iter()
            .any(|f| f.message.contains("fallback was used"));
        let insert_failed = log.failures.iter().any(|f| f.stage == "injection");
        let cleanup_failed = log
            .failures
            .iter()
            .any(|f| f.stage == "cleanup" && f.message.contains("unavailable"));
        speed.fallbacks += i64::from(fallback);
        speed.insert_failures += i64::from(insert_failed);
        speed.cleanup_failures += i64::from(cleanup_failed);
        speed.smooth += i64::from(log.failures.is_empty());
        for stage in log.stages {
            let (Some(ms), Some(model)) = (stage.duration_ms, stage.model) else {
                continue;
            };
            if stage.stage != "transcription" && stage.stage != "cleanup" {
                continue;
            }
            // A failed first attempt is part of the stage's time, so it says nothing about the model that answered.
            if log.failures.iter().any(|f| f.stage == stage.stage) {
                continue;
            }
            by_model
                .entry((stage.stage, stage.provider.unwrap_or_default(), model))
                .or_default()
                .push(ms);
        }
    }
    (speed.median_ms, speed.p90_ms) = median_and_p90(&mut waits);
    speed.models = by_model
        .into_iter()
        .map(|((task, provider, model), mut times)| {
            let (median_ms, p90_ms) = median_and_p90(&mut times);
            InsightsModelSpeed {
                task,
                provider,
                model,
                dictations: times.len() as i64,
                median_ms,
                p90_ms,
            }
        })
        .collect();
    // Transcription first, as it runs, then the models used most.
    speed.models.sort_by(|a, b| {
        b.task
            .cmp(&a.task)
            .then(b.dictations.cmp(&a.dictations))
            .then_with(|| a.model.cmp(&b.model))
    });
    Ok(speed)
}

fn median_and_p90(times: &mut [u64]) -> (i64, i64) {
    if times.is_empty() {
        return (0, 0);
    }
    times.sort_unstable();
    let at = |fraction: f64| times[((times.len() - 1) as f64 * fraction).round() as usize] as i64;
    (at(0.5), at(0.9))
}

#[cfg(test)]
mod tests;
