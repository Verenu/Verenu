//! The number of all-time words, the same on every synced device.
//!
//! Every device counts the words dictated on it. A device adds up its own counter and those of
//! the others, and takes off the words of each dictation somebody deleted.
//!
//! Only the device itself changes its counter. The number normally grows, so of two values the
//! higher one is newer. When a device lowers it, it also raises `epoch`, and a value from a
//! later epoch wins whatever its size. Versions from before this have no epoch, which counts as 0.
//!
//! Deleted dictations are kept as their ID and number of words, so that a delete on two devices,
//! or one that arrives twice or late, counts once. Cleanup by the history setting is no delete.

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};

use super::CachedStatements as _;

/// The log entry for a dictation that a person deleted.
pub(crate) const USER_DELETED: &str = "user_deleted_transcription";
/// The words of such a dictation.
pub(crate) const DELETED_WORDS: &str = "deleted_words";

pub(super) fn ensure_schema(conn: &Connection) -> Result<()> {
    super::schema::ensure_table_column(conn, "lifetime_stats", "epoch", "ALTER TABLE lifetime_stats ADD COLUMN epoch INTEGER NOT NULL DEFAULT 1;")?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS device_word_counters (
           device_id TEXT PRIMARY KEY, epoch INTEGER NOT NULL, total_words INTEGER NOT NULL, dictionary_fixes INTEGER NOT NULL) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS deleted_words (uuid TEXT PRIMARY KEY, words INTEGER NOT NULL, turn INTEGER NOT NULL DEFAULT 1) WITHOUT ROWID;
         CREATE TABLE IF NOT EXISTS backup_imported_history (uuid TEXT PRIMARY KEY);",
    )?;
    let current: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='view' AND name='all_time_counts') AND EXISTS(SELECT 1 FROM sqlite_master WHERE type='view' AND name='combined_device_counters' AND sql LIKE '%device_word_counters%')", [], |r| r.get(0))?;
    if current { return Ok(()); }
    conn.execute_batch(
        "DROP VIEW IF EXISTS all_time_counts;
         DROP VIEW IF EXISTS combined_device_counters;
         CREATE VIEW combined_device_counters AS
           SELECT device_id, total_words, dictionary_fixes, epoch FROM device_word_counters
           UNION ALL
           SELECT device_id, MAX(total_words), MAX(dictionary_fixes), 0
             FROM (SELECT device_id, total_words, dictionary_fixes FROM sync_remote_stats
                   UNION ALL SELECT device_id, total_words, dictionary_fixes FROM backup_device_counters)
            WHERE device_id NOT IN (SELECT device_id FROM device_word_counters)
            GROUP BY device_id;
         CREATE VIEW all_time_counts AS
           SELECT MAX(0, COALESCE((SELECT total_words FROM lifetime_stats WHERE id = 1), 0)
                    + COALESCE((SELECT SUM(total_words) FROM combined_device_counters), 0)
                    - COALESCE((SELECT SUM(words) FROM deleted_words), 0)) AS total_words,
                  COALESCE((SELECT dictionary_fixes FROM lifetime_stats WHERE id = 1), 0)
                    + COALESCE((SELECT SUM(dictionary_fixes) FROM combined_device_counters), 0) AS dictionary_fixes;",
    )?;
    Ok(())
}

pub(super) fn all_time_words(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT total_words FROM all_time_counts", [], |r| r.get(0))?)
}

/// The counter of one device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordCounter { pub device_id: String, pub epoch: i64, pub total_words: i64, pub dictionary_fixes: i64 }

