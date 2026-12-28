//! Sync must do work in proportion to what changed. These tests compare the
//! change-log queries with a full scan and count SQLite work, not time.
use super::super::protocol::SyncOp;
use super::{engine, sync_store as store};
use crate::data::db;
use anyhow::Result;
use rusqlite::{ffi, params, Connection};
use serde_json::json;
use std::collections::BTreeSet;
use std::ffi::{c_char, c_int, c_void};

struct Rng(u64);

impl Rng {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % limit
    }
}

/// Few keys, so one row is updated, deleted, and restored many times. Tables
/// share row ids, and timestamps repeat, so neither can stand in for the key.
fn append(conn: &Connection, rng: &mut Rng, keys: u64) {
    let table = ["dictionary", "snippets", "transcriptions", "cleanup_cache"][rng.below(4) as usize];
    let op = if rng.below(4) == 0 { "delete" } else { "upsert" };
    conn.execute(
        "INSERT INTO sync_log (table_name, row_uuid, op, ts_ms, origin, origin_seq) VALUES (?1, ?2, ?3, ?4, 'device', ?5)",
        params![table, format!("row-{}", rng.below(keys)), op, rng.below(5) as i64, rng.below(1_000) as i64],
    )
    .unwrap();
}

fn seqs(conn: &Connection, sql: &str, values: impl rusqlite::Params) -> Vec<i64> {
    conn.prepare(sql).unwrap().query_map(values, |row| row.get(0)).unwrap().map(Result::unwrap).collect()
}

fn log_dump(conn: &Connection) -> Vec<String> {
    conn.prepare("SELECT seq || '|' || table_name || '|' || row_uuid || '|' || op || '|' || ts_ms || '|' || origin || '|' || origin_seq FROM sync_log ORDER BY seq")
        .unwrap().query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
}

/// Full-scan reference for `changes_since`.
fn reference_page(conn: &Connection, after: i64, limit: i64) -> Vec<i64> {
    seqs(conn, "SELECT seq FROM (SELECT seq, MAX(seq) OVER (PARTITION BY table_name, row_uuid) AS latest FROM sync_log WHERE seq > ?1) WHERE seq = latest ORDER BY seq LIMIT ?2", params![after, limit])
}

/// Full-scan reference for `compact_log`: the rows it must remove.
fn reference_removals(conn: &Connection) -> BTreeSet<i64> {
    let bound: Option<i64> = conn.query_row("SELECT MIN(send_cursor) FROM sync_peers WHERE needs_snapshot = 0", [], |row| row.get(0)).unwrap();
    seqs(conn, "SELECT seq FROM sync_log WHERE seq <= ?1 AND seq NOT IN (SELECT MAX(seq) FROM sync_log GROUP BY table_name, row_uuid)", [bound.unwrap_or(i64::MAX)]).into_iter().collect()
}

#[test]
fn change_pages_match_a_full_scan_over_random_histories() {
    let db = db::open(":memory:").unwrap();
    let conn = db.lock().unwrap();
    for seed in 1..=12 {
        conn.execute("DELETE FROM sync_log", []).unwrap();
        let mut rng = Rng(seed);
        let keys = 1 + rng.below(60);
        for _ in 0..rng.below(400) { append(&conn, &mut rng, keys); }
        if rng.below(2) == 0 { store::compact_log(&conn).unwrap(); }
        let max = store::max_log_seq(&conn).unwrap();
        for limit in [1, 2, 7, 50, 400] {
            for start in [0, max - 100, max - 9, max, max + 5] {
                let mut after = start;
                loop {
                    let page = store::changes_since(&conn, after, limit).unwrap();
                    let actual: Vec<i64> = page.iter().map(|entry| entry.seq).collect();
                    assert_eq!(actual, reference_page(&conn, after, limit), "seed {seed}, after {after}, limit {limit}");
                    if (page.len() as i64) < limit { break; }
                    after = *actual.last().unwrap();
                }
            }
        }
    }
}

