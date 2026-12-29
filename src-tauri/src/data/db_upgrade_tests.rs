use super::*;
use std::sync::{Arc, Mutex};

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("verenu-db-upgrade-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn db(&self) -> PathBuf {
        self.0.join("verenu.db")
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A current database put back to an earlier version number. The later steps
/// all run again, which is what an interrupted change looks like.
fn older_database(dir: &TestDir, version: i64) {
    let opened = db::open(dir.db()).unwrap();
    let conn = opened.lock().unwrap();
    conn.execute_batch(&format!(
        "INSERT INTO transcriptions(raw_text, clean_text, words) VALUES ('synthetic one', 'Synthetic one.', 2);
         PRAGMA user_version = {version};"
    ))
    .unwrap();
}

fn rows(path: &Path) -> i64 {
    Connection::open(path).unwrap().query_row("SELECT COUNT(*) FROM transcriptions", [], |row| row.get(0)).unwrap()
}

fn version(path: &Path) -> i64 {
    stored_version(path).unwrap()
}

/// Makes one late step fail until it is dropped.
fn block_last_step(path: &Path) {
    Connection::open(path).unwrap().execute_batch(
        "CREATE TRIGGER synthetic_failure BEFORE INSERT ON sync_setting_meta
         WHEN NEW.key = 'vocabulary_preupgrade_peers' BEGIN SELECT RAISE(ABORT, 'synthetic failure'); END;",
    ).unwrap();
}

fn copies(dir: &TestDir) -> Vec<PathBuf> {
    listed(&folder(&dir.db()), is_kept_database)
}

#[test]
fn a_current_or_missing_database_needs_nothing() {
    let dir = TestDir::new();
    assert_eq!(inspect(&dir.db()), Need::Nothing);
    drop(db::open(dir.db()).unwrap());
    assert_eq!(inspect(&dir.db()), Need::Nothing);
    assert!(!folder(&dir.db()).exists());
}

#[test]
fn an_older_database_is_copied_then_changed_with_real_progress() {
    let dir = TestDir::new();
    older_database(&dir, 39);
    assert_eq!(inspect(&dir.db()), Need::Change { from: 39, interrupted: false });
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    drop(run(&dir.db(), move |progress| sink.lock().unwrap().push(progress)).unwrap());

    assert_eq!((version(&dir.db()), rows(&dir.db())), (SCHEMA_VERSION, 1));
    let kept = copies(&dir);
    assert_eq!(kept.len(), 1);
    assert_eq!((version(&kept[0]), rows(&kept[0])), (39, 1));
    assert_eq!(inspect(&dir.db()), Need::Nothing);

    let seen = seen.lock().unwrap();
    let copied = seen.iter().rfind(|progress| progress.phase == Phase::Copying).unwrap();
    assert!(copied.total > 0 && copied.done == copied.total);
    let updated = seen.iter().rfind(|progress| progress.phase == Phase::Updating).unwrap();
    assert_eq!((updated.done, updated.total), (SCHEMA_VERSION - 39, SCHEMA_VERSION - 39));
}

#[cfg(unix)]
#[test]
fn copies_are_private_to_the_user() {
    use std::os::unix::fs::PermissionsExt;
    let dir = TestDir::new();
    older_database(&dir, 39);
    drop(run(&dir.db(), |_| {}).unwrap());
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&folder(&dir.db())), 0o700);
    assert_eq!(mode(&copies(&dir)[0]), 0o600);
}

#[test]
fn a_failed_change_keeps_the_data_and_can_be_retried() {
    let dir = TestDir::new();
    older_database(&dir, 39);
    block_last_step(&dir.db());
    let failure = run(&dir.db(), |_| {}).unwrap_err();
    assert_eq!(failure.kind, FailureKind::Other);
    assert!(failure.can_restore && failure.detail.contains("synthetic failure"));
    // The steps before the failing one are saved, the failing one is not.
    assert_eq!((version(&dir.db()), rows(&dir.db())), (41, 1));
    assert_eq!(inspect(&dir.db()), Need::Change { from: 41, interrupted: true });

    Connection::open(dir.db()).unwrap().execute_batch("DROP TRIGGER synthetic_failure").unwrap();
    drop(run(&dir.db(), |_| {}).unwrap());
    assert_eq!((version(&dir.db()), rows(&dir.db())), (SCHEMA_VERSION, 1));
    // The retry kept the copy from before the first attempt.
    assert_eq!(version(&copies(&dir)[0]), 39);
}

