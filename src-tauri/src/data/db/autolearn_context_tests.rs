use super::*;
use crate::data::db::tests::{remove_db, temp_db_path};
use rusqlite::params;
use uuid::Uuid;

fn group(db: &Db, name: &str) -> i64 {
    insert_context_returning(db, name, None, None, None, None, false).unwrap().id
}

fn entry(db: &Db, context_id: i64, term: &str) -> Option<DictionaryEntry> {
    query_dictionary_for_context(db, context_id).unwrap().into_iter().find(|entry| entry.term == term)
}

fn observe(db: &Db, context_id: i64, wrong: &str, correct: &str, needed: i64) -> AutoLearnPromoteResult {
    upsert_auto_learn_candidate_for_context(db, context_id, wrong, correct, 0.95).unwrap();
    auto_learn_promote_for_context(db, context_id, wrong, correct, "high", 2, needed).unwrap()
}

fn count(conn: &Connection, rows: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {rows}"), [], |row| row.get(0)).expect(rows)
}

fn correction_uuids(conn: &Connection) -> Vec<String> {
    query_all(conn, "SELECT uuid FROM dictionary_corrections ORDER BY id", [], |row| row.get(0)).unwrap()
}

#[test]
fn v25_reopen_runs_schema_before_scoped_autolearn_migration() {
    let path = temp_db_path("autolearn_v26");
    {
        let db = open(&path).expect("create fixture database");
        let development = group(&db, "Development");
        let share = |term: &str| {
            let id = query_dictionary(&db).unwrap().into_iter().find(|entry| entry.term == term).expect(term).id;
            set_dictionary_context_assignment(&db, development, id, true).expect(term);
        };
        insert_dictionary_entry(&db, "SharedTerm", Some("shared typo")).expect("manual term");
        share("SharedTerm");
        {
            let conn = lock_conn(&db).unwrap();
            conn.execute_batch(&format!(
                "INSERT INTO dictionary (term, mistake, auto_learned, confidence_tier)
                   VALUES ('AutoCollision', 'shared typo', 1, 'high');
                 INSERT INTO dictionary_contexts (context_id, dictionary_id)
                   VALUES ({EVERYWHERE_CONTEXT_ID}, last_insert_rowid());"
            ))
            .expect("legacy automatic collision");
        }
        insert_dictionary_entry_auto_learned(&db, "LegacyLearned", Some("legacy typo"), "high")
            .expect("historical auto-learned term");
        share("LegacyLearned");

        let conn = lock_conn(&db).expect("fixture lock");
        conn.execute_batch(
            "DELETE FROM dictionary_corrections;
             UPDATE dictionary SET mistake = 'shared typo' WHERE term IN ('SharedTerm', 'AutoCollision');
             UPDATE dictionary SET mistake = 'legacy typo' WHERE term = 'LegacyLearned';",
        )
        .expect("restore legacy correction projection");
        conn.execute_batch(
            "DROP TRIGGER IF EXISTS trg_dictionary_contexts_delete_corrections;
             DROP TABLE dictionary_corrections;
             DROP INDEX IF EXISTS idx_pending_words;
             ALTER TABLE pending_corrections RENAME TO pending_corrections_v26;
             CREATE TABLE pending_corrections (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               wrong_word TEXT NOT NULL,
               correct_word TEXT NOT NULL,
               created_at DATETIME NOT NULL DEFAULT (datetime('now'))
             );
             INSERT INTO pending_corrections (wrong_word, correct_word)
               VALUES ('ambiguous typo', 'TargetTerm');
             DROP TABLE pending_corrections_v26;
             DROP INDEX IF EXISTS idx_auto_learn_candidates_seen;
             ALTER TABLE auto_learn_candidates RENAME TO auto_learn_candidates_v26;
             CREATE TABLE auto_learn_candidates (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               wrong_word TEXT NOT NULL,
               correct_word TEXT NOT NULL,
               confidence_sum REAL NOT NULL DEFAULT 0.0,
               confidence_avg REAL NOT NULL DEFAULT 0.0,
               seen_count INTEGER NOT NULL DEFAULT 0,
               last_seen_at DATETIME NOT NULL DEFAULT (datetime('now')),
               cooldown_until DATETIME,
               promoted_at DATETIME,
               UNIQUE(wrong_word, correct_word)
             );
             INSERT INTO auto_learn_candidates
               (wrong_word, correct_word, confidence_sum, confidence_avg, seen_count)
               VALUES ('ambiguous typo', 'TargetTerm', 0.7, 0.7, 1);
             DROP TABLE auto_learn_candidates_v26;
             DROP TABLE auto_learn_events;
             CREATE TABLE auto_learn_events (
               id INTEGER PRIMARY KEY AUTOINCREMENT,
               event_type TEXT NOT NULL,
               reason_code TEXT NOT NULL DEFAULT '',
               app_context TEXT NOT NULL DEFAULT '',
               mistake_hash TEXT NOT NULL DEFAULT '',
               correction_hash TEXT NOT NULL DEFAULT '',
               confidence REAL NOT NULL DEFAULT 0.0,
               created_at DATETIME NOT NULL DEFAULT (datetime('now'))
             );
             INSERT INTO auto_learn_events (event_type, reason_code)
               VALUES ('candidate', 'legacy_fixture');
             PRAGMA user_version = 25;",
        )
        .expect("downgrade fixture to v25 shapes");
    }

    let db = open(&path).expect("v25 database must reopen through v26");
    let conn = lock_conn(&db).expect("repaired lock");
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0)).unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    for table in ["pending_corrections", "auto_learn_candidates", "auto_learn_events"] {
        assert!(table_has_column(&conn, table, "context_id").unwrap(), "{table} scope");
    }
    for table in ["pending_corrections", "auto_learn_candidates"] {
        assert_eq!(count(&conn, table), 0, "ambiguous v25 evidence in {table} is discarded");
    }
    assert_eq!(count(&conn, "dictionary WHERE mistake IS NOT NULL"), 0, "global mistake projection is retired");
    let uuids = correction_uuids(&conn);
    assert_eq!(uuids.len(), 3, "one shared row per assigned Context");
    assert!(uuids.iter().all(|uuid| Uuid::parse_str(uuid).is_ok()));

    let mappings = |filter: &str| {
        count(
            &conn,
            &format!(
                "dictionary_corrections c JOIN dictionary d ON d.id = c.dictionary_id
                   JOIN contexts ctx ON ctx.id = c.context_id WHERE {filter}"
            ),
        )
    };
    assert_eq!(
        mappings("d.term = 'SharedTerm' AND c.mistake = 'shared typo'"), 2,
        "manual sharing is preserved in migration"
    );
    assert_eq!(
        mappings("d.term = 'AutoCollision' AND c.mistake = 'shared typo'"), 0,
        "manual legacy correction wins a same-Context automatic collision"
    );
    assert_eq!(
        mappings("d.term = 'LegacyLearned' AND ctx.is_everywhere = 1 AND c.mistake = 'legacy typo'"), 1,
        "legacy promoted data stays in Everywhere"
    );
    assert_eq!(
        mappings("d.term = 'LegacyLearned' AND ctx.name = 'Development'"), 0,
        "ambiguous legacy AutoLearn scope is not copied into Development"
    );
    drop(conn);
    drop(db);

    let db = open(&path).expect("reopen migrated database");
    assert_eq!(correction_uuids(&lock_conn(&db).unwrap()), uuids);
    drop(db);
    remove_db(&path);
}