#[test]
fn compaction_matches_a_full_scan_over_random_histories() {
    for seed in 1..=4 {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        let mut rng = Rng(seed);
        let keys = 1 + rng.below(30);
        for round in 0..400 {
            for _ in 0..rng.below(25) { append(&conn, &mut rng, keys); }
            let max = store::max_log_seq(&conn).unwrap();
            let peer = format!("peer-{}", rng.below(3));
            match rng.below(8) {
                0 => store::upsert_peer(&conn, &peer, "Peer", "fingerprint").unwrap(),
                1 => { store::remove_peer(&conn, &peer).unwrap(); }
                // A cursor may stay behind, and a returning peer may lower the bound.
                2..=4 => store::set_peer_send_position(&conn, &peer, rng.below(max as u64 + 1) as i64, false).unwrap(),
                5 => store::set_peer_send_position(&conn, &peer, max, false).unwrap(),
                6 => { conn.execute("DELETE FROM sync_log WHERE seq = (SELECT MAX(seq) FROM sync_log)", []).unwrap(); }
                _ => {}
            }
            let removals = reference_removals(&conn);
            let expected: Vec<String> = log_dump(&conn).into_iter()
                .filter(|row| !removals.contains(&row.split('|').next().unwrap().parse().unwrap())).collect();
            assert_eq!(store::compact_log(&conn).unwrap(), removals.len(), "seed {seed}, round {round}");
            assert_eq!(log_dump(&conn), expected, "seed {seed}, round {round}");
        }
    }
}

/// Runs `work` and returns the number of SQLite virtual machine steps, in tens.
fn sqlite_steps(conn: &Connection, work: impl FnOnce()) -> u64 {
    unsafe extern "C" fn count(counter: *mut c_void) -> c_int {
        *counter.cast::<u64>() += 1;
        0
    }
    let mut steps = 0u64;
    unsafe { ffi::sqlite3_progress_handler(conn.handle(), 10, Some(count), (&mut steps as *mut u64).cast()) };
    work();
    unsafe { ffi::sqlite3_progress_handler(conn.handle(), 0, None, std::ptr::null_mut()) };
    steps
}

#[test]
fn change_log_work_does_not_grow_with_the_log() {
    let steps_at = |rows: i64| {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        conn.execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
             INSERT INTO sync_log (table_name, row_uuid, op, ts_ms, origin, origin_seq) SELECT 'transcriptions', 'row-' || i, 'upsert', i, 'device', i FROM n",
            [rows],
        ).unwrap();
        store::compact_log(&conn).unwrap();
        let idle = sqlite_steps(&conn, || { store::compact_log(&conn).unwrap(); });
        conn.execute("INSERT INTO sync_log (table_name, row_uuid, op, ts_ms, origin, origin_seq) VALUES ('transcriptions', 'row-1', 'upsert', 1, 'device', 1)", []).unwrap();
        let one = sqlite_steps(&conn, || assert_eq!(store::compact_log(&conn).unwrap(), 1));
        let page = sqlite_steps(&conn, || { store::changes_since(&conn, 0, 100).unwrap(); });
        [idle, one, page]
    };
    let (small, large) = (steps_at(500), steps_at(20_000));
    for (name, (small, large)) in ["idle compaction", "compaction after one change", "change page"].iter().zip(small.into_iter().zip(large)) {
        assert!(large <= small * 2 + 20, "{name}: {small} steps on a small log, {large} on a large one");
    }
}

const DAY: &str = "2020-01-01";

fn receipt(kind: &str, index: usize, words: i64, day: &str) -> SyncOp {
    let uuid = |group: usize| format!("{group:08}-0000-4000-8000-{index:012}");
    let (row_uuid, payload) = if kind == "transcription_receipts" {
        (uuid(1), json!({"uuid": uuid(1), "day": day, "hour": 10, "context_uuid": null, "words": words, "spoken_words": null, "duration_ms": 1_000}))
    } else {
        (uuid(2), json!({"uuid": uuid(2), "transcription_uuid": uuid(1), "day": day, "context_uuid": null, "model": "model", "provider": "provider", "task": "stt", "audio_ms": 1, "input_chars": 0, "output_chars": 0}))
    };
    SyncOp { table: kind.into(), row_uuid, op: "upsert".into(), ts_ms: 1, origin: "peer".into(), origin_seq: index as i64, payload: Some(payload) }
}

fn receipts(count: usize) -> Vec<SyncOp> {
    (0..count).flat_map(|index| ["transcription_receipts", "call_receipts"].map(|kind| receipt(kind, index, 5, DAY))).collect()
}