#[test]
fn failed_tries_do_not_pile_up_copies() {
    let dir = TestDir::new();
    older_database(&dir, 41);
    block_last_step(&dir.db());
    for _ in 0..3 {
        run(&dir.db(), |_| {}).unwrap_err();
        assert_eq!((copies(&dir).len(), version(&dir.db())), (1, 41));
    }
    restore(&dir.db()).unwrap();
    assert_eq!((version(&dir.db()), rows(&dir.db())), (41, 1));
}

#[test]
fn restore_brings_back_the_database_from_before_and_keeps_the_unfinished_one() {
    let dir = TestDir::new();
    older_database(&dir, 39);
    block_last_step(&dir.db());
    run(&dir.db(), |_| {}).unwrap_err();
    restore(&dir.db()).unwrap();
    assert_eq!((version(&dir.db()), rows(&dir.db())), (39, 1));
    let kept = copies(&dir);
    assert_eq!(kept.len(), 1);
    assert_eq!(version(&kept[0]), 41);
    assert!(restore(&dir.db()).is_err());
    assert_eq!(inspect(&dir.db()), Need::Change { from: 39, interrupted: false });
}

/// A change recorded in the journal only, as a crash leaves it.
fn leave_a_journal(path: &Path) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; DELETE FROM transcriptions;").unwrap();
    // Files copied while the connection is open are what a crash leaves.
    let held = ["", "-wal", "-shm"].map(|suffix| (suffix, std::fs::read(companion(path, suffix)).unwrap()));
    drop(conn);
    for (suffix, bytes) in held {
        std::fs::write(companion(path, suffix), bytes).unwrap();
    }
}

#[test]
fn a_restore_cut_off_halfway_is_finished_on_the_next_launch() {
    for steps in 0..=4 {
        let dir = TestDir::new();
        older_database(&dir, 39);
        block_last_step(&dir.db());
        run(&dir.db(), |_| {}).unwrap_err();
        leave_a_journal(&dir.db());
        assert!(std::fs::metadata(companion(&dir.db(), "-wal")).unwrap().len() > 0);
        let mut record = read_record(&dir.db()).unwrap();
        record.restoring = true;
        write_record(&dir.db(), &record).unwrap();
        for suffix in ["-wal", "-shm", ""].iter().take(steps) {
            std::fs::rename(companion(&dir.db(), suffix), dir.0.join(format!("moved{suffix}"))).unwrap();
        }
        if steps == 4 {
            // Everything but removing the note was done.
            std::fs::rename(folder(&dir.db()).join(&record.copy), dir.db()).unwrap();
        }
        assert_eq!(inspect(&dir.db()), Need::Change { from: 39, interrupted: false }, "after {steps} steps");
        // The journal of the unfinished database must not reach the copy.
        assert_eq!(rows(&dir.db()), 1, "after {steps} steps");
    }
}

/// Overwrites one page, which only a full check notices.
fn damage(path: &Path) {
    use std::io::{Seek, SeekFrom, Write};
    let root: i64 = {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
        conn.query_row("SELECT (rootpage - 1) * (SELECT page_size FROM pragma_page_size) FROM sqlite_master WHERE name = 'transcriptions'", [], |row| row.get(0)).unwrap()
    };
    let mut file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.seek(SeekFrom::Start(root as u64)).unwrap();
    file.write_all(&[0xff; 512]).unwrap();
}

#[test]
fn a_damaged_older_database_can_be_set_aside() {
    let dir = TestDir::new();
    older_database(&dir, 39);
    damage(&dir.db());

    let failure = run(&dir.db(), |_| {}).unwrap_err();
    assert!(failure.is_damage(), "{failure:?}");
    assert!(!failure.copy_is_intact);
    set_damaged_aside(&dir.db()).unwrap();
    assert_eq!(inspect(&dir.db()), Need::Nothing);
    assert!(std::fs::read_dir(&dir.0).unwrap().flatten().any(|entry| entry.file_name().to_string_lossy().contains(".corrupt-")));
    drop(db::open(dir.db()).unwrap());
    assert_eq!(rows(&dir.db()), 0);
}

#[test]
fn damage_after_a_failed_try_leaves_the_good_copy_to_go_back_to() {
    let dir = TestDir::new();
    older_database(&dir, 41);
    block_last_step(&dir.db());
    assert!(run(&dir.db(), |_| {}).unwrap_err().copy_is_intact);
    let good = copies(&dir);
    damage(&dir.db());
    let failure = run(&dir.db(), |_| {}).unwrap_err();
    assert!(failure.can_restore && failure.copy_is_intact, "{failure:?}");
    assert_eq!(copies(&dir), good);
    restore(&dir.db()).unwrap();
    assert_eq!(rows(&dir.db()), 1);
    assert!(is_intact(&dir.db()));
}

