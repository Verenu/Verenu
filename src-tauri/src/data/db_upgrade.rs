//! Changes the database for a new version without risking what is in it.
//!
//! Before the first schema step the whole database is copied. A small file
//! records that a change is under way, so a launch after a crash or power cut
//! continues it with that copy still at hand. Each schema step is one
//! transaction, so an interrupted step leaves nothing half written.
use crate::data::db::{self, MigrationStage, SCHEMA_VERSION};
use rusqlite::{Connection, ErrorCode, OpenFlags};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const FOLDER: &str = "update-backups";
const RECORD: &str = "change.json";
const COPY_PREFIX: &str = "before-update-";
const SET_ASIDE_PREFIX: &str = "unfinished-update-";
/// How long a finished change keeps its copy.
pub const COPY_DAYS: i64 = 7;
/// Room for the journal and new indexes of even a tiny database.
const SPARE_BYTES: u64 = 32 * 1024 * 1024;
const PAGES_PER_STEP: i32 = 1024;
/// How long another program may keep the database to itself.
const BUSY_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// What has to happen before the app can open its database.
#[derive(Debug, PartialEq, Eq)]
pub enum Need {
    Nothing,
    Change { from: i64, interrupted: bool },
    /// Saved by a newer version. This one must not touch it.
    Newer,
    Unreadable(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    Copying,
    Updating,
    Words,
    Search,
    Finishing,
}

/// `total` is 0 for a phase that cannot be measured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Progress {
    pub phase: Phase,
    pub done: i64,
    pub total: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FailureKind {
    DiskFull,
    Damaged,
    Busy,
    Newer,
    Other,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub kind: FailureKind,
    /// For a report. Holds database error text, never what the user dictated.
    pub detail: String,
    /// Space still missing, when that is known.
    pub missing_bytes: Option<u64>,
    pub can_restore: bool,
    /// False when the copy has the same damage as the database.
    pub copy_is_intact: bool,
}

impl Failure {
    pub fn is_damage(&self) -> bool {
        self.kind == FailureKind::Damaged
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Record {
    from_version: i64,
    copy: String,
    /// The copy passed SQLite's own check. A damaged database gives a damaged copy.
    #[serde(default)]
    intact: bool,
    /// Written before the files move, so a restore cut off halfway is finished.
    #[serde(default)]
    restoring: bool,
}

fn folder(db_path: &Path) -> PathBuf {
    db_path.with_file_name(FOLDER)
}

fn read_record(db_path: &Path) -> Option<Record> {
    let record: Record = serde_json::from_slice(&std::fs::read(folder(db_path).join(RECORD)).ok()?).ok()?;
    // The name is joined to the folder, so it must be a plain file name.
    let plain = Path::new(&record.copy).file_name().is_some_and(|name| name == record.copy.as_str());
    (plain && folder(db_path).join(&record.copy).is_file()).then_some(record)
}

fn write_record(db_path: &Path, record: &Record) -> std::io::Result<()> {
    use std::io::Write;
    let path = folder(db_path).join(RECORD);
    let staged = path.with_extension("json.tmp");
    let mut file = std::fs::File::create(&staged)?;
    file.write_all(&serde_json::to_vec(record)?)?;
    file.sync_all()?;
    std::fs::rename(&staged, &path)?;
    sync_folder(&folder(db_path));
    Ok(())
}

/// Makes renames in `path` survive a power cut. Windows has no equivalent.
fn sync_folder(path: &Path) {
    #[cfg(unix)]
    if let Err(error) = std::fs::File::open(path).and_then(|folder| folder.sync_all()) {
        log::warn!("database change: could not flush a folder: {error}");
    }
    #[cfg(not(unix))]
    let _ = path;
}

fn companion(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn stored_version(db_path: &Path) -> rusqlite::Result<i64> {
    // Not read-only: a database left by a crash may need its journal replayed.
    let conn = Connection::open_with_flags(db_path, OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
}

fn is_corruption(error: &rusqlite::Error) -> bool {
    matches!(error.sqlite_error_code(), Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt))
}

/// Cheap enough for every launch.
pub fn inspect(db_path: &Path) -> Need {
    let mut record = read_record(db_path);
    if record.as_ref().is_some_and(|record| record.restoring) {
        if let Err(error) = restore(db_path) {
            return Need::Unreadable(error);
        }
        record = None;
    }
    if !db_path.exists() {
        return Need::Nothing;
    }
    match stored_version(db_path) {
        Ok(version) if version > SCHEMA_VERSION => Need::Newer,
        Ok(version) if version < SCHEMA_VERSION || record.is_some() => {
            Need::Change { from: version, interrupted: record.is_some_and(|record| record.from_version != version) }
        }
        Ok(_) => Need::Nothing,
        Err(error) if is_corruption(&error) => match record {
            Some(record) => Need::Change { from: record.from_version, interrupted: true },
            // The normal start keeps a damaged database aside and begins again.
            None => Need::Nothing,
        },
        Err(error) => Need::Unreadable(error.to_string()),
    }
}

fn failure(db_path: &Path, error: &anyhow::Error) -> Failure {
    let code = error.chain().find_map(|cause| cause.downcast_ref::<rusqlite::Error>()?.sqlite_error_code());
    let full_disk = error.chain().any(|cause| {
        cause.downcast_ref::<std::io::Error>().is_some_and(|error| {
            matches!(error.kind(), std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded)
        })
    });
    let kind = match code {
        _ if full_disk => FailureKind::DiskFull,
        Some(ErrorCode::DiskFull) => FailureKind::DiskFull,
        Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) => FailureKind::Damaged,
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => FailureKind::Busy,
        _ => FailureKind::Other,
    };
    Failure { kind, detail: format!("{error:#}"), missing_bytes: None, can_restore: read_record(db_path).is_some(), copy_is_intact: copy_is_intact(db_path) }
}

/// For a database that could not even be read.
pub fn unreadable(db_path: &Path, detail: String) -> Failure {
    Failure { kind: FailureKind::Other, detail, missing_bytes: None, can_restore: read_record(db_path).is_some(), copy_is_intact: copy_is_intact(db_path) }
}

pub fn newer() -> Failure {
    Failure {
        kind: FailureKind::Newer,
        detail: format!("The data uses a newer format than {SCHEMA_VERSION}."),
        missing_bytes: None,
        can_restore: false,
        copy_is_intact: false,
    }
}

fn database_bytes(db_path: &Path) -> u64 {
    [db_path.to_path_buf(), companion(db_path, "-wal")]
        .iter()
        .filter_map(|path| std::fs::metadata(path).ok())
        .map(|metadata| metadata.len())
        .sum()
}

/// Brings the database to this build's format and opens it.
pub fn run(db_path: &Path, report: impl Fn(Progress) + Clone + 'static) -> Result<db::Db, Failure> {
    let fail = |error: anyhow::Error| {
        log::error!("database change failed: {error:#}");
        failure(db_path, &error)
    };
    let version = match stored_version(db_path) {
        Ok(version) if version > SCHEMA_VERSION => return Err(newer()),
        Ok(version) => Some(version),
        Err(error) if is_corruption(&error) => None,
        Err(error) => return Err(fail(error.into())),
    };
    let existing = read_record(db_path);
    // Until the first step is saved the copy may be older than the database.
    let keep_copy = existing.as_ref().is_some_and(|record| version != Some(record.from_version));
    // Half a copy from a start that was cut off takes space too.
    remove_leftovers(&folder(db_path));
    if version.is_some_and(|version| version < SCHEMA_VERSION) {
        let size = database_bytes(db_path);
        let needed = size * if keep_copy { 1 } else { 2 } + SPARE_BYTES;
        let space = || fs2::available_space(db_path.parent().unwrap_or(db_path)).unwrap_or(u64::MAX);
        let mut free = space();
        if free < needed && !keep_copy {
            // Older copies can make room for the new one. When the database is
            // damaged they may be the only good ones, so only a copy with the
            // same damage goes.
            let copies = if is_intact(db_path) {
                finished_copies(db_path)
            } else {
                existing.iter().filter(|record| !record.intact).map(|record| folder(db_path).join(&record.copy)).collect()
            };
            let held: u64 = copies.iter().filter_map(|path| std::fs::metadata(path).ok()).map(|metadata| metadata.len()).sum();
            if free.saturating_add(held) >= needed {
                for path in copies {
                    let _ = std::fs::remove_file(path);
                }
                free = space();
            }
        }
        if free < needed {
            log::error!("database change needs {needed} bytes of free space, found {free}");
            return Err(Failure {
                kind: FailureKind::DiskFull,
                detail: format!("{needed} bytes needed, {free} free"),
                missing_bytes: Some(needed - free),
                can_restore: read_record(db_path).is_some(),
                copy_is_intact: copy_is_intact(db_path),
            });
        }
    }
    let from = version.unwrap_or(0);
    if let (Some(from), false) = (version, keep_copy) {
        let (copy, intact) = make_copy(db_path, from, &report).map_err(fail)?;
        let earlier = existing.filter(|record| record.copy != copy);
        if !intact && earlier.as_ref().is_some_and(|record| record.intact) {
            // The damage came after an earlier try, whose copy is still good.
            let _ = std::fs::remove_file(folder(db_path).join(&copy));
        } else {
            write_record(db_path, &Record { from_version: from, copy: copy.clone(), intact, restoring: false }).map_err(|error| fail(error.into()))?;
            if intact {
                // A failed try left the data unchanged, so its copy says the same.
                remove_other_copies(db_path, &copy);
            } else if let Some(record) = earlier {
                let _ = std::fs::remove_file(folder(db_path).join(record.copy));
            }
        }
    }

    report(Progress { phase: Phase::Updating, done: 0, total: (SCHEMA_VERSION - from).max(0) });
    let observer = {
        let report = report.clone();
        move |stage| {
            report(match stage {
                MigrationStage::Version(at) => Progress { phase: Phase::Updating, done: at - from, total: SCHEMA_VERSION - from },
                MigrationStage::Words { done, total } => Progress { phase: Phase::Words, done, total },
                MigrationStage::Search => Progress { phase: Phase::Search, done: 0, total: 0 },
            });
        }
    };
    let opened = db::observe_migration(observer, || db::open(db_path)).map_err(fail)?;
    report(Progress { phase: Phase::Finishing, done: 0, total: 0 });
    std::fs::remove_file(folder(db_path).join(RECORD))
        .or_else(|error| if error.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(error) })
        .map_err(|error| fail(error.into()))?;
    sync_folder(&folder(db_path));
    Ok(opened)
}

/// Copies the database through SQLite, so a copy taken from an unclean
/// shutdown is still complete. Also says whether the copy passed SQLite's check.
fn make_copy(db_path: &Path, version: i64, report: &impl Fn(Progress)) -> anyhow::Result<(String, bool)> {
    let folder = folder(db_path);
    std::fs::create_dir_all(&folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700))?;
    }
    let name = format!("{COPY_PREFIX}v{version}-{}.db", chrono::Utc::now().format("%Y%m%d-%H%M%S%3f"));
    let staged = folder.join(format!("{name}.tmp"));
    let result = (|| -> anyhow::Result<bool> {
        let source = Connection::open(db_path)?;
        let mut target = Connection::open(&staged)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o600))?;
        }
        {
            let backup = rusqlite::backup::Backup::new(&source, &mut target)?;
            let mut moved_at = std::time::Instant::now();
            loop {
                let state = backup.step(PAGES_PER_STEP)?;
                let at = backup.progress();
                report(Progress {
                    phase: Phase::Copying,
                    done: i64::from(at.pagecount - at.remaining),
                    total: i64::from(at.pagecount),
                });
                match state {
                    rusqlite::backup::StepResult::Done => break,
                    rusqlite::backup::StepResult::More => moved_at = std::time::Instant::now(),
                    _ if moved_at.elapsed() > BUSY_LIMIT => {
                        return Err(rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY), None).into());
                    }
                    _ => std::thread::sleep(std::time::Duration::from_millis(50)),
                }
            }
        }
        for check in ["PRAGMA user_version", "PRAGMA page_count"] {
            let read = |conn: &Connection| conn.query_row(check, [], |row| row.get::<_, i64>(0));
            anyhow::ensure!(read(&source)? == read(&target)?, "The safety copy does not match the database");
        }
        let intact = passes_check(&target);
        if !intact {
            log::warn!("database change: the database has damaged parts, and so does its copy");
        }
        drop(target);
        std::fs::OpenOptions::new().write(true).open(&staged)?.sync_all()?;
        std::fs::rename(&staged, folder.join(&name))?;
        sync_folder(&folder);
        Ok(intact)
    })();
    if result.is_err() {
        remove_leftovers(&folder);
    }
    result.map(|intact| (name, intact))
}