#[test]
fn received_receipts_do_not_rescan_retained_history() {
    let steps_with = |retained: i64| {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        conn.execute(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
             INSERT INTO transcriptions (uuid, raw_text, clean_text, words, duration_ms, api_used, created_at)
             SELECT 'retained-' || i, 'a', 'a', 1, 1000, 'test', '2021-01-01 10:00:00' FROM n",
            [retained],
        ).unwrap();
        sqlite_steps(&conn, || assert_eq!(engine::apply_ops(&conn, &receipts(50)).unwrap().applied, 100))
    };
    let (small, large) = (steps_with(10), steps_with(2_000));
    // One check of the totals reads each retained row once, in under 100 steps.
    // Checking after each of the 100 receipts would take 100 times that.
    assert!(large - small < 2_000 * 100 / 10, "{small} steps with little history, {large} with more");
}

#[test]
fn a_receipt_batch_that_overflows_totals_is_rejected_whole() {
    let db = db::open(":memory:").unwrap();
    let conn = db.lock().unwrap();
    let batch = [
        receipt("transcription_receipts", 1, i64::MAX, "2020-01-01"),
        receipt("transcription_receipts", 2, i64::MAX, "2020-01-02"),
    ];
    let error = engine::apply_ops(&conn, &batch).unwrap_err().to_string();
    assert!(error.contains("Activity totals exceed supported limits"), "{error}");
    for table in ["transcription_receipts", "transcription_daily_stats", "sync_log"] {
        assert_eq!(super::count(&conn, &format!("SELECT COUNT(*) FROM {table}")), 0, "{table}");
    }
}

/// Runs `work` and returns how many access checks SQLite made. It makes them
/// only while compiling a statement.
fn compile_checks(conn: &Connection, work: impl FnOnce() -> Result<()>) -> u64 {
    unsafe extern "C" fn count(counter: *mut c_void, _: c_int, _: *const c_char, _: *const c_char, _: *const c_char, _: *const c_char) -> c_int {
        *counter.cast::<u64>() += 1;
        ffi::SQLITE_OK
    }
    let mut checks = 0u64;
    unsafe { ffi::sqlite3_set_authorizer(conn.handle(), Some(count), (&mut checks as *mut u64).cast()) };
    let result = work();
    unsafe { ffi::sqlite3_set_authorizer(conn.handle(), None, std::ptr::null_mut()) };
    result.unwrap();
    checks
}

#[test]
fn a_batch_compiles_each_history_statement_once() {
    let checks_for = |rows: usize| {
        let source = db::open(":memory:").unwrap();
        let conn = source.lock().unwrap();
        store::ensure_self_identity(&conn, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "source").unwrap();
        engine::apply_ops(&conn, &receipts(rows)).unwrap();
        for index in 0..rows {
            conn.execute("INSERT INTO transcriptions (uuid, raw_text, clean_text, words, duration_ms, api_used, created_at) VALUES (?1, 'a', 'a', 1, 1000, 'test', '2021-01-01 10:00:00')", [format!("00000003-0000-4000-8000-{index:012}")]).unwrap();
            conn.execute("INSERT INTO api_calls (uuid, transcription_id, model, provider, task, created_at) VALUES (?1, last_insert_rowid(), 'model', 'provider', 'stt', '2021-01-01 10:00:00')", [format!("00000004-0000-4000-8000-{index:012}")]).unwrap();
        }
        let mut ops = Vec::new();
        let collect = compile_checks(&conn, || {
            ops = engine::collect_ops(&conn, 0, true, 1_000, &mut engine::SnapshotProgress::default())?.0;
            Ok(())
        });
        assert!(ops.len() >= rows * 4);
        let target = db::open(":memory:").unwrap();
        let conn = target.lock().unwrap();
        store::ensure_self_identity(&conn, "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", "target").unwrap();
        let apply = compile_checks(&conn, || engine::apply_ops(&conn, &ops).map(|_| ()));
        [collect, apply]
    };
    let (small, large) = (checks_for(3), checks_for(100));
    for (name, (small, large)) in ["collect", "apply"].iter().zip(small.into_iter().zip(large)) {
        assert!(large <= small + small / 10, "{name}: {small} checks for a few rows, {large} for many");
    }
}
