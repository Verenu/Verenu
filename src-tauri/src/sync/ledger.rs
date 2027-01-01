//! What two linked devices have of each other, kept in the database.
//!
//! The receiver decides what it still needs: its [`Position`] is saved in the same
//! transaction as the changes it covers, so a crash or a cut cannot lose or repeat one.
//! The sender walks its change log from there. The log keeps the newest entry of every
//! row, deletes included, so any earlier position can be continued.

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::compat;
use super::engine::{self, ApplySummary, SyncHost};
use super::protocol::SyncOp;
use super::store::LogEntry;
use crate::data::db::{self, CachedStatements as _};

/// Work that can wait: the first exchange, or everything missed while offline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backfill {
    /// Covers log entries after `low` up to and including `high`.
    pub low: i64,
    pub high: i64,
    /// Everything before this place in the sending order has arrived.
    pub rank: u8,
    pub seq: i64,
}

/// How much of another device's log has arrived here.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position { pub live: i64, pub backfill: Option<Backfill>, #[serde(default)] pub order: u32 }

/// Raise this when the sending order of a backfill changes. One that was cut short then
/// starts again, because its place no longer means the same.
const ORDER: u32 = 1;

/// A value both devices hold one copy of, such as a setting or a word count.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item { pub key: String, pub ts_ms: i64, pub origin: String, pub value: serde_json::Value }

impl Item {
    fn hash(&self) -> i64 {
        let digest = Sha256::digest(serde_json::json!([self.key, self.ts_ms, self.origin, self.value]).to_string());
        i64::from_le_bytes(digest[..8].try_into().expect("eight bytes"))
    }
}