#[test]
fn scoped_promotion_and_rejection_preserve_shared_canonical_identity() {
    let db = open(":memory:").expect("db");
    let development = group(&db, "Development");
    let writing = group(&db, "Writing");
    let pending = || {
        count_pending_corrections_recent_for_context(&db, development, "Kubernetez", "Kubernetes", 2).unwrap()
    };

    for context_id in [development, writing] {
        assert_eq!(
            observe(&db, context_id, "Kubernetez", "Kubernetes", 2),
            AutoLearnPromoteResult::BelowThreshold { pending_count: 1 }
        );
        assert!(query_dictionary_for_context(&db, context_id).unwrap().is_empty());
    }
    assert_eq!(pending(), 1);

    assert_eq!(observe(&db, development, "Kubernetez", "Kubernetes", 2), AutoLearnPromoteResult::Promoted);
    let learned = entry(&db, development, "Kubernetes").expect("development learned entry");
    assert_eq!(learned.mistake.as_deref(), Some("Kubernetez"));
    assert!(learned.corrections[0].auto_learned);
    assert!(query_dictionary_for_context(&db, writing).unwrap().is_empty(), "writing remains isolated");

    assert_eq!(observe(&db, writing, "Kubernetez", "Kubernetes", 2), AutoLearnPromoteResult::Promoted);
    let writing_mapping = entry(&db, writing, "Kubernetes").unwrap().corrections[0].id;
    assert_eq!(
        delete_auto_learned_corrections_by_ids(&db, development, &[learned.corrections[0].id]).unwrap(),
        1
    );
    assert!(entry(&db, development, "Kubernetes").expect("canonical remains").corrections.is_empty());
    assert_eq!(entry(&db, writing, "Kubernetes").unwrap().corrections[0].id, writing_mapping);
    assert_eq!(pending(), 0);
}