pub(crate) fn own_counter(conn: &Connection, device_id: &str) -> Result<WordCounter> {
    let (epoch, total_words, dictionary_fixes) = conn.query_row("SELECT epoch, total_words, dictionary_fixes FROM lifetime_stats WHERE id=1", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?.unwrap_or((1, 0, 0));
    Ok(WordCounter { device_id: device_id.into(), epoch, total_words, dictionary_fixes })
}

pub(crate) fn other_counters(conn: &Connection) -> Result<Vec<WordCounter>> {
    let mut rows = conn.prepare("SELECT device_id, epoch, total_words, dictionary_fixes FROM combined_device_counters ORDER BY device_id")?;
    let rows = rows.query_map([], |r| Ok(WordCounter { device_id: r.get(0)?, epoch: r.get(1)?, total_words: r.get(2)?, dictionary_fixes: r.get(3)? }))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Takes over a counter with an epoch if it is newer than the one here. `own` is this device: the
/// others only know a newer number of its own after it went back to older data.
pub(crate) fn merge_counter(conn: &Connection, own: Option<&str>, counter: &WordCounter) -> Result<()> {
    if counter.epoch <= 0 || counter.device_id.is_empty() || counter.total_words < 0 || counter.dictionary_fixes < 0 { return Ok(()); }
    let (table, key) = if own == Some(counter.device_id.as_str()) {
        conn.execute_cached("INSERT OR IGNORE INTO lifetime_stats(id) VALUES (1)", [])?;
        ("lifetime_stats", "id=1 AND ?1=?1")
    } else {
        conn.execute_cached("INSERT OR IGNORE INTO device_word_counters(device_id, epoch, total_words, dictionary_fixes) VALUES (?1,0,0,0)", [&counter.device_id])?;
        ("device_word_counters", "device_id=?1")
    };
    conn.execute_cached(&format!("UPDATE {table} SET
        total_words=CASE WHEN ?2>epoch THEN ?3 ELSE MAX(total_words,?3) END,
        dictionary_fixes=CASE WHEN ?2>epoch THEN ?4 ELSE MAX(dictionary_fixes,?4) END,
        epoch=?2 WHERE {key} AND ?2>=epoch"), params![counter.device_id, counter.epoch, counter.total_words, counter.dictionary_fixes])?;
    Ok(())
}

/// How often a dictation was deleted and restored, and the words that are off the total now.
/// An odd turn is a delete. An even one is a restore, and takes nothing off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Deleted { pub turn: i64, pub words: i64 }

pub(crate) fn deleted(conn: &Connection, uuid: &str) -> Result<Option<Deleted>> {
    Ok(conn.query_row_cached("SELECT turn, words FROM deleted_words WHERE uuid=?1", [uuid], |r| Ok(Deleted { turn: r.get(0)?, words: r.get(1)? })).optional()?)
}

/// The later turn wins. In the same one the smaller number does, because a repair only lowers it.
/// Returns whether anything changed.
pub(crate) fn merge_deleted(conn: &Connection, uuid: &str, new: Deleted) -> Result<bool> {
    anyhow::ensure!(new.turn > 0 && new.words >= 0 && (new.turn % 2 == 1 || new.words == 0), "Invalid number of deleted words");
    Ok(conn.execute_cached("INSERT INTO deleted_words(uuid, words, turn) VALUES (?1,?2,?3) ON CONFLICT DO UPDATE SET words=excluded.words, turn=excluded.turn
        WHERE excluded.turn>turn OR (excluded.turn=turn AND excluded.words<words)", params![uuid, new.words, new.turn])? > 0)
}

/// The words of a dictation as they are counted here, also after its text was cleaned up.
pub(crate) fn words_of(conn: &Connection, uuid: &str) -> Result<Option<i64>> {
    Ok(conn.query_row_cached("SELECT words FROM transcriptions WHERE uuid=?1 UNION ALL SELECT words FROM transcription_receipts WHERE uuid=?1 LIMIT 1", [uuid], |r| r.get(0)).optional()?)
}

/// Adds an entry to the change log as something that happened on this device.
fn log(conn: &Connection, table: &str, uuid: &str, op: &str) -> Result<()> {
    conn.execute_cached("INSERT INTO sync_log(table_name, row_uuid, op, ts_ms, origin, origin_seq)
        SELECT ?1, ?2, ?3, CAST((julianday('now') - 2440587.5) * 86400000 AS INTEGER), uuid, COALESCE((SELECT MAX(origin_seq) FROM sync_log WHERE origin=sync_identity.uuid),0)+1 FROM sync_identity", params![table, uuid, op])?;
    Ok(())
}

/// A person deletes this dictation. Call it while the dictation is still there.
pub(crate) fn note_user_delete(conn: &Connection, uuid: &str) -> Result<()> {
    if let Some(words) = words_of(conn, uuid)? {
        let turn = deleted(conn, uuid)?.map_or(1, |last| last.turn + 1 - last.turn % 2);
        // The words go first, so that the other device knows them when it hears of the delete.
        if merge_deleted(conn, uuid, Deleted { turn, words })? { log(conn, DELETED_WORDS, uuid, "upsert")?; }
    }
    log(conn, USER_DELETED, uuid, "delete")
}

/// A delete from a version that does not say how many words it was. Whoever knows tells the others.
pub(crate) fn note_words_of_deleted(conn: &Connection, uuid: &str, words: i64) -> Result<()> {
    if deleted(conn, uuid)?.is_none() && words >= 0 && merge_deleted(conn, uuid, Deleted { turn: 1, words })? { log(conn, DELETED_WORDS, uuid, "upsert")?; }
    Ok(())
}

/// A backup brought a deleted dictation back.
pub(crate) fn note_restored(conn: &Connection, uuid: &str) -> Result<()> {
    if let Some(last) = deleted(conn, uuid)?.filter(|last| last.turn % 2 == 1) {
        if merge_deleted(conn, uuid, Deleted { turn: last.turn + 1, words: 0 })? { log(conn, DELETED_WORDS, uuid, "upsert")?; }
    }
    Ok(())
}

/// The same from a backup, which the other devices have not seen.
pub(crate) fn import_deleted(conn: &Connection, uuid: &str, new: Deleted) -> Result<()> {
    if merge_deleted(conn, uuid, new)? { log(conn, DELETED_WORDS, uuid, "upsert")?; }
    Ok(())
}

pub(crate) fn is_user_deleted(conn: &Connection, uuid: &str) -> Result<bool> {
    Ok(conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM sync_log WHERE table_name=?1 AND row_uuid=?2)", params![USER_DELETED, uuid], |r| r.get(0))?)
}

/// Takes a deleted dictation out of the daily numbers when its text was cleaned up before. The
/// triggers on `transcriptions` do this for one that is still there.
pub(crate) fn forget_receipt(conn: &Connection, uuid: &str) -> Result<()> {
    type Receipt = (String, i64, Option<String>, i64, i64, i64, bool, bool);
    let receipt: Option<Receipt> = conn.query_row_cached(
        "SELECT day, hour, CASE WHEN EXISTS(SELECT 1 FROM pending_transcription_contexts p WHERE p.transcription_uuid=r.uuid) THEN NULL ELSE context_uuid END,
                words, COALESCE(spoken_words, words), duration_ms, counted, NOT EXISTS(SELECT 1 FROM backup_held_hourly_receipts h WHERE h.uuid=r.uuid)
           FROM transcription_receipts r WHERE uuid=?1 AND NOT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1)", [uuid],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?))).optional()?;
    let Some((day, hour, context, words, spoken, duration, counted, hourly)) = receipt else { return Ok(()) };
    if counted {
        let timed = duration > 0 && spoken > 0;
        let (wpm, count) = if timed { (spoken as f64 * 60_000.0 / duration as f64, 1) } else { (0.0, 0) };
        let lower = "SET total_words=MAX(0,total_words-?1), total_transcriptions=total_transcriptions-1, speaking_ms=MAX(0,speaking_ms-?2), wpm_sum=MAX(0,wpm_sum-?3), wpm_count=MAX(0,wpm_count-?4) WHERE day=?5";
        let scope = context.as_deref().unwrap_or("unscoped");
        conn.execute_cached(&format!("UPDATE transcription_daily_stats {lower}"), params![words, duration, wpm, count, day])?;
        conn.execute_cached(&format!("UPDATE transcription_context_daily_stats {lower} AND context_uuid=?6"), params![words, duration, wpm, count, day, scope])?;
        conn.execute_cached("DELETE FROM transcription_daily_stats WHERE day=?1 AND total_transcriptions<=0", [&day])?;
        conn.execute_cached("DELETE FROM transcription_context_daily_stats WHERE day=?1 AND total_transcriptions<=0", [&day])?;
        conn.execute_cached("UPDATE lifetime_stats SET wpm_sum=MAX(0,wpm_sum-?1), wpm_count=MAX(0,wpm_count-?2) WHERE id=1", params![wpm, count])?;
        if hourly {
            conn.execute_cached("UPDATE transcription_hourly_stats SET total_words=MAX(0,total_words-?1) WHERE day=?2 AND hour=?3 AND context_id=COALESCE((SELECT id FROM contexts WHERE uuid=?4),0)", params![words, day, hour, context])?;
            conn.execute_cached("DELETE FROM transcription_hourly_stats WHERE day=?1 AND hour=?2 AND total_words<=0", params![day, hour])?;
        }
    }
    conn.execute_cached("DELETE FROM transcription_receipts WHERE uuid=?1", [uuid])?;
    Ok(())
}