pub(crate) fn ensure_schema(conn: &Connection) -> Result<()> {
    conn.execute_batch("
        CREATE TABLE IF NOT EXISTS sync_known_items (
          device_uuid TEXT NOT NULL, item TEXT NOT NULL, sent INTEGER, got INTEGER,
          PRIMARY KEY(device_uuid, item)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS sync_waiting (
          table_name TEXT NOT NULL, row_uuid TEXT NOT NULL, op TEXT NOT NULL,
          PRIMARY KEY(table_name, row_uuid)) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS sync_shapes (
          id INTEGER PRIMARY KEY AUTOINCREMENT,
          device_uuid TEXT NOT NULL, table_name TEXT NOT NULL, row_uuid TEXT NOT NULL,
          hash INTEGER NOT NULL, payload TEXT NOT NULL, seq INTEGER NOT NULL DEFAULT 0, sent_in INTEGER);
        CREATE UNIQUE INDEX IF NOT EXISTS sync_shapes_row ON sync_shapes(device_uuid, table_name, row_uuid, hash);
        CREATE TABLE IF NOT EXISTS sync_wanted (
          device_uuid TEXT NOT NULL, table_name TEXT NOT NULL, row_uuid TEXT NOT NULL,
          PRIMARY KEY(device_uuid, table_name, row_uuid)) WITHOUT ROWID;")?;
    Ok(())
}

/// Forgets everything about what a device has, for a new pairing.
pub fn forget(conn: &Connection, peer: &str) -> Result<()> {
    conn.execute("UPDATE sync_peers SET position=NULL, cache_position=0, catch_up=NULL WHERE device_uuid=?1", [peer])?;
    conn.execute("DELETE FROM sync_known_items WHERE device_uuid=?1", [peer])?;
    forget_shapes(conn, peer)?;
    conn.execute("UPDATE sync_log SET known_by=NULL WHERE instr(known_by, ?1) > 0", [tag(peer)])?;
    Ok(())
}

/// Short name of a device in `sync_log.known_by`, the devices that have an entry's version.
pub(super) fn tag(device: &str) -> &str { device.get(..8).unwrap_or(device) }

pub fn position(conn: &Connection, peer: &str) -> Result<Position> {
    let (saved, cursor): (Option<String>, i64) = conn.query_row(
        "SELECT position, recv_cursor FROM sync_peers WHERE device_uuid=?1", [peer], |r| Ok((r.get(0)?, r.get(1)?))).optional()?.unwrap_or_default();
    let mut position: Position = saved.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    // A session in the older format may have gone further since.
    if cursor > position.live { position.live = cursor; }
    if position.backfill.is_some_and(|backfill| cursor >= backfill.high) { position.backfill = None; }
    if position.order != ORDER { position.backfill = position.backfill.map(|backfill| Backfill::new(backfill.low, backfill.high)); }
    position.order = ORDER;
    Ok(position)
}

pub fn save_position(conn: &Connection, peer: &str, position: &Position) -> Result<()> {
    conn.execute_cached("UPDATE sync_peers SET position=?2, recv_cursor=MAX(recv_cursor, ?3) WHERE device_uuid=?1",
        params![peer, serde_json::to_string(position)?, if position.backfill.is_none() { position.live } else { 0 }])?;
    Ok(())
}

/// The other device lost part of its data, for example by restoring a backup. Its log
/// numbers start over, and what it once sent may be missing there.
pub fn start_over(conn: &Connection, peer: &str, still_has: i64) -> Result<()> {
    conn.execute("UPDATE sync_peers SET position=NULL, recv_cursor=0, cache_position=0 WHERE device_uuid=?1", [peer])?;
    conn.execute("DELETE FROM sync_known_items WHERE device_uuid=?1", [peer])?;
    forget_shapes(conn, peer)?;
    super::introductions::tell_again(conn, peer)?;
    conn.execute("UPDATE sync_log SET known_by=NULL WHERE seq > ?2 AND instr(known_by, ?1) > 0", params![tag(peer), still_has])?;
    Ok(())
}

pub fn log_head(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row_cached("SELECT COALESCE((SELECT seq FROM sqlite_sequence WHERE name='sync_log'),0)", [], |r| r.get(0))?)
}

pub(super) const CACHE: &str = "('cleanup_cache','cleanup_cache_rejection')";
const HISTORY: &str = "('transcriptions','held_transcriptions','held_hourly_transcriptions','api_calls','held_api_calls','transcription_receipts','call_receipts')";
/// Rows arrive before the rows that refer to them.
const LIBRARY: [&str; 13] = ["dictionary", "snippets", "contexts", "context_sub_apps", "vocabulary_identity_links",
    "vocabulary_membership_dots", "vocabulary_expiration_events", "vocabulary_correction_versions", "vocabulary_correction_decisions",
    "dictionary_corrections", "vocabulary_expiration_usage", "vocabulary_expiration_marks", "vocabulary_review_payloads"];
const REST: u8 = LIBRARY.len() as u8;
const HISTORY_DELETES: u8 = REST + 1;
const HISTORY_ROWS: u8 = REST + 2;
const DONE: u8 = REST + 3;

/// The part of a backfill that a log entry belongs to.
fn rank_of(table: &str, op: &str, history: bool) -> u8 {
    match (history, op) {
        (true, "upsert") => HISTORY_ROWS,
        (true, "delete") => HISTORY_DELETES,
        _ if table == "user_deleted_transcription" || table == "deleted_words" => HISTORY_DELETES,
        (_, "upsert") => LIBRARY.iter().position(|name| *name == table).map_or(REST, |rank| rank as u8),
        _ => REST,
    }
}

fn entry_from(r: &rusqlite::Row) -> rusqlite::Result<LogEntry> {
    Ok(LogEntry { seq: r.get(0)?, table_name: r.get(1)?, row_uuid: r.get(2)?, op: r.get(3)?, ts_ms: r.get(4)?, origin: r.get(5)?, origin_seq: r.get(6)? })
}

/// Log entries for one device that it does not have yet and that nothing newer replaces.
fn entries(conn: &Connection, peer: &str, filter: &str, order: &str, from: i64, to: i64, limit: usize) -> Result<Vec<LogEntry>> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT seq, table_name, row_uuid, op, ts_ms, origin, origin_seq FROM sync_log AS entry
         WHERE seq > ?1 AND seq <= ?2 AND {filter} AND (known_by IS NULL OR instr(known_by, ?3) = 0)
           AND NOT EXISTS (SELECT 1 FROM sync_log AS newer WHERE newer.table_name = entry.table_name
                             AND newer.row_uuid = entry.row_uuid AND newer.seq > entry.seq)
         ORDER BY {order} LIMIT ?4"))?;
    let rows = statement.query_map(params![from, to, tag(peer), limit as i64], entry_from)?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn resolve(conn: &Connection, entries: Vec<LogEntry>) -> Result<Vec<SyncOp>> {
    let mut ops = Vec::with_capacity(entries.len());
    for entry in entries { ops.extend(engine::resolve_entry(conn, entry)?); }
    Ok(ops)
}

/// How many changes wait after `from`, counting no further than `most`.
pub fn waiting_for(conn: &Connection, peer: &str, from: i64, most: usize) -> Result<usize> {
    Ok(entries(conn, peer, &format!("table_name NOT IN {CACHE}"), "seq", from, i64::MAX, most)?.len())
}

/// Rows that changed again after `sent`, of those in `before` and those with an entry after `from`
/// and up to both `up_to` and `sent`.
pub fn changed_again(conn: &Connection, peer: &str, from: i64, up_to: i64, sent: i64, before: &[(String, String)]) -> Result<Vec<(String, String)>> {
    let again = "EXISTS(SELECT 1 FROM sync_log AS newer WHERE newer.table_name = ?1 AND newer.row_uuid = ?2 AND newer.seq > ?3 AND (newer.known_by IS NULL OR instr(newer.known_by, ?4) = 0))";
    let mut rows = Vec::new();
    for (table, row) in before {
        if conn.query_row_cached(&format!("SELECT {again}"), params![table, row, sent, tag(peer)], |r| r.get(0))? { rows.push((table.clone(), row.clone())); }
    }
    let again = again.replace("?1", "entry.table_name").replace("?2", "entry.row_uuid");
    let mut statement = conn.prepare_cached(&format!("SELECT DISTINCT table_name, row_uuid FROM sync_log AS entry WHERE seq > ?1 AND seq <= ?2 AND table_name NOT IN {CACHE} AND {again}"))?;
    for row in statement.query_map(params![from, up_to.min(sent), sent, tag(peer)], |r| Ok((r.get(0)?, r.get(1)?)))? {
        let row = row?;
        if !rows.contains(&row) { rows.push(row); }
    }
    Ok(rows)
}

/// The next changes in the order they were made, and the position they reach.
pub fn changes(conn: &Connection, peer: &str, from: i64, limit: usize) -> Result<(Vec<SyncOp>, i64)> {
    let _reuse = db::StatementReuse::new(conn);
    let head = log_head(conn)?;
    let found = entries(conn, peer, &format!("table_name NOT IN {CACHE}"), "seq", from, head, limit)?;
    let to = if found.len() < limit { head } else { found.last().map_or(head, |entry| entry.seq) };
    Ok((resolve(conn, found)?, to))
}

impl Backfill {
    pub fn new(low: i64, high: i64) -> Self { Self { low, high, rank: 0, seq: low } }
    pub fn done(&self) -> bool { self.rank >= DONE }

    /// How many changes [`Self::next`] still has. Steps through the log and keeps nothing.
    pub fn left(&self, conn: &Connection, peer: &str) -> Result<u32> {
        let mut statement = conn.prepare_cached(&format!(
            "SELECT seq, table_name, op, table_name IN {HISTORY} FROM sync_log AS entry
             WHERE seq > ?1 AND seq <= ?2 AND table_name NOT IN {CACHE} AND (known_by IS NULL OR instr(known_by, ?3) = 0)
               AND NOT EXISTS (SELECT 1 FROM sync_log AS newer WHERE newer.table_name = entry.table_name
                                 AND newer.row_uuid = entry.row_uuid AND newer.seq > entry.seq)"))?;
        let mut rows = statement.query(params![self.low, self.high, tag(peer)])?;
        let mut left = 0;
        while let Some(row) = rows.next()? {
            let seq: i64 = row.get(0)?;
            let rank = rank_of(row.get_ref(1)?.as_str()?, row.get_ref(2)?.as_str()?, row.get(3)?);
            let waits = match rank.cmp(&self.rank) {
                std::cmp::Ordering::Less => false,
                std::cmp::Ordering::Equal => if rank == HISTORY_ROWS && self.seq != self.low { seq < self.seq } else { seq > self.seq },
                std::cmp::Ordering::Greater => true,
            };
            left += u32::from(waits);
        }
        Ok(left)
    }

    /// The library first, then history from the newest dictation back.
    pub fn next(&mut self, conn: &Connection, peer: &str, limit: usize) -> Result<Vec<SyncOp>> {
        let _reuse = db::StatementReuse::new(conn);
        let mut ops = Vec::new();
        while ops.len() < limit && !self.done() {
            let limit = limit - ops.len();
            let first = self.seq == self.low;
            let mut found = match self.rank {
                HISTORY_ROWS => {
                    let from = if first { self.high } else { self.seq - 1 };
                    // `+` keeps SQLite from collecting and sorting the whole history for every page.
                    let filter = format!("op='upsert' AND +table_name IN {HISTORY}");
                    let mut found = entries(conn, peer, &filter, "seq DESC", self.low, from, limit)?;
                    // A dictation is logged just before its provider calls. Keep them together.
                    while found.len() >= limit && found.last().is_some_and(|entry| !entry.table_name.ends_with("transcriptions")) {
                        let next = entries(conn, peer, &filter, "seq DESC", self.low, found.last().map_or(0, |entry| entry.seq - 1), 1)?;
                        if next.is_empty() || found.len() > limit + 16 { break; }
                        found.extend(next);
                    }
                    found
                }
                HISTORY_DELETES => entries(conn, peer, &format!("table_name NOT IN {CACHE} AND (table_name IN ('user_deleted_transcription','deleted_words') OR (op='delete' AND table_name IN {HISTORY}))"), "seq", self.seq, self.high, limit)?,
                REST => entries(conn, peer, &format!("table_name NOT IN {CACHE} AND table_name NOT IN {HISTORY} AND table_name NOT IN ('user_deleted_transcription','deleted_words') AND NOT (op='upsert' AND table_name IN ('{}'))", LIBRARY.join("','")), "seq", self.seq, self.high, limit)?,
                rank => {
                    let table = LIBRARY[usize::from(rank)];
                    if table == "contexts" && first && self.low == 0 { ops.extend(engine::unedited_everywhere(conn)?); }
                    // `+seq` makes SQLite use the table index and sort its few rows.
                    entries(conn, peer, &format!("op='upsert' AND table_name='{table}'"), "+seq", self.seq, self.high, limit)?
                }
            };
            if let Some(last) = found.last() { self.seq = last.seq; }
            if found.len() < limit { self.rank += 1; self.seq = self.low; }
            // Newest first between messages, oldest first inside one, so calls follow their dictation.
            if found.first().zip(found.last()).is_some_and(|(first, last)| first.seq > last.seq) { found.reverse(); }
            ops.extend(resolve(conn, found)?);
        }
        Ok(ops)
    }
}

/// Changes to the cleanup cache, which only travel over fast links.
pub fn cache_changes(conn: &Connection, peer: &str, from: i64, limit: usize) -> Result<(Vec<SyncOp>, i64)> {
    let _reuse = db::StatementReuse::new(conn);
    let head = log_head(conn)?;
    let found = entries(conn, peer, &format!("table_name IN {CACHE}"), "seq", from, head, limit)?;
    let to = if found.len() < limit { head } else { found.last().map_or(head, |entry| entry.seq) };
    let enabled = db::cleanup_cache_enabled_conn(conn)?;
    let mut ops = resolve(conn, found)?;
    ops.retain(|op| op.table != "cleanup_cache" || op.is_delete() || (enabled && op.payload.is_some()));
    Ok((ops, to))
}

pub fn cache_position(conn: &Connection, peer: &str) -> Result<i64> {
    Ok(conn.query_row_cached("SELECT cache_position FROM sync_peers WHERE device_uuid=?1", [peer], |r| r.get(0)).optional()?.unwrap_or(0))
}

pub fn save_cache_position(conn: &Connection, peer: &str, position: i64) -> Result<()> {
    conn.execute_cached("UPDATE sync_peers SET cache_position=MAX(cache_position, ?2) WHERE device_uuid=?1", params![peer, position])?;
    Ok(())
}

/// Applies received changes and notes who already has them. Call it in a transaction
/// together with [`save_position`].
pub fn apply(conn: &Connection, host: &dyn SyncHost, peer: &str, ops: Vec<SyncOp>) -> Result<ApplySummary> {
    if ops.is_empty() { return Ok(ApplySummary::default()); }
    let _reuse = db::StatementReuse::new(conn);
    let days = host.history_retention_days();
    let before = log_head(conn)?;
    let ops = engine::resolve_context_targets_in_ops(host, ops);
    let mut summary = engine::apply_received(conn, &ops, days)?;
    if summary.deferred {
        // Something refers to a row that has not arrived. Keep exactly those changes.
        summary.deferred = false;
        for op in &ops {
            if engine::apply_received(conn, std::slice::from_ref(op), days)?.deferred {
                // Another device may have sent a newer version of the row that waits as well.
                let waits: Option<String> = conn.query_row_cached("SELECT op FROM sync_waiting WHERE table_name=?1 AND row_uuid=?2", [&op.table, &op.row_uuid], |r| r.get(0)).optional()?;
                if waits.and_then(|waits| serde_json::from_str::<SyncOp>(&waits).ok()).is_some_and(|waits| waits.stamp() > op.stamp()) { continue; }
                conn.execute_cached("INSERT OR REPLACE INTO sync_waiting(table_name,row_uuid,op) VALUES (?1,?2,?3)", params![op.table, op.row_uuid, serde_json::to_string(op)?])?;
            }
        }
    }
    if summary.applied > 0 { summary.merge(retry_waiting(conn, days)?); }
    note_known(conn, peer, &ops, before)?;
    Ok(summary)
}

fn retry_waiting(conn: &Connection, days: Option<i64>) -> Result<ApplySummary> {
    let mut summary = ApplySummary::default();
    loop {
        let waiting = conn.prepare_cached("SELECT op FROM sync_waiting")?.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut progress = false;
        for op in waiting {
            let op: SyncOp = serde_json::from_str(&op)?;
            let mut applied = engine::apply_received(conn, std::slice::from_ref(&op), days)?;
            if applied.deferred { continue; }
            conn.execute_cached("DELETE FROM sync_waiting WHERE table_name=?1 AND row_uuid=?2", params![op.table, op.row_uuid])?;
            progress |= applied.applied > 0;
            applied.deferred = false;
            summary.merge(applied);
        }
        if !progress { return Ok(summary); }
    }
}

/// The sender has what it sent, and so has the device that made the change.
fn note_known(conn: &Connection, peer: &str, ops: &[SyncOp], before: i64) -> Result<()> {
    let everywhere: Option<String> = conn.query_row_cached("SELECT uuid FROM contexts WHERE is_everywhere=1", [], |r| r.get(0)).optional()?;
    let peer_knows_everywhere = known_item(conn, peer, EVERYWHERE)?.0.is_some();
    let mut statement = conn.prepare_cached(
        "UPDATE sync_log SET known_by=COALESCE(known_by,'')||?1
         WHERE seq=(SELECT MAX(seq) FROM sync_log WHERE table_name=?2 AND row_uuid=?3) AND ts_ms=?4 AND origin=?5 AND origin_seq=?6
           AND (known_by IS NULL OR instr(known_by, ?1)=0)")?;
    for op in ops {
        let mut rows = vec![op.row_uuid.as_str()];
        // Every device has its own identifier for Everywhere and relays changes under it.
        // That copy only matters until the other device has learned the identifier.
        if op.table == "contexts" && peer_knows_everywhere { rows.extend(everywhere.as_deref().filter(|uuid| *uuid != op.row_uuid)); }
        for row in rows {
            for device in [peer, op.origin.as_str()] {
                if device.is_empty() || (device != peer && log_head(conn)? == before) { continue; }
                statement.execute(params![tag(device), op.table, row, op.ts_ms, op.origin, op.origin_seq])?;
            }
        }
    }
    Ok(())
}

/// Notes that the other device has been told this device's identifier for Everywhere.
const EVERYWHERE: &str = "everywhere";

/// `sent` are Contexts the other device has confirmed.
pub fn note_everywhere(conn: &Connection, peer: &str, sent: &[String]) -> Result<()> {
    for uuid in sent {
        conn.execute_cached("INSERT INTO sync_known_items(device_uuid,item,sent) SELECT ?1,?2,1 FROM contexts WHERE uuid=?3 AND is_everywhere=1 ON CONFLICT DO UPDATE SET sent=1", [peer, EVERYWHERE, uuid])?;
    }
    Ok(())
}

fn known_item(conn: &Connection, peer: &str, item: &str) -> Result<(Option<i64>, Option<i64>)> {
    Ok(conn.query_row_cached("SELECT sent, got FROM sync_known_items WHERE device_uuid=?1 AND item=?2", [peer, item], |r| Ok((r.get(0)?, r.get(1)?))).optional()?.unwrap_or_default())
}

/// Items the other device has not been sent and did not send itself.
pub fn new_items(conn: &Connection, peer: &str, items: Vec<Item>) -> Result<Vec<Item>> {
    let mut fresh = Vec::new();
    for item in items {
        let hash = Some(item.hash());
        let (sent, got) = known_item(conn, peer, &item.key)?;
        if sent != hash && got != hash { fresh.push(item); }
    }
    Ok(fresh)
}

pub fn note_sent(conn: &Connection, peer: &str, items: &[Item]) -> Result<()> {
    for item in items {
        conn.execute_cached("INSERT INTO sync_known_items(device_uuid,item,sent) VALUES (?1,?2,?3) ON CONFLICT DO UPDATE SET sent=excluded.sent", params![peer, item.key, item.hash()])?;
    }
    Ok(())
}

pub fn note_got(conn: &Connection, peer: &str, items: &[Item]) -> Result<()> {
    for item in items {
        conn.execute_cached("INSERT INTO sync_known_items(device_uuid,item,got) VALUES (?1,?2,?3) ON CONFLICT DO UPDATE SET got=excluded.got", params![peer, item.key, item.hash()])?;
    }
    Ok(())
}

/// Fingerprints of the items sent to and received from a device. The two devices hold the
/// same pair the other way round unless one of them lost something.
pub fn item_digests(conn: &Connection, peer: &str) -> Result<(u32, u32)> {
    let digest = |column: &str| -> Result<u32> {
        let mut hash = Sha256::new();
        let mut any = false;
        let mut statement = conn.prepare_cached(&format!("SELECT item, {column} FROM sync_known_items WHERE device_uuid=?1 AND {column} IS NOT NULL AND item<>'{EVERYWHERE}' ORDER BY item"))?;
        let mut rows = statement.query([peer])?;
        while let Some(row) = rows.next()? {
            any = true;
            hash.update(row.get_ref(0)?.as_str()?.as_bytes());
            hash.update(row.get::<_, i64>(1)?.to_le_bytes());
        }
        Ok(if any { u32::from_le_bytes(hash.finalize()[..4].try_into().expect("four bytes")).max(1) } else { 0 })
    };
    Ok((digest("sent")?, digest("got")?))
}

pub fn forget_items(conn: &Connection, peer: &str) -> Result<()> {
    conn.execute("DELETE FROM sync_known_items WHERE device_uuid=?1 AND item<>?2", [peer, EVERYWHERE])?;
    Ok(())
}

/// Rows that can be large while an edit is small. For these, both devices keep the last
/// versions they exchanged, and an edit travels as the difference from one of them.
const SHAPED: [&str; 2] = ["contexts", "snippets"];
/// Versions kept of each row. Edits can cross, so the newest is not always the shared one.
const SHAPES: i64 = 3;

/// Dictations to train the compressor on before the first new one. Two hundred would save
/// another 3 bytes each and take a third longer.
const LESSON: i64 = 150;
/// Below this, a lesson costs more than it saves.
const SHORTEST_LESSON: usize = 8;

/// A moment before which both devices have the same dictations, as far as this one knows.
pub fn lesson_end(conn: &Connection, peer: &str) -> Result<Option<String>> {
    let (last_sync, sent): (Option<String>, i64) = conn.query_row("SELECT last_sync_at, send_cursor FROM sync_peers WHERE device_uuid=?1", [peer], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let Some(last_sync) = last_sync else { return Ok(None) };
    let unsent = entries(conn, peer, "table_name IN ('transcriptions','user_deleted_transcription')", "seq", sent, i64::MAX, 10_000)?;
    if unsent.iter().any(|entry| entry.op == "delete" || entry.table_name != "transcriptions") { return Ok(None); }
    let mut end = last_sync;
    let mut created = conn.prepare_cached("SELECT created_at FROM transcriptions WHERE uuid=?1")?;
    for entry in &unsent {
        if let Some(at) = created.query_row([&entry.row_uuid], |r| r.get::<_, String>(0)).optional()? { if at < end { end = at; } }
    }
    Ok(Some(end))
}

/// The newest dictations before `end`, oldest first, and a number that is the same on both
/// devices if they are.
pub fn lesson(conn: &Connection, end: &str) -> Result<Option<(Vec<SyncOp>, u32)>> {
    let _reuse = db::StatementReuse::new(conn);
    let mut rows = conn.prepare_cached("SELECT id, uuid FROM transcriptions WHERE created_at < ?1 AND uuid IS NOT NULL ORDER BY created_at DESC, uuid DESC LIMIT ?2")?
        .query_map(params![end, LESSON], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    if rows.len() < SHORTEST_LESSON { return Ok(None); }
    rows.reverse();
    // Each device has its own identifier for Everywhere.
    let everywhere: Option<String> = conn.query_row_cached("SELECT uuid FROM contexts WHERE is_everywhere=1", [], |r| r.get(0)).optional()?;
    let mut calls = conn.prepare_cached("SELECT uuid FROM api_calls WHERE transcription_id=?1 AND uuid IS NOT NULL ORDER BY uuid")?;
    let mut newest = conn.prepare_cached("SELECT seq, table_name, row_uuid, op, ts_ms, origin, origin_seq FROM sync_log WHERE table_name=?1 AND row_uuid=?2 ORDER BY seq DESC LIMIT 1")?;
    let mut ops = Vec::with_capacity(rows.len() * 3);
    let mut hash = Sha256::new();
    for (id, uuid) in rows {
        let calls = calls.query_map([id], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        for (table, uuid) in std::iter::once(("transcriptions", uuid)).chain(calls.into_iter().map(|uuid| ("api_calls", uuid))) {
            let Some(entry) = newest.query_row([table, uuid.as_str()], entry_from).optional()? else { continue };
            let Some(mut op) = engine::resolve_entry(conn, entry)? else { continue };
            let Some(Value::Object(payload)) = &mut op.payload else { continue };
            payload.retain(|field, value| field != "context_sources" && compat::synced_fields(table).is_some_and(|fields| fields.contains(&field.as_str()))
                && (field != "context_uuid" || value.as_str() != everywhere.as_deref()));
            hash.update(serde_json::json!([op.table, op.row_uuid, op.ts_ms, op.origin, op.origin_seq, sorted(&Value::Object(payload.clone()))]).to_string());
            ops.push(op);
        }
    }
    let hash = hash.finalize();
    Ok(Some((ops, u32::from_le_bytes([hash[0], hash[1], hash[2], 0]))))
}

fn forget_shapes(conn: &Connection, peer: &str) -> Result<()> {
    conn.execute("DELETE FROM sync_shapes WHERE device_uuid=?1", [peer])?;
    conn.execute("DELETE FROM sync_wanted WHERE device_uuid=?1", [peer])?;
    Ok(())
}

fn sorted(value: &Value) -> Value {
    match value {
        Value::Object(map) => { let mut keys: Vec<_> = map.keys().collect(); keys.sort(); Value::Object(keys.into_iter().map(|key| (key.clone(), sorted(&map[key]))).collect()) }
        Value::Array(items) => items.iter().map(sorted).collect(),
        other => other.clone(),
    }
}

/// Tells the few versions of one row apart.
fn shape_hash(payload: &Value) -> u32 {
    let digest = Sha256::digest(sorted(payload).to_string());
    u32::from_le_bytes([digest[0], digest[1], digest[2], 0])
}

/// The version of a row that the other device certainly has: one it sent, one it confirmed,
/// or one sent earlier on this connection.
pub fn base(conn: &Connection, peer: &str, op: &SyncOp, connection: i64) -> Result<Option<(u32, Value)>> {
    if op.payload.is_none() || !SHAPED.contains(&op.table.as_str()) { return Ok(None); }
    let found: Option<(u32, String)> = conn.query_row_cached(
        "SELECT hash, payload FROM sync_shapes WHERE device_uuid=?1 AND table_name=?2 AND row_uuid=?3 AND (sent_in IS NULL OR sent_in=?4) ORDER BY id DESC LIMIT 1",
        params![peer, op.table, op.row_uuid, connection], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    found.map(|(hash, payload)| anyhow::Ok((hash, serde_json::from_str(&payload)?))).transpose()
}

pub fn shape(conn: &Connection, peer: &str, table: &str, row: &str, hash: u32) -> Result<Option<Value>> {
    let found: Option<String> = conn.query_row_cached("SELECT payload FROM sync_shapes WHERE device_uuid=?1 AND table_name=?2 AND row_uuid=?3 AND hash=?4",
        params![peer, table, row, hash], |r| r.get(0)).optional()?;
    Ok(found.map(|payload| serde_json::from_str(&payload)).transpose()?)
}

/// Remembers a version that was sent on `connection`, or received if there is none.
pub fn note_shape(conn: &Connection, peer: &str, op: &SyncOp, connection: Option<i64>) -> Result<()> {
    if !SHAPED.contains(&op.table.as_str()) { return Ok(()); }
    if connection.is_none() { conn.execute_cached("DELETE FROM sync_wanted WHERE device_uuid=?1 AND table_name=?2 AND row_uuid=?3", params![peer, op.table, op.row_uuid])?; }
    let Some(payload) = &op.payload else {
        conn.execute_cached("DELETE FROM sync_shapes WHERE device_uuid=?1 AND table_name=?2 AND row_uuid=?3", params![peer, op.table, op.row_uuid])?;
        return Ok(());
    };
    let hash = shape_hash(payload);
    // A version the other device is known to have stays known, even when it is sent again.
    let sure: bool = conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM sync_shapes WHERE device_uuid=?1 AND table_name=?2 AND row_uuid=?3 AND hash=?4 AND sent_in IS NULL)",
        params![peer, op.table, op.row_uuid, hash], |r| r.get(0))?;
    conn.execute_cached("DELETE FROM sync_shapes WHERE device_uuid=?1 AND table_name=?2 AND row_uuid=?3 AND hash=?4", params![peer, op.table, op.row_uuid, hash])?;
    conn.execute_cached("INSERT INTO sync_shapes(device_uuid,table_name,row_uuid,hash,payload,seq,sent_in)
        VALUES (?1,?2,?3,?4,?5,COALESCE((SELECT MAX(seq) FROM sync_log WHERE table_name=?2 AND row_uuid=?3),0),?6)",
        params![peer, op.table, op.row_uuid, hash, payload.to_string(), connection.filter(|_| !sure)])?;
    // Versions that may not have arrived do not push out one that did.
    conn.execute_cached("DELETE FROM sync_shapes WHERE device_uuid=?1 AND table_name=?2 AND row_uuid=?3 AND id NOT IN (
        SELECT id FROM (SELECT id FROM sync_shapes WHERE device_uuid=?1 AND table_name=?2 AND row_uuid=?3 AND sent_in IS NULL ORDER BY id DESC LIMIT ?4)
        UNION SELECT id FROM (SELECT id FROM sync_shapes WHERE device_uuid=?1 AND table_name=?2 AND row_uuid=?3 ORDER BY id DESC LIMIT ?4))",
        params![peer, op.table, op.row_uuid, SHAPES])?;
    Ok(())
}

/// Sorts out which versions sent on earlier connections arrived, now that the other device
/// has said how far it got. With `connection`, those sent on it did not arrive either.
pub fn settle_shapes(conn: &Connection, peer: &str, position: &Position, connection: i64) -> Result<()> {
    let uncertain = conn.prepare_cached("SELECT id, table_name, seq FROM sync_shapes WHERE device_uuid=?1 AND sent_in IS NOT NULL AND sent_in<>?2")?
        .query_map(params![peer, connection], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for (id, table, seq) in uncertain {
        let rank = LIBRARY.iter().position(|name| *name == table).map_or(REST, |rank| rank as u8);
        let arrived = seq <= position.live && position.backfill.is_none_or(|backfill|
            seq <= backfill.low || seq > backfill.high || rank < backfill.rank || (rank == backfill.rank && seq <= backfill.seq));
        conn.execute_cached(if arrived { "UPDATE sync_shapes SET sent_in=NULL WHERE id=?1" } else { "DELETE FROM sync_shapes WHERE id=?1" }, [id])?;
    }
    Ok(())
}

/// Forgets versions sent on a connection whose changes the other device skipped.
pub fn unsend_shapes(conn: &Connection, peer: &str, connection: i64) -> Result<()> {
    conn.execute_cached("DELETE FROM sync_shapes WHERE device_uuid=?1 AND sent_in=?2", params![peer, connection])?;
    Ok(())
}

/// Asks for a whole row, because its last change builds on a version that is not here.
pub fn want(conn: &Connection, peer: &str, table: &str, row: &str) -> Result<()> {
    conn.execute_cached("INSERT OR IGNORE INTO sync_wanted(device_uuid,table_name,row_uuid) VALUES (?1,?2,?3)", [peer, table, row])?;
    Ok(())
}

pub fn wanted(conn: &Connection, peer: &str) -> Result<Vec<(String, String)>> {
    Ok(conn.prepare_cached("SELECT table_name, row_uuid FROM sync_wanted WHERE device_uuid=?1")?.query_map([peer], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?)
}

/// The current version of rows that the other device asked for, to be sent whole.
pub fn whole_rows(conn: &Connection, peer: &str, rows: &[(String, String)]) -> Result<Vec<SyncOp>> {
    let mut ops = Vec::new();
    for (table, row) in rows {
        conn.execute_cached("DELETE FROM sync_shapes WHERE device_uuid=?1 AND table_name=?2 AND row_uuid=?3", [peer, table, row])?;
        let entry = conn.prepare_cached("SELECT seq, table_name, row_uuid, op, ts_ms, origin, origin_seq FROM sync_log WHERE table_name=?1 AND row_uuid=?2 ORDER BY seq DESC LIMIT 1")?
            .query_map([table, row], entry_from)?.next().transpose()?;
        if let Some(entry) = entry { ops.extend(engine::resolve_entry(conn, entry)?); }
    }
    Ok(ops)
}