#[test]
fn concurrent_promotions_in_different_contexts_keep_independent_mapping_state() {
    let db = open(":memory:").expect("db");
    let contexts = [group(&db, "Development"), group(&db, "Writing")];
    let threads = contexts.map(|context_id| {
        let db = db.clone();
        std::thread::spawn(move || observe(&db, context_id, "Kubernetez", "Kubernetes", 1))
    });
    for thread in threads {
        assert_eq!(thread.join().expect("promotion thread"), AutoLearnPromoteResult::Promoted);
    }

    for context_id in contexts {
        let corrections = entry(&db, context_id, "Kubernetes").expect("context mapping").corrections;
        assert_eq!(corrections.len(), 1);
        assert_eq!(corrections[0].correction_count, 1);
        assert_eq!(corrections[0].context_id, context_id);
    }
    let conn = lock_conn(&db).expect("lock");
    assert_eq!(
        count(&conn, "auto_learn_candidates WHERE wrong_word = 'Kubernetez' AND correct_word = 'Kubernetes'"),
        2
    );
}

#[test]
fn moving_a_dictionary_assignment_transfers_only_its_context_mapping() {
    let db = open(":memory:").expect("db");
    let development = group(&db, "Development");
    let writing = group(&db, "Writing");
    let id = insert_dictionary_entry_returning(&db, "Kubernetes", Some("Kubernetez"), Some(development))
        .expect("entry")
        .id;

    move_dictionary_entry_to_context(&db, id, development, writing).expect("move assignment");

    assert!(entry(&db, development, "Kubernetes").is_none());
    let moved = entry(&db, writing, "Kubernetes").expect("moved entry");
    assert_eq!(moved.id, id);
    assert_eq!(moved.mistake.as_deref(), Some("Kubernetez"));
    assert_eq!(moved.corrections[0].context_id, writing);
}

#[test]
fn correction_rows_capture_stable_sync_identity_and_delete_events() {
    let db = open(":memory:").expect("db");
    let context = group(&db, "Development");
    insert_dictionary_entry_auto_learned_for_context(&db, context, "Rust", Some("Russt"), "high")
        .expect("mapping");
    let mapping_id = entry(&db, context, "Rust").unwrap().corrections[0].id;
    let uuid = correction_uuids(&lock_conn(&db).unwrap()).remove(0);
    assert!(Uuid::parse_str(&uuid).is_ok());
    let logged = |op: &str| {
        count(
            &lock_conn(&db).unwrap(),
            &format!("sync_log WHERE table_name = 'dictionary_corrections' AND row_uuid = '{uuid}' AND op = '{op}'"),
        )
    };
    assert!(logged("upsert") >= 1);
    delete_auto_learned_corrections_by_ids(&db, context, &[mapping_id]).expect("delete mapping");
    assert!(logged("delete") >= 1);
}

#[test]
fn context_edit_replaces_only_its_mapping_and_ignores_stale_global_projection() {
    let db = open(":memory:").expect("db");
    let development = group(&db, "Development");
    let writing = group(&db, "Writing");
    let id = insert_dictionary_entry_returning(&db, "Groq", Some("grock"), Some(development))
        .expect("manual development mapping")
        .id;
    set_dictionary_context_assignment(&db, writing, id, true).expect("share canonical term");
    insert_dictionary_entry_auto_learned_for_context(&db, writing, "Groq", Some("grocker"), "high")
        .expect("independent writing mapping");

    update_dictionary_entry_for_context(&db, development, id, "Groq", Some("grok"))
        .expect("edit development mapping");
    lock_conn(&db)
        .unwrap()
        .execute("UPDATE dictionary SET mistake = 'must not leak' WHERE id = ?1", params![id])
        .expect("stale projection");

    for (context_id, mistake, auto_learned) in [(development, "grok", false), (writing, "grocker", true)] {
        let entry = entry(&db, context_id, "Groq").expect(mistake);
        assert_eq!(entry.mistake.as_deref(), Some(mistake));
        assert_eq!(entry.corrections.len(), 1, "{mistake}");
        assert_eq!(entry.corrections[0].auto_learned, auto_learned, "{mistake}");
    }
}

