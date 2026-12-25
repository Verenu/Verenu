//! The dictation archive: an opt-in developer record of every dictation, kept until
//! the user deletes it.
//!
//! It lives in its own directory and its own database, not in `verenu.db`. Sync,
//! backups, diagnostics and analytics all read `verenu.db`, settings or logs, so a
//! separate file keeps archived text out of them without a filter in each one.
use anyhow::{Context as _, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

const DIRECTORY: &str = "dictation-archive";
const DATABASE: &str = "archive.db";
const AUDIO: &str = "audio";
const SCHEMA_VERSION: i64 = 1;
const REDACTED: &str = "[redacted]";

/// What history rows can never tell us. Imported records list these instead of
/// filling them from today's settings, which may differ from those used at the time.
const NOT_IN_HISTORY: &[&str] = &[
    "prompt_inputs",
    "cleanup_calls",
    "settings",
    "alternate_transcript",
    "app.context_name",
    "app.profile",
    "audio",
];

#[derive(Debug, Default, Serialize)]
pub struct ArchiveStatus {
    pub records: i64,
    pub imported: i64,
    pub recordings: i64,
    pub text_bytes: u64,
    pub audio_bytes: u64,
    pub oldest: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct ImportSummary {
    pub imported: usize,
    pub already_archived: usize,
}

pub fn root() -> PathBuf {
    crate::app_data_dir().join(DIRECTORY)
}

fn guard() -> MutexGuard<'static, Option<String>> {
    // Serializes writes, exports and deletion, and holds the last write failure so
    // Settings can show that a dictation was missed.
    static STATE: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    STATE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn create_private_dir(path: &Path) -> Result<()> {
    std::fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn open(root: &Path) -> Result<Connection> {
    create_private_dir(root)?;
    let conn = Connection::open(root.join(DATABASE))?;
    conn.busy_timeout(std::time::Duration::from_secs(5))?;
    conn.execute_batch(
        "PRAGMA secure_delete = ON;
         CREATE TABLE IF NOT EXISTS records (
           id           TEXT PRIMARY KEY,
           created_at   TEXT NOT NULL,
           source       TEXT NOT NULL CHECK (source IN ('live', 'history')),
           history_uuid TEXT UNIQUE,
           audio_file   TEXT,
           payload      TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_records_created_at ON records(created_at);",
    )?;
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    anyhow::ensure!(version <= SCHEMA_VERSION, "The dictation archive was written by a newer Verenu");
    if version < SCHEMA_VERSION {
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    }
    Ok(conn)
}

fn exists(root: &Path) -> bool {
    root.join(DATABASE).is_file()
}

/// Replaces known credentials wherever they appear, and any credential-named field.
fn scrub(value: &mut Value, secrets: &[String]) {
    match value {
        Value::String(text) => {
            for secret in secrets {
                if text.contains(secret.as_str()) {
                    *text = text.replace(secret.as_str(), REDACTED);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| scrub(item, secrets)),
        Value::Object(fields) => {
            for (key, item) in fields.iter_mut() {
                let name = key.to_ascii_lowercase().replace('-', "_");
                if ["api_key", "apikey", "authorization", "access_token", "secret", "password"]
                    .iter()
                    .any(|marker| name.contains(marker))
                {
                    *item = json!(REDACTED);
                } else {
                    scrub(item, secrets);
                }
            }
        }
        _ => {}
    }
}

/// One dictation while it runs. Dropping the pipeline's telemetry saves it.
pub(crate) struct Draft {
    root: PathBuf,
    app: Option<tauri::AppHandle>,
    fields: Mutex<Map<String, Value>>,
    errors: Mutex<Vec<Value>>,
    secrets: Mutex<Vec<String>>,
    audio: Mutex<Option<(Arc<Vec<f32>>, u32)>>,
    pub(crate) calls: crate::api::cleanup_capture::Calls,
}

fn switches(app: &tauri::AppHandle) -> (bool, bool) {
    use super::store;
    let Ok(settings) = store::settings_snapshot(app) else {
        return (false, false);
    };
    let on = |key| settings.get(key).and_then(Value::as_bool).unwrap_or(false);
    let text = on(store::DICTATION_ARCHIVE_ENABLED);
    (text, text && on(store::DICTATION_ARCHIVE_AUDIO_ENABLED))
}

impl Draft {
    pub(crate) fn start(app: &tauri::AppHandle) -> Option<Self> {
        switches(app).0.then(|| Self::new(root(), Some(app.clone())))
    }

    fn new(root: PathBuf, app: Option<tauri::AppHandle>) -> Self {
        let draft = Self {
            root,
            app,
            fields: Default::default(),
            errors: Default::default(),
            secrets: Default::default(),
            audio: Default::default(),
            calls: Default::default(),
        };
        draft.set("created_at", json!(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)));
        draft
    }

    #[cfg(test)]
    pub(crate) fn for_test(root: PathBuf) -> Self {
        Self::new(root, None)
    }

    pub(crate) fn set(&self, key: &str, value: Value) {
        if let Ok(mut fields) = self.fields.lock() {
            fields.insert(key.to_owned(), value);
        }
    }

    pub(crate) fn error(&self, value: Value) {
        if let Ok(mut errors) = self.errors.lock() {
            errors.push(value);
        }
    }

    pub(crate) fn secret(&self, key: &str) {
        // Shorter values would blank out ordinary words.
        if key.len() < 8 {
            return;
        }
        if let Ok(mut secrets) = self.secrets.lock() {
            if !secrets.iter().any(|known| known == key) {
                secrets.push(key.to_owned());
            }
        }
    }

    pub(crate) fn audio(&self, samples: &Arc<Vec<f32>>, sample_rate: u32) {
        if let Ok(mut audio) = self.audio.lock() {
            *audio = Some((samples.clone(), sample_rate));
        }
    }

    /// Saves in the background. The switches are read again, so a dictation that was
    /// running when the archive was turned off is not kept.
    pub(crate) fn save(self) {
        let work = move || {
            let (text, audio) = self.app.as_ref().map_or((true, true), switches);
            if text {
                self.write(audio);
            }
        };
        if cfg!(test) {
            work();
        } else {
            tauri::async_runtime::spawn_blocking(work);
        }
    }

    fn write(self, keep_audio: bool) {
        let mut state = guard();
        let result = self.try_write(keep_audio);
        *state = match result {
            Ok(()) => None,
            Err(error) => {
                log::warn!("dictation archive: a dictation was not saved: {error}");
                Some(format!("The last dictation was not saved: {error}"))
            }
        };
    }

    fn try_write(self, keep_audio: bool) -> Result<()> {
        let unlock = |_| anyhow::anyhow!("archive draft lock was poisoned");
        let mut fields = self.fields.into_inner().map_err(|_| unlock(()))?;
        let id = uuid::Uuid::new_v4().to_string();
        let calls = self.calls.lock().map_err(|_| unlock(()))?.clone();
        fields.insert("schema".into(), json!(SCHEMA_VERSION));
        fields.insert("id".into(), json!(id));
        fields.insert("source".into(), json!("live"));
        fields.insert("app_version".into(), json!(env!("CARGO_PKG_VERSION")));
        fields.insert("platform".into(), json!(std::env::consts::OS));
        fields.insert("cleanup_calls".into(), json!(calls));
        fields.insert("errors".into(), json!(self.errors.into_inner().map_err(|_| unlock(()))?));
        let audio = self.audio.into_inner().map_err(|_| unlock(()))?;
        // A discarded clip is silence or a stray tap, with nothing to replay.
        let audio = audio.filter(|_| keep_audio && fields.get("outcome") != Some(&json!("discarded")));
        fields.insert("missing".into(), if audio.is_some() { json!([]) } else { json!(["audio"]) });
        let mut payload = Value::Object(fields);
        scrub(&mut payload, &self.secrets.into_inner().map_err(|_| unlock(()))?);

        let conn = open(&self.root)?;
        let audio_file = match audio {
            Some((samples, rate)) => {
                let directory = self.root.join(AUDIO);
                create_private_dir(&directory)?;
                let name = format!("{id}.wav");
                std::fs::write(directory.join(&name), crate::media::audio::encode_wav(&samples, rate, 1)?)?;
                Some(name)
            }
            None => None,
        };
        let saved = conn.execute(
            "INSERT INTO records (id, created_at, source, history_uuid, audio_file, payload) VALUES (?1, ?2, 'live', ?3, ?4, ?5)",
            params![id, payload["created_at"].as_str(), payload["history_uuid"].as_str(), audio_file, payload.to_string()],
        );
        if let (Err(_), Some(name)) = (&saved, &audio_file) {
            let _ = std::fs::remove_file(self.root.join(AUDIO).join(name));
        }
        saved?;
        Ok(())
    }
}

/// Splits `api_used`, the only trace of models in older rows.
fn models_from_history(api_used: &str) -> (Option<&str>, Option<&str>) {
    let cleanup = api_used.split(';').find_map(|part| part.strip_prefix("cleanup="));
    let transcription = api_used.split(';').next()
        .map(|part| part.strip_prefix("primary=").unwrap_or(part))
        .map(|part| part.strip_suffix("/transcription").unwrap_or(part))
        .filter(|part| !part.is_empty() && !part.starts_with("cleanup="));
    (transcription, cleanup)
}

/// Copies saved history into the archive. Only reads `verenu.db`. Safe to repeat.
pub fn import_history(db: &super::db::Db, root: &Path) -> Result<ImportSummary> {
    // Collected first so a long import never holds up a dictation being saved.
    let rows = history_payloads(db)?;
    let _state = guard();
    let mut archive = open(root)?;
    let tx = archive.transaction()?;
    let mut summary = ImportSummary::default();
    for payload in rows {
        let inserted = tx.execute(
            "INSERT OR IGNORE INTO records (id, created_at, source, history_uuid, payload) VALUES (?1, ?2, 'history', ?3, ?4)",
            params![payload["id"].as_str(), payload["created_at"].as_str().unwrap_or_default(), payload["history_uuid"].as_str(), payload.to_string()],
        )?;
        if inserted == 1 { summary.imported += 1 } else { summary.already_archived += 1 }
    }
    tx.commit()?;
    Ok(summary)
}

fn history_payloads(db: &super::db::Db) -> Result<Vec<Value>> {
    let history = db.lock().map_err(|_| anyhow::anyhow!("Database lock was poisoned"))?;
    let mut payloads = Vec::new();
    let mut rows = history.prepare(
        "SELECT t.uuid, strftime('%Y-%m-%dT%H:%M:%SZ', t.created_at), t.raw_text, t.clean_text, t.duration_ms,
                t.api_used, t.app_name, t.context_id, t.website_domain, l.payload
           FROM transcriptions t LEFT JOIN dictation_logs l ON l.transcription_id = t.id
          WHERE t.raw_text <> '' ORDER BY t.id",
    )?;
    let mut rows = rows.query([])?;
    while let Some(row) = rows.next()? {
        let uuid: String = row.get(0)?;
        let created_at: Option<String> = row.get(1)?;
        let api_used: String = row.get(5)?;
        let log: Option<Value> = row.get::<_, Option<String>>(9)?.and_then(|text| serde_json::from_str(&text).ok());
        let (transcription_model, cleanup_model) = models_from_history(&api_used);
        let mut missing = NOT_IN_HISTORY.to_vec();
        if transcription_model.is_none() { missing.push("transcription_model"); }
        // No cleanup model means it was off, cached or failed. History cannot say which.
        if cleanup_model.is_none() { missing.extend(["cleanup_model", "cleanup_result"]); }
        if log.is_none() { missing.extend(["timings", "errors"]); }
        payloads.push(json!({
            "schema": SCHEMA_VERSION,
            "id": uuid::Uuid::new_v4().to_string(),
            "source": "history",
            "created_at": created_at,
            "history_uuid": uuid,
            "outcome": "saved",
            "raw_transcript": row.get::<_, String>(2)?,
            "output": row.get::<_, String>(3)?,
            "audio_ms": row.get::<_, i64>(4)?,
            "transcription_model": transcription_model,
            "cleanup_model": cleanup_model,
            "cleanup_result": cleanup_model.map(|_| "completed"),
            "app": {
                "process": row.get::<_, Option<String>>(6)?,
                "context_id": row.get::<_, Option<i64>>(7)?,
                "website": row.get::<_, Option<String>>(8)?,
            },
            "timings": log.as_ref().map(|log| json!({"total_ms": log["total_ms"], "stages": log["stages"]})),
            "errors": log.as_ref().map(|log| log["failures"].clone()),
            "missing": missing,
        }));
    }
    Ok(payloads)
}

fn directory_bytes(path: &Path) -> u64 {
    std::fs::read_dir(path).map_or(0, |entries| {
        entries.flatten().filter_map(|entry| entry.metadata().ok()).filter(|meta| meta.is_file()).map(|meta| meta.len()).sum()
    })
}

pub fn status(root: &Path) -> Result<ArchiveStatus> {
    let state = guard();
    let mut status = ArchiveStatus { last_error: state.clone(), ..Default::default() };
    if !exists(root) {
        return Ok(status);
    }
    let conn = open(root)?;
    (status.records, status.imported, status.recordings, status.oldest) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(source = 'history'), 0), COUNT(audio_file), MIN(created_at) FROM records",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    status.text_bytes = directory_bytes(root);
    status.audio_bytes = directory_bytes(&root.join(AUDIO));
    Ok(status)
}

/// Writes `records.jsonl` and an `audio` folder to a new private directory.
pub fn export(root: &Path, destination: &Path) -> Result<usize> {
    use std::io::Write;
    let _state = guard();
    anyhow::ensure!(exists(root), "The archive is empty");
    anyhow::ensure!(!destination.exists(), "The export folder already exists");
    create_private_dir(destination)?;
    let result = (|| {
        let conn = open(root)?;
        let mut file = std::io::BufWriter::new(std::fs::File::create(destination.join("records.jsonl"))?);
        let mut statement = conn.prepare("SELECT payload, audio_file FROM records ORDER BY created_at, id")?;
        let mut rows = statement.query([])?;
        let mut count = 0;
        while let Some(row) = rows.next()? {
            let mut payload: Value = serde_json::from_str(&row.get::<_, String>(0)?)?;
            if let Some(name) = row.get::<_, Option<String>>(1)? {
                create_private_dir(&destination.join(AUDIO))?;
                std::fs::copy(root.join(AUDIO).join(&name), destination.join(AUDIO).join(&name))
                    .context("a recording could not be copied")?;
                payload["audio_file"] = json!(format!("{AUDIO}/{name}"));
            }
            serde_json::to_writer(&mut file, &payload)?;
            file.write_all(b"\n")?;
            count += 1;
        }
        file.flush()?;
        Ok(count)
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(destination);
    }
    result
}

pub fn delete_all(root: &Path) -> Result<()> {
    let mut state = guard();
    match std::fs::remove_dir_all(root) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    *state = None;
    Ok(())
}

/// Deleting one dictation from history is a request to forget it, so the archive follows.
pub fn delete_history_copy(root: &Path, history_uuid: &str) -> Result<()> {
    let _state = guard();
    if !exists(root) {
        return Ok(());
    }
    let conn = open(root)?;
    let audio: Option<Option<String>> = conn
        .query_row("SELECT audio_file FROM records WHERE history_uuid = ?1", [history_uuid], |row| row.get(0))
        .optional()?;
    if let Some(name) = audio.flatten() {
        match std::fs::remove_file(root.join(AUDIO).join(name)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    conn.execute("DELETE FROM records WHERE history_uuid = ?1", [history_uuid])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("verenu-archive-test-{}", uuid::Uuid::new_v4())))
        }
        fn root(&self) -> PathBuf { self.0.join(DIRECTORY) }
        fn payloads(&self) -> Vec<Value> {
            let conn = open(&self.root()).unwrap();
            let mut statement = conn.prepare("SELECT payload FROM records ORDER BY created_at, id").unwrap();
            let rows = statement.query_map([], |row| row.get::<_, String>(0)).unwrap();
            rows.map(|row| serde_json::from_str(&row.unwrap()).unwrap()).collect()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    fn draft(fixture: &Fixture, outcome: &str) -> Draft {
        let draft = Draft::for_test(fixture.root());
        draft.set("outcome", json!(outcome));
        draft.set("raw_transcript", json!("um send it Tuesday"));
        draft.audio(&Arc::new(vec![0.1; 1600]), 16_000);
        draft
    }

    fn history() -> super::super::db::Db {
        let db = super::super::db::open(":memory:").unwrap();
        let entry = super::super::db::insert_transcription_with_website(
            &db, "um hello there", "Hello there.", 3, 1500,
            "groq/whisper-large-v3-turbo/transcription;cleanup=openai/gpt-6-luna", Some("editor"), None, None,
        ).unwrap();
        super::super::db::save_dictation_log(&db, entry.id, &json!({"total_ms": 900, "stages": [{"stage": "cleanup", "duration_ms": 400}], "failures": []})).unwrap();
        super::super::db::insert_transcription_with_website(
            &db, "second one", "Second one.", 2, 900, "local/parakeet-v3/transcription", None, None, None,
        ).unwrap();
        db
    }

    #[test]
    fn credentials_never_reach_the_archive() {
        let fixture = Fixture::new();
        let draft = draft(&fixture, "delivered");
        draft.secret("synthetic-key-123456");
        draft.secret("um");
        draft.error(json!({"message": "rejected key synthetic-key-123456"}));
        draft.calls.lock().unwrap().push(json!({"request": {"Api-Key": "other-synthetic", "messages": [{"content": "say synthetic-key-123456"}]}}));
        draft.save();
        let payload = fixture.payloads().remove(0);
        let text = payload.to_string();
        assert!(!text.contains("synthetic-key-123456") && !text.contains("other-synthetic"));
        assert_eq!(payload["cleanup_calls"][0]["request"]["messages"][0]["content"], "say [redacted]");
        assert_eq!(payload["raw_transcript"], "um send it Tuesday");
    }

    #[test]
    fn audio_is_kept_only_when_asked_and_only_for_real_dictations() {
        let fixture = Fixture::new();
        draft(&fixture, "delivered").write(false);
        assert_eq!(status(&fixture.root()).unwrap().recordings, 0);
        draft(&fixture, "discarded").write(true);
        assert_eq!(status(&fixture.root()).unwrap().recordings, 0);
        draft(&fixture, "delivered").write(true);
        let status = status(&fixture.root()).unwrap();
        assert_eq!((status.records, status.recordings), (3, 1));
        assert_eq!(status.audio_bytes, 44 + 3200);
        assert!(status.text_bytes > 0);
        assert_eq!(fixture.payloads().iter().filter(|payload| payload["missing"] == json!(["audio"])).count(), 2);
    }

    #[test]
    fn history_import_marks_what_it_cannot_know_and_never_duplicates() {
        let fixture = Fixture::new();
        let db = history();
        let before: i64 = db.lock().unwrap().query_row("SELECT total_changes()", [], |row| row.get(0)).unwrap();
        assert_eq!(import_history(&db, &fixture.root()).unwrap(), ImportSummary { imported: 2, already_archived: 0 });
        assert_eq!(import_history(&db, &fixture.root()).unwrap(), ImportSummary { imported: 0, already_archived: 2 });
        let after: i64 = db.lock().unwrap().query_row("SELECT total_changes()", [], |row| row.get(0)).unwrap();
        assert_eq!(before, after, "import must not write to history");

        let payloads = fixture.payloads();
        let first = payloads.iter().find(|payload| payload["raw_transcript"] == "um hello there").unwrap();
        assert_eq!(first["output"], "Hello there.");
        assert_eq!(first["transcription_model"], "groq/whisper-large-v3-turbo");
        assert_eq!(first["cleanup_model"], "openai/gpt-6-luna");
        assert_eq!(first["timings"]["total_ms"], 900);
        let missing = |payload: &Value, field: &str| payload["missing"].as_array().unwrap().contains(&json!(field));
        for field in ["prompt_inputs", "cleanup_calls", "settings", "app.profile"] {
            assert!(missing(first, field) && first.get(field).is_none(), "{field} must be marked, not guessed");
        }
        assert!(!missing(first, "timings"));
        let second = payloads.iter().find(|payload| payload["raw_transcript"] == "second one").unwrap();
        assert_eq!(second["cleanup_model"], Value::Null);
        assert!(["cleanup_model", "cleanup_result", "timings", "errors"].iter().all(|field| missing(second, field)));
    }

    #[test]
    fn a_live_record_is_not_imported_again() {
        let fixture = Fixture::new();
        let db = history();
        let uuid: String = db.lock().unwrap().query_row("SELECT uuid FROM transcriptions ORDER BY id LIMIT 1", [], |row| row.get(0)).unwrap();
        let live = draft(&fixture, "delivered");
        live.set("history_uuid", json!(uuid));
        live.save();
        assert_eq!(import_history(&db, &fixture.root()).unwrap(), ImportSummary { imported: 1, already_archived: 1 });
    }

    #[test]
    fn export_is_complete_and_private_and_delete_removes_everything() {
        let fixture = Fixture::new();
        draft(&fixture, "delivered").write(true);
        let destination = fixture.0.join("export");
        assert_eq!(export(&fixture.root(), &destination).unwrap(), 1);
        let line: Value = serde_json::from_str(std::fs::read_to_string(destination.join("records.jsonl")).unwrap().trim()).unwrap();
        assert!(destination.join(line["audio_file"].as_str().unwrap()).is_file());
        assert!(export(&fixture.root(), &destination).is_err(), "an export must not overwrite another");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for path in [&destination, &fixture.root()] {
                assert_eq!(std::fs::metadata(path).unwrap().permissions().mode() & 0o077, 0);
            }
        }
        delete_all(&fixture.root()).unwrap();
        assert!(!fixture.root().exists());
        assert_eq!(status(&fixture.root()).unwrap().records, 0);
        assert!(!fixture.root().exists(), "reading the status must not create an archive");
    }

    #[test]
    fn deleting_a_history_entry_deletes_its_archived_copy() {
        let fixture = Fixture::new();
        for uuid in ["keep", "drop"] {
            let draft = draft(&fixture, "delivered");
            draft.set("history_uuid", json!(uuid));
            draft.write(true);
        }
        delete_history_copy(&fixture.root(), "drop").unwrap();
        let status = status(&fixture.root()).unwrap();
        assert_eq!((status.records, status.recordings, status.audio_bytes), (1, 1, 3244));
        assert_eq!(fixture.payloads()[0]["history_uuid"], "keep");
    }

    #[test]
    fn archive_settings_stay_out_of_sync_backups_and_agent_writes() {
        use crate::data::store;
        for key in [store::DICTATION_ARCHIVE_ENABLED, store::DICTATION_ARCHIVE_AUDIO_ENABLED] {
            assert!(!crate::sync::engine::SYNCABLE_SETTINGS.contains(&key));
            assert!(!crate::commands::settings::is_exportable_setting_key(key));
            #[cfg(desktop)]
            assert!(!crate::agent_api::WRITABLE_SETTINGS.contains(&key));
            assert!(crate::commands::settings::validate_setting(key, &json!(true)).is_ok());
        }
    }
}