fn passes_check(conn: &Connection) -> bool {
    conn.query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0)).is_ok_and(|answer| answer == "ok")
}

fn is_intact(db_path: &Path) -> bool {
    Connection::open(db_path).is_ok_and(|conn| passes_check(&conn))
}

fn remove_leftovers(folder: &Path) {
    for path in listed(folder, |name| name.contains(".db.tmp")) {
        let _ = std::fs::remove_file(path);
    }
}

fn listed(folder: &Path, wanted: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    entries
        .flatten()
        .filter(|entry| entry.file_name().to_str().is_some_and(&wanted))
        .map(|entry| entry.path())
        .collect()
}

fn is_kept_database(name: &str) -> bool {
    name.starts_with(COPY_PREFIX) || name.starts_with(SET_ASIDE_PREFIX)
}

fn finished_copies(db_path: &Path) -> Vec<PathBuf> {
    listed(&folder(db_path), |name| name.starts_with(COPY_PREFIX) && name.ends_with(".db"))
}

/// Goes by name, because the clock may have been set back since.
fn remove_other_copies(db_path: &Path, keep: &str) {
    for path in finished_copies(db_path) {
        if path.file_name().is_some_and(|name| name != keep) {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn copy_is_intact(db_path: &Path) -> bool {
    read_record(db_path).is_some_and(|record| record.intact)
}

/// Moves a database that cannot be changed out of the way, so the next start
/// begins with an empty one. The damaged files and the copy stay on disk.
pub fn set_damaged_aside(db_path: &Path) -> Result<(), String> {
    if !db::quarantine_corrupt_db_files(db_path) {
        return Err("Could not move the damaged file. Close any other copy of Verenu and try again.".into());
    }
    let _ = std::fs::remove_file(folder(db_path).join(RECORD));
    sync_folder(&folder(db_path));
    Ok(())
}

static ENTRY_DELETED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Dictations were deleted, so copies that still hold them have to go too.
pub fn drop_copies_soon() {
    ENTRY_DELETED.store(true, std::sync::atomic::Ordering::Release);
}

/// The regular clean-up while Verenu runs.
pub fn tidy(db_path: &Path, days: i64) {
    let deleted = ENTRY_DELETED.swap(false, std::sync::atomic::Ordering::AcqRel);
    prune(db_path, if deleted { 0 } else { days });
}

/// Deletions made since the last clean-up must not wait for the next start.
pub fn tidy_before_exit(db_path: &Path) {
    if ENTRY_DELETED.swap(false, std::sync::atomic::Ordering::AcqRel) {
        prune(db_path, 0);
    }
}

/// Removes kept copies older than `days`. A change in progress keeps its own.
pub fn prune(db_path: &Path, days: i64) {
    let folder = folder(db_path);
    if folder.join(RECORD).exists() {
        return;
    }
    let limit = std::time::Duration::from_secs(days.max(0) as u64 * 24 * 60 * 60);
    for path in listed(&folder, is_kept_database) {
        let age = std::fs::metadata(&path).and_then(|metadata| metadata.modified()).ok().and_then(|at| at.elapsed().ok());
        // A file can look newer than now after the clock was set back.
        if days <= 0 || age.is_some_and(|age| age >= limit) {
            if let Err(error) = std::fs::remove_file(&path) {
                log::warn!("database change: could not remove an old copy: {error}");
            }
        }
    }
}

/// Puts the database back exactly as it was before the change. The unfinished
/// one is kept next to the copy, and nothing needs extra disk space.
pub fn restore(db_path: &Path) -> Result<(), String> {
    let mut record = read_record(db_path).ok_or("There is no copy to go back to.")?;
    let folder = folder(db_path);
    record.restoring = true;
    let aside = folder.join(format!("{SET_ASIDE_PREFIX}{}.db", chrono::Utc::now().format("%Y%m%d-%H%M%S%3f")));
    let moved = (|| {
        write_record(db_path, &record)?;
        for suffix in ["-wal", "-shm", ""] {
            match std::fs::rename(companion(db_path, suffix), companion(&aside, suffix)) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        std::fs::rename(folder.join(&record.copy), db_path)
    })();
    moved.map_err(|error| format!("Could not put the copy back: {error}"))?;
    if let Some(parent) = db_path.parent() {
        sync_folder(parent);
    }
    // Without its copy the record no longer counts, so a leftover is harmless.
    let _ = std::fs::remove_file(folder.join(RECORD));
    sync_folder(&folder);
    Ok(())
}

#[cfg(test)]
#[path = "db_upgrade_tests.rs"]
mod tests;