#[test]
fn a_damaged_database_never_costs_the_copy_of_an_earlier_update() {
    let dir = TestDir::new();
    older_database(&dir, 40);
    drop(run(&dir.db(), |_| {}).unwrap());
    let good = copies(&dir).remove(0);
    Connection::open(dir.db()).unwrap().execute_batch("PRAGMA user_version = 39;").unwrap();
    block_last_step(&dir.db());
    damage(&dir.db());
    for _ in 0..2 {
        let failure = run(&dir.db(), |_| {}).unwrap_err();
        assert!(!failure.copy_is_intact, "{failure:?}");
    }
    // The good one and one damaged one, however often it is tried.
    assert_eq!(copies(&dir).len(), 2);
    assert_eq!(rows(&good), 1);
}

#[test]
fn half_a_copy_is_cleared_before_space_is_measured_and_the_named_copy_stays() {
    let dir = TestDir::new();
    older_database(&dir, 41);
    std::fs::create_dir_all(folder(&dir.db())).unwrap();
    let half = folder(&dir.db()).join("before-update-v41-x.db.tmp");
    std::fs::write(&half, b"half").unwrap();
    // The clock was ahead when this one was made.
    let older = folder(&dir.db()).join("before-update-v40-29990101-000000000.db");
    std::fs::write(&older, b"older").unwrap();
    std::fs::File::options().write(true).open(&older).unwrap()
        .set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(9_999)).unwrap();
    drop(run(&dir.db(), |_| {}).unwrap());
    assert!(!half.exists() && !older.exists());
    assert_eq!(version(&copies(&dir)[0]), 41);
}

#[test]
fn a_damaged_database_during_a_change_is_never_replaced_by_an_empty_one() {
    let dir = TestDir::new();
    older_database(&dir, 39);
    block_last_step(&dir.db());
    run(&dir.db(), |_| {}).unwrap_err();
    for suffix in ["-wal", "-shm"] {
        let _ = std::fs::remove_file(companion(&dir.db(), suffix));
    }
    std::fs::write(dir.db(), vec![b'x'; 8192]).unwrap();
    assert_eq!(inspect(&dir.db()), Need::Change { from: 39, interrupted: true });
    let failure = run(&dir.db(), |_| {}).unwrap_err();
    assert_eq!(failure.kind, FailureKind::Damaged);
    assert!(failure.can_restore);
    restore(&dir.db()).unwrap();
    assert_eq!(rows(&dir.db()), 1);
}

#[test]
fn a_database_from_a_newer_version_is_left_alone() {
    let dir = TestDir::new();
    older_database(&dir, SCHEMA_VERSION + 1);
    let before = std::fs::read(dir.db()).unwrap();
    assert_eq!(inspect(&dir.db()), Need::Newer);
    let failure = run(&dir.db(), |_| {}).unwrap_err();
    assert_eq!((failure.kind, failure.can_restore), (FailureKind::Newer, false));
    assert_eq!(std::fs::read(dir.db()).unwrap(), before);
}

#[test]
fn disk_errors_are_told_apart() {
    let dir = TestDir::new();
    let kind = |error: anyhow::Error| failure(&dir.db(), &error).kind;
    let sqlite = |code| anyhow::Error::from(rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None));
    assert_eq!(kind(sqlite(rusqlite::ffi::SQLITE_FULL)), FailureKind::DiskFull);
    assert_eq!(kind(sqlite(rusqlite::ffi::SQLITE_BUSY)), FailureKind::Busy);
    assert_eq!(kind(sqlite(rusqlite::ffi::SQLITE_CORRUPT)), FailureKind::Damaged);
    assert_eq!(kind(std::io::Error::from(std::io::ErrorKind::StorageFull).into()), FailureKind::DiskFull);
    assert_eq!(kind(anyhow::anyhow!("other")), FailureKind::Other);
}

#[test]
fn old_copies_are_removed_but_never_during_a_change() {
    let dir = TestDir::new();
    older_database(&dir, 39);
    block_last_step(&dir.db());
    run(&dir.db(), |_| {}).unwrap_err();
    prune(&dir.db(), 0);
    assert_eq!(copies(&dir).len(), 1);
    restore(&dir.db()).unwrap();
    prune(&dir.db(), COPY_DAYS);
    assert_eq!(copies(&dir).len(), 1);
    prune(&dir.db(), 0);
    assert!(copies(&dir).is_empty());
}