#[test]
fn removing_an_auto_assignment_cleans_orphan_and_scoped_evidence() {
    let db = open(":memory:").expect("db");
    let context = group(&db, "Development");
    insert_dictionary_entry_auto_learned_for_context(&db, context, "Kubernetes", Some("kubernetez"), "high")
        .expect("mapping");
    let dictionary_id = entry(&db, context, "Kubernetes").expect("entry").id;
    lock_conn(&db)
        .unwrap()
        .execute_batch(&format!(
            "INSERT INTO pending_corrections (context_id, wrong_word, correct_word)
               VALUES ({context}, 'stale typo', 'Kubernetes');
             INSERT INTO auto_learn_candidates
               (context_id, wrong_word, correct_word, confidence_sum, confidence_avg, seen_count)
               VALUES ({context}, 'stale typo', 'Kubernetes', 0.8, 0.8, 1);"
        ))
        .expect("evidence");

    set_dictionary_context_assignment(&db, context, dictionary_id, false).expect("remove assignment");

    assert!(query_dictionary_for_context(&db, context).unwrap().is_empty());
    assert!(query_dictionary(&db).unwrap().iter().all(|entry| entry.term != "Kubernetes"));
    let conn = lock_conn(&db).unwrap();
    for table in ["pending_corrections", "auto_learn_candidates"] {
        assert_eq!(count(&conn, &format!("{table} WHERE context_id = {context}")), 0, "{table}");
    }
}

#[test]
fn context_event_and_backup_helpers_keep_child_mapping_metadata() {
    let db = open(":memory:").expect("db");
    let context = group(&db, "Development");
    log_auto_learn_event_for_context(
        &db,
        context,
        AutoLearnEventFields {
            event_type: "candidate",
            reason_code: "test",
            app_context: "Development",
            mistake_hash: "mistake-hash",
            correction_hash: "correction-hash",
            confidence: 0.8,
        },
    )
    .expect("context event");
    assert_eq!(get_recent_auto_learn_activity(&db, 1).unwrap()[0].context_id, Some(context));

    let conn = lock_conn(&db).expect("backup lock");
    insert_dictionary_entry_from_backup_conn(&conn, "BackupTerm", Some("BackupTypo"), true, "high", 4)
        .expect("backup entry");
    let (uuid, auto_learned, correction_count, mapping_context, projection): (String, bool, i64, i64, Option<String>) =
        conn.query_row(
            "SELECT c.uuid, c.auto_learned, c.correction_count, c.context_id, d.mistake
               FROM dictionary_corrections c JOIN dictionary d ON d.id = c.dictionary_id
              WHERE d.term = 'BackupTerm'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )
        .expect("backup mapping");
    assert!(Uuid::parse_str(&uuid).is_ok());
    assert!(auto_learned);
    assert_eq!((correction_count, mapping_context), (4, EVERYWHERE_CONTEXT_ID));
    assert!(projection.is_none());
}

#[test]
fn auto_learn_conflict_returns_blocked_without_claiming_candidate() {
    let db = open(":memory:").expect("db");
    let context = group(&db, "Development");
    insert_dictionary_entry_returning(&db, "ExistingTerm", Some("shared typo"), Some(context))
        .expect("manual mapping");

    assert_eq!(observe(&db, context, "shared typo", "NewTerm", 1), AutoLearnPromoteResult::Blocked);

    assert!(entry(&db, context, "NewTerm").is_none());
    let unclaimed = format!(
        "auto_learn_candidates WHERE context_id = {context} AND wrong_word = 'shared typo'
           AND correct_word = 'NewTerm' AND promoted_at IS NULL"
    );
    assert_eq!(count(&lock_conn(&db).unwrap(), &unclaimed), 1);
}
