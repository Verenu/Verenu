use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};

use super::protocol::SyncOp;

pub const PEER_STALE_AFTER_DAYS: i64 = 30;

#[derive(Debug, Clone, serde::Serialize)]
pub struct SyncPeer {
    pub device_uuid: String,
    pub name: String,
    pub cert_fp: String,
    pub added_at: String,
    pub last_sync_at: Option<String>,
    pub send_cursor: i64,
    pub needs_snapshot: bool,
    pub last_error: Option<String>,
    /// It said no the last time this device asked to mute it.
    pub refuses_mute: bool,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DeviceStats {
    pub device_id: String,
    pub total_words: i64,
    pub dictionary_fixes: i64,
}

pub fn set_sync_applying(conn: &Connection, applying: bool) -> Result<()> {
    conn.execute(
        "UPDATE sync_state SET applying = ?1",
        params![if applying { 1 } else { 0 }],
    )?;
    Ok(())
}

pub fn self_uuid(conn: &Connection) -> Result<Option<String>> {
    let uuid: Option<String> = conn
        .prepare_cached("SELECT uuid FROM sync_identity LIMIT 1")?
        .query_row([], |r| r.get(0))
        .optional()?;
    Ok(uuid)
}

pub fn ensure_self_identity(conn: &Connection, uuid: &str, name: &str) -> Result<()> {
    let existing = self_uuid(conn)?;
    match existing {
        Some(existing) if existing == uuid => {
            conn.execute("UPDATE sync_identity SET name = ?1", params![name])?;
        }
        _ => {
            conn.execute("DELETE FROM sync_identity", [])?;
            conn.execute(
                "INSERT INTO sync_identity (uuid, name) VALUES (?1, ?2)",
                params![uuid, name],
            )?;
        }
    }
    Ok(())
}

/// The name that was last made automatically. Empty if a person typed the name.
pub fn made_name(conn: &Connection) -> Result<Option<String>> {
    Ok(conn.query_row("SELECT name FROM sync_made_name", [], |r| r.get(0)).optional()?)
}

pub fn note_made_name(conn: &Connection, name: &str) -> Result<()> {
    conn.execute("INSERT INTO sync_made_name (id, name) VALUES (1, ?1) ON CONFLICT(id) DO UPDATE SET name = excluded.name WHERE name <> excluded.name", [name])?;
    Ok(())
}

/// Returns whether the name is new.
pub fn rename_peer(conn: &Connection, device_uuid: &str, name: &str) -> Result<bool> {
    Ok(conn.execute("UPDATE sync_peers SET name = ?2 WHERE device_uuid = ?1 AND name <> ?2", params![device_uuid, name])? > 0)
}

pub fn list_peers(conn: &Connection) -> Result<Vec<SyncPeer>> {
    let mut stmt = conn.prepare(
        "SELECT device_uuid, name, cert_fp, added_at, last_sync_at, send_cursor, needs_snapshot, last_error, refuses_mute
         FROM sync_peers ORDER BY added_at ASC",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(SyncPeer {
                device_uuid: r.get(0)?,
                name: r.get(1)?,
                cert_fp: r.get(2)?,
                added_at: r.get(3)?,
                last_sync_at: r.get(4)?,
                send_cursor: r.get(5)?,
                needs_snapshot: r.get::<_, i64>(6)? != 0,
                last_error: r.get(7)?,
                refuses_mute: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn get_peer(conn: &Connection, device_uuid: &str) -> Result<Option<SyncPeer>> {
    let mut stmt = conn.prepare(
        "SELECT device_uuid, name, cert_fp, added_at, last_sync_at, send_cursor, needs_snapshot, last_error, refuses_mute
         FROM sync_peers WHERE device_uuid = ?1",
    )?;
    let row = stmt
        .query_row(params![device_uuid], |r| {
            Ok(SyncPeer {
                device_uuid: r.get(0)?,
                name: r.get(1)?,
                cert_fp: r.get(2)?,
                added_at: r.get(3)?,
                last_sync_at: r.get(4)?,
                send_cursor: r.get(5)?,
                needs_snapshot: r.get::<_, i64>(6)? != 0,
                last_error: r.get(7)?,
                refuses_mute: r.get(8)?,
            })
        })
        .optional()?;
    Ok(row)
}

pub fn upsert_peer(conn: &Connection, device_uuid: &str, name: &str, cert_fp: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO sync_peers (device_uuid, name, cert_fp, needs_snapshot)
         VALUES (?1, ?2, ?3, 1)
         ON CONFLICT(device_uuid) DO UPDATE SET
           name = excluded.name,
           cert_fp = excluded.cert_fp,
           needs_snapshot = 1,
           send_cursor = 0,
           recv_cursor = 0,
           last_error = NULL",
        params![device_uuid, name, cert_fp],
    )?;
    super::introductions::forget(conn, device_uuid)?;
    super::ledger::forget(conn, device_uuid)
}

/// Returns whether the answer is another one than last time.
pub fn note_mute_answer(conn: &Connection, device_uuid: &str, refuses: bool) -> Result<bool> {
    Ok(conn.execute("UPDATE sync_peers SET refuses_mute = ?2 WHERE device_uuid = ?1 AND refuses_mute <> ?2", params![device_uuid, refuses])? > 0)
}

pub fn remove_peer(conn: &Connection, device_uuid: &str) -> Result<bool> {
    let n = conn.execute(
        "DELETE FROM sync_peers WHERE device_uuid = ?1",
        params![device_uuid],
    )?;
    Ok(n > 0)
}

pub fn set_pairing_id(conn: &Connection, device_uuid: &str, pairing_id: Option<&str>) -> Result<()> {
    conn.execute(
        "INSERT INTO sync_pairing_ids (device_uuid, pairing_id) VALUES (?1, ?2) ON CONFLICT(device_uuid) DO UPDATE SET pairing_id = excluded.pairing_id",
        params![device_uuid, pairing_id],
    )?;
    Ok(())
}

pub fn pairing_id(conn: &Connection, device_uuid: &str) -> Result<Option<Option<String>>> {
    Ok(conn.query_row(
        "SELECT pairing_id FROM sync_pairing_ids WHERE device_uuid = ?1",
        [device_uuid],
        |row| row.get(0),
    ).optional()?)
}

/// What this device needs to reach another one with single packets (see `line`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineKey {
    pub device_uuid: String,
    pub key: [u8; 32],
    /// When the newest call that was answered was made, by the other device's clock. Older
    /// ones are repeats.
    pub last_call: i64,
    /// Where the other device was last.
    pub address: Option<String>,
}

pub fn ensure_line_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch("
        CREATE TABLE IF NOT EXISTS sync_lines (
          device_uuid TEXT PRIMARY KEY, key BLOB NOT NULL, last_call INTEGER NOT NULL DEFAULT 0, called INTEGER NOT NULL DEFAULT 0, address TEXT) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS sync_made_name (id INTEGER PRIMARY KEY CHECK (id = 1), name TEXT NOT NULL);
        CREATE TRIGGER IF NOT EXISTS sync_line_remove AFTER DELETE ON sync_peers BEGIN DELETE FROM sync_lines WHERE device_uuid = OLD.device_uuid; END;
        CREATE TRIGGER IF NOT EXISTS sync_line_replace AFTER UPDATE OF cert_fp ON sync_peers WHEN OLD.cert_fp <> NEW.cert_fp BEGIN DELETE FROM sync_lines WHERE device_uuid = NEW.device_uuid; END;")
}

/// `until_ms` comes from the other device's [`calls_until`]. Its calls up to then no longer count.
pub fn save_line_key(conn: &Connection, device_uuid: &str, key: &[u8; 32], until_ms: i64) -> Result<()> {
    conn.execute(
        "INSERT INTO sync_lines (device_uuid, key, last_call) SELECT device_uuid, ?2, ?3 FROM sync_peers WHERE device_uuid = ?1
         ON CONFLICT(device_uuid) DO UPDATE SET key = excluded.key, last_call = excluded.last_call",
        params![device_uuid, key, until_ms],
    )?;
    Ok(())
}

pub fn line_keys(conn: &Connection) -> Result<Vec<LineKey>> {
    let mut statement = conn.prepare_cached("SELECT device_uuid, key, last_call, address FROM sync_lines")?;
    let rows = statement.query_map([], |r| Ok(LineKey { device_uuid: r.get(0)?, key: r.get(1)?, last_call: r.get(2)?, address: r.get(3)? }))?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// The time to put into the next call to a device. Always later than the last one, even if
/// the clock was set back.
pub fn next_call(conn: &Connection, device_uuid: &str) -> Result<i64> {
    Ok(conn.query_row("UPDATE sync_lines SET called = MAX(called + 1, ?2) WHERE device_uuid = ?1 RETURNING called", params![device_uuid, chrono::Utc::now().timestamp_millis()], |r| r.get(0))?)
}

/// A time that no call to a device so far is later than.
/// The clock alone would not do after it was set back.
pub fn calls_until(conn: &Connection, device_uuid: &str) -> Result<i64> {
    let called: Option<i64> = conn.query_row("SELECT called FROM sync_lines WHERE device_uuid = ?1", [device_uuid], |r| r.get(0)).optional()?;
    Ok(called.unwrap_or(0).max(chrono::Utc::now().timestamp_millis()))
}

/// Notes an answered call. Returns false if it is not newer than the last one.
pub fn note_call(conn: &Connection, device_uuid: &str, ts_ms: i64) -> Result<bool> {
    Ok(conn.execute("UPDATE sync_lines SET last_call = ?2 WHERE device_uuid = ?1 AND last_call < ?2", params![device_uuid, ts_ms])? > 0)
}

pub fn note_line_address(conn: &Connection, device_uuid: &str, address: &str) -> Result<()> {
    conn.execute("UPDATE sync_lines SET address = ?2 WHERE device_uuid = ?1 AND address IS NOT ?2", params![device_uuid, address])?;
    Ok(())
}

pub fn mark_peer_synced(conn: &Connection, device_uuid: &str, send_cursor: i64) -> Result<()> {
    conn.execute(
        "UPDATE sync_peers
         SET last_sync_at = datetime('now'), send_cursor = MAX(send_cursor, ?2), last_error = NULL
         WHERE device_uuid = ?1",
        params![device_uuid, send_cursor],
    )?;
    Ok(())
}

pub fn mark_peer_error(conn: &Connection, device_uuid: &str, error: &str) -> Result<()> {
    conn.execute(
        "UPDATE sync_peers SET last_error = ?2 WHERE device_uuid = ?1",
        params![device_uuid, truncate_error(error)],
    )?;
    Ok(())
}

fn truncate_error(error: &str) -> String {
    error.chars().take(300).collect()
}

pub fn peer_send_position(conn: &Connection, device_uuid: &str) -> Result<(i64, bool)> {
    let row = conn
        .query_row(
            "SELECT send_cursor, needs_snapshot FROM sync_peers WHERE device_uuid = ?1",
            params![device_uuid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .unwrap_or((0, 1));
    Ok((row.0, row.1 != 0))
}

pub fn needs_snapshot_for(conn: &Connection, device_uuid: &str, since_seq: i64) -> Result<bool> {
    let (_, peer_flag) = peer_send_position(conn, device_uuid)?;
    if peer_flag {
        return Ok(true);
    }
    match oldest_log_seq(conn)? {
        Some(oldest) => Ok(since_seq < oldest.saturating_sub(1)),
        None => Ok(false),
    }
}

pub fn set_peer_send_position(
    conn: &Connection,
    device_uuid: &str,
    send_cursor: i64,
    needs_snapshot: bool,
) -> Result<()> {
    conn.execute(
        "UPDATE sync_peers SET send_cursor = ?2, needs_snapshot = ?3 WHERE device_uuid = ?1",
        params![device_uuid, send_cursor, if needs_snapshot { 1 } else { 0 }],
    )?;
    Ok(())
}

pub fn peer_recv_cursor(conn: &Connection, device_uuid: &str) -> Result<i64> {
    let cursor: i64 = conn
        .query_row(
            "SELECT recv_cursor FROM sync_peers WHERE device_uuid = ?1",
            params![device_uuid],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0);
    Ok(cursor)
}

pub fn set_peer_recv_cursor(conn: &Connection, device_uuid: &str, cursor: i64) -> Result<()> {
    conn.execute(
        "UPDATE sync_peers SET recv_cursor = MAX(recv_cursor, ?2) WHERE device_uuid = ?1",
        params![device_uuid, cursor],
    )?;
    Ok(())
}

pub fn maintain_peer_lifecycle(conn: &Connection) -> Result<(usize, usize)> {
    let marked = conn.execute(
        "UPDATE sync_peers
         SET needs_snapshot = 1,
             send_cursor = 0,
             last_error = 'peer stale; full resnapshot required'
         WHERE COALESCE(last_sync_at, added_at) < datetime('now', ?1)
           AND needs_snapshot = 0",
        params![format!("-{} days", PEER_STALE_AFTER_DAYS)],
    )?;
    Ok((marked, 0))
}

fn oldest_log_seq(conn: &Connection) -> Result<Option<i64>> {
    let seq: Option<i64> = conn
        .query_row("SELECT MIN(seq) FROM sync_log", [], |r| r.get(0))
        .optional()?
        .flatten();
    Ok(seq)
}

pub fn latest_op_stamp(
    conn: &Connection,
    table_name: &str,
    row_uuid: &str,
) -> Result<Option<(i64, String, i64)>> {
    let row = conn
        .prepare_cached(
            "SELECT ts_ms, origin, origin_seq FROM sync_log
             WHERE table_name = ?1 AND row_uuid = ?2
             ORDER BY seq DESC LIMIT 1",
        )?
        .query_row(params![table_name, row_uuid], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()?;
    Ok(row)
}

pub fn append_op(
    conn: &Connection,
    op: &SyncOp,
    ts_ms: i64,
    origin: &str,
    origin_seq: i64,
) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO sync_log (table_name, row_uuid, op, ts_ms, origin, origin_seq)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(
        params![
            op.table_name(),
            op.row_uuid,
            op.op_name(),
            ts_ms,
            origin,
            origin_seq
        ],
    )?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct LogEntry {
    #[allow(dead_code)]
    pub seq: i64,
    pub table_name: String,
    pub row_uuid: String,
    pub op: String,
    pub ts_ms: i64,
    pub origin: String,
    pub origin_seq: i64,
}

pub fn changes_since(conn: &Connection, after_seq: i64, limit: i64) -> Result<Vec<LogEntry>> {
    let mut stmt = conn.prepare_cached(
        // Walks forward from the cursor and stops at the limit, so a page costs
        // the same however long the log is.
        "SELECT seq, table_name, row_uuid, op, ts_ms, origin, origin_seq
         FROM sync_log AS entry
         WHERE seq > ?1
           AND NOT EXISTS (SELECT 1 FROM sync_log AS newer
                           WHERE newer.table_name = entry.table_name
                             AND newer.row_uuid = entry.row_uuid
                             AND newer.seq > entry.seq)
         ORDER BY seq ASC
         LIMIT ?2",
    )?;
    let rows = stmt
        .query_map(params![after_seq, limit], |r| {
            Ok(LogEntry {
                seq: r.get(0)?,
                table_name: r.get(1)?,
                row_uuid: r.get(2)?,
                op: r.get(3)?,
                ts_ms: r.get(4)?,
                origin: r.get(5)?,
                origin_seq: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn max_log_seq(conn: &Connection) -> Result<i64> {
    let seq: i64 = conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM sync_log", [], |r| {
        r.get(0)
    })?;
    Ok(seq)
}

/// Removes every entry up to the slowest peer's cursor that a newer entry for
/// the same row supersedes. This runs after each session, so after a first full
/// pass it only looks at rows logged since the previous one: an entry can only
/// become removable when its row gets a newer entry or the bound passes it.
pub fn compact_log(conn: &Connection) -> Result<usize> {
    let _ = maintain_peer_lifecycle(conn)?;
    let min_cursor: Option<i64> = conn
        .query_row(
            "SELECT MIN(send_cursor) FROM sync_peers WHERE needs_snapshot = 0",
            [],
            |r| r.get(0),
        )
        .optional()?
        .flatten();
    let bound = min_cursor.unwrap_or(i64::MAX).min(max_log_seq(conn)?);
    // Temporary, so each connection starts with a full pass.
    conn.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS sync_compaction
           (id INTEGER PRIMARY KEY CHECK (id = 1), bound INTEGER NOT NULL)",
    )?;
    let previous: Option<i64> = conn
        .query_row("SELECT bound FROM temp.sync_compaction", [], |r| r.get(0))
        .optional()?;
    let n = if let Some(previous) = previous {
        // NOT INDEXED keeps SQLite from reading the whole covering index.
        conn.execute(
            "DELETE FROM sync_log WHERE seq IN (
               SELECT old.seq
               FROM (SELECT table_name, row_uuid, MAX(seq) AS latest
                     FROM sync_log NOT INDEXED
                     WHERE seq > ?1 GROUP BY table_name, row_uuid) AS recent
               CROSS JOIN sync_log AS old
                 ON old.table_name = recent.table_name AND old.row_uuid = recent.row_uuid
               WHERE old.seq < recent.latest AND old.seq <= ?2)",
            params![previous, bound],
        )?
    } else {
        conn.execute(
            "DELETE FROM sync_log
             WHERE seq <= ?1
               AND seq NOT IN (SELECT MAX(seq) FROM sync_log GROUP BY table_name, row_uuid)",
            params![bound],
        )?
    };
    conn.execute(
        "INSERT OR REPLACE INTO temp.sync_compaction (id, bound) VALUES (1, ?1)",
        params![bound],
    )?;

    Ok(n)
}

pub fn list_remote_stats(conn: &Connection) -> Result<Vec<DeviceStats>> {
    let mut stmt =
        conn.prepare("SELECT device_id, total_words, dictionary_fixes FROM combined_device_counters")?;
    let rows = stmt
        .query_map([], |r| {
            Ok(DeviceStats {
                device_id: r.get(0)?,
                total_words: r.get(1)?,
                dictionary_fixes: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn upsert_remote_stats(conn: &Connection, stats: &DeviceStats) -> Result<()> {
    conn.execute(
        "INSERT INTO sync_remote_stats (device_id, total_words, dictionary_fixes, updated_at)
         VALUES (?1, ?2, ?3, datetime('now'))
         ON CONFLICT(device_id) DO UPDATE SET
           total_words = MAX(total_words, excluded.total_words),
           dictionary_fixes = MAX(dictionary_fixes, excluded.dictionary_fixes),
           updated_at = excluded.updated_at",
        params![stats.device_id, stats.total_words, stats.dictionary_fixes],
    )?;
    Ok(())
}

pub fn remove_remote_stats(conn: &Connection, device_id: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM sync_remote_stats WHERE device_id = ?1",
        params![device_id],
    )?;
    Ok(())
}

#[cfg(test)]
pub fn effective_lifetime_totals(conn: &Connection) -> Result<(i64, i64)> {
    let row: (i64, i64) = conn.query_row(
        "SELECT COALESCE((SELECT total_words FROM lifetime_stats WHERE id = 1), 0)
              + COALESCE((SELECT SUM(total_words) FROM combined_device_counters), 0),
                COALESCE((SELECT dictionary_fixes FROM lifetime_stats WHERE id = 1), 0)
              + COALESCE((SELECT SUM(dictionary_fixes) FROM combined_device_counters), 0)",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(row)
}

#[derive(Debug, Clone)]
pub struct SettingStamp {
    pub ts_ms: i64,
    pub origin: String,
}

pub fn list_setting_stamps(conn: &Connection) -> Result<Vec<(String, SettingStamp)>> {
    let mut stmt = conn.prepare("SELECT key, ts_ms, origin FROM sync_setting_meta")?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                SettingStamp {
                    ts_ms: r.get(1)?,
                    origin: r.get(2)?,
                },
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

pub fn get_setting_stamp(conn: &Connection, key: &str) -> Result<Option<SettingStamp>> {
    let row = conn
        .query_row(
            "SELECT ts_ms, origin FROM sync_setting_meta WHERE key = ?1",
            params![key],
            |r| {
                Ok(SettingStamp {
                    ts_ms: r.get(0)?,
                    origin: r.get(1)?,
                })
            },
        )
        .optional()?;
    Ok(row)
}

pub fn set_setting_stamp(conn: &Connection, key: &str, ts_ms: i64, origin: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO sync_setting_meta (key, ts_ms, origin) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET ts_ms = excluded.ts_ms, origin = excluded.origin",
        params![key, ts_ms, origin],
    )?;
    Ok(())
}

pub fn seed_setting_stamps(conn: &Connection, origin: &str, keys: &[String]) -> Result<()> {
    let now_ms = now_ms();
    for key in keys {
        conn.execute(
            "INSERT OR IGNORE INTO sync_setting_meta (key, ts_ms, origin) VALUES (?1, ?2, ?3)",
            params![key, now_ms, origin],
        )?;
    }
    Ok(())
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
