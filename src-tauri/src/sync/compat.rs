//! Lets devices on different Verenu versions sync.
//!
//! Two builds may sync when each can read the data the other writes. That depends on the
//! data's shape and not on the app version, so each build states two numbers: the shape it
//! writes, and the oldest shape it can still merge.
//!
//! Adding is always safe. A device that gets a table or field it does not know keeps it,
//! passes it on, and sends it back when it changes the same row, so an older device in the
//! middle never erases what a newer one added. After an update it applies what it kept.

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{Map, Value};

use super::engine;
use super::protocol::SyncOp;
use super::store as sync_store;
use crate::data::db::CachedStatements as _;

/// Raise this when `SYNCED` changes, or when a device can be asked for something new.
/// 2 answers questions about apps (see `badges`).
/// 3 reads letters (see `introductions`) and says which changes it has (see `compare`).
/// 4 says how recent a word counter is, and how many words a deleted dictation had (see `word_counts`).
/// 5 hears which Verenu version is the newest (see `api::update_answers`).
/// 6 takes the GitHub username and contributions.
/// 7 says when everything it has is on its way, for **Sync now** (see `link`).
pub const DATA_VERSION: u32 = 7;
/// Raise this to `DATA_VERSION` only when older builds would damage or misread the new
/// data: a field was removed or changed its meaning. They then stop syncing until updated.
pub const OLDEST_DATA_VERSION: u32 = 1;

/// Every synced table with the fields this build understands. The compact link writes the
/// fields in this order and guesses each one from the ones before it. It writes a table as its
/// place in this list, so a table added here is misread by every build with a shorter list.
/// A new one belongs in `NAMED`, unless `transport::LINK` is raised too.
pub const SYNCED: &[(&str, &[&str])] = &[
    ("transcriptions", &["raw_text", "clean_text", "words", "spoken_words", "duration_ms", "api_used", "app_name", "website_domain", "context_uuid", "created_at", "activity_day", "activity_hour", "context_sources"]),
    ("api_calls", &["transcription_uuid", "task", "model", "provider", "audio_ms", "input_chars", "output_chars", "created_at", "activity_day"]),
    ("contexts", &["name", "is_everywhere", "icon", "tone", "cleanup_intensity", "color", "custom_instructions", "contextual_formatting_disabled", "paste_in_chunks", "t3_skill_mentions_disabled", "contextual_formatting_override", "send_phrase_override", "pinned_at", "created_at", "updated_at", "targets", "websites", "dictionary_uuids", "dictionary_entries", "snippet_uuids", "vocabulary_membership_dots", "metadata_stamp"]),
    ("dictionary", &["term", "replacement_confidence", "mistake", "auto_learned", "correction_count", "confidence_tier", "last_seen_at", "created_at", "restore_basis"]),
    ("vocabulary_membership_dots", &["context_uuid", "dictionary_uuid", "dictionary_term", "removed", "legacy"]),
    ("dictionary_corrections", &["context_uuid", "dictionary_uuid", "dictionary_term", "mistake", "auto_learned", "correction_count", "confidence_tier", "last_seen_at", "created_at"]),
    ("vocabulary_correction_versions", &["correction_uuid", "context_uuid", "dictionary_uuid", "dictionary_term", "mistake", "auto_learned", "created_at", "seen_retired", "seen_expired", "retired", "legacy"]),
    ("snippets", &["trigger", "expansion", "instructions", "use_count", "created_at"]),
    ("context_sub_apps", &["executable", "platform", "app_name", "label", "icon", "title_pattern", "match_mode", "context_uuid", "created_at"]),
    ("cleanup_cache", &["clean_text", "created", "expires", "snippet"]),
    ("cleanup_cache_rejection", &[]),
    ("vocabulary_expiration_usage", &["last_used_at"]),
    ("vocabulary_expiration_marks", &["cutoff", "deleted_at", "request_id", "policy_ts", "policy_origin"]),
    ("vocabulary_expiration_events", &["item_uuid", "cutoff", "deleted_at", "policy_ts", "policy_origin", "version_ids"]),
    ("vocabulary_identity_links", &["left_uuid", "right_uuid"]),
    ("vocabulary_correction_decisions", &["winner_version", "loser_version"]),
    ("vocabulary_review_payloads", &["dictionary_uuid", "payload", "ts_ms"]),
    ("transcription_receipts", &["uuid", "day", "hour", "context_uuid", "words", "spoken_words", "duration_ms", "counted", "hourly_counted", "context_sources"]),
    ("call_receipts", &["uuid", "transcription_uuid", "day", "context_uuid", "model", "provider", "task", "audio_ms", "input_chars", "output_chars", "counted", "context_sources"]),
    ("held_transcriptions", &["raw_text", "clean_text", "words", "spoken_words", "duration_ms", "api_used", "app_name", "website_domain", "context_uuid", "created_at", "activity_day", "activity_hour", "context_sources"]),
    ("held_hourly_transcriptions", &["raw_text", "clean_text", "words", "spoken_words", "duration_ms", "api_used", "app_name", "website_domain", "context_uuid", "created_at", "activity_day", "activity_hour", "context_sources"]),
    ("held_api_calls", &["transcription_uuid", "task", "model", "provider", "audio_ms", "input_chars", "output_chars", "created_at", "activity_day"]),
    ("user_deleted_transcription", &[]),
    ("dictionary_natural_key", &[]),
];

/// Tables that came later. The compact link writes their names, which older builds can read,
/// so they keep such a change and pass it on.
const NAMED: &[(&str, &[&str])] = &[("deleted_words", &["words", "turn"])];

pub fn synced_fields(table: &str) -> Option<&'static [&'static str]> {
    SYNCED.iter().chain(NAMED).find(|(name, _)| *name == table).map(|(_, fields)| *fields)
}

/// What a device says about itself. Builds from before this check send no data versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Build<'a> { pub app_version: &'a str, pub data: Option<(u32, u32)> }

impl<'a> Build<'a> {
    pub fn new(app_version: &'a str, writes: u32, oldest: u32) -> Self {
        Self { app_version, data: (writes > 0).then_some((writes, oldest)) }
    }
}

/// Which device has to be updated before the two can sync. The text is what people read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outdated { Here, There }

impl std::error::Error for Outdated {}

impl std::fmt::Display for Outdated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Here => "Verenu on this device is too old to sync with the other one. Update Verenu here and try again.",
            Self::There => "Verenu on the other device is too old to sync with this one. Update Verenu there and try again.",
        })
    }
}

impl Outdated {
    /// The same refusal in words that are right on the other device.
    pub fn seen_from_there(self) -> Self {
        match self { Self::Here => Self::There, Self::There => Self::Here }
    }
}

pub fn check(local: Build, remote: Build) -> std::result::Result<(), Outdated> {
    match (local.data, remote.data) {
        (Some((_, oldest)), Some((remote_writes, _))) if remote_writes < oldest => Err(Outdated::There),
        (Some((writes, _)), Some((_, remote_oldest))) if writes < remote_oldest => Err(Outdated::Here),
        (Some(_), Some(_)) => Ok(()),
        // The older build refuses every other version itself, so agreeing here would not help.
        _ if !local.app_version.is_empty() && local.app_version == remote.app_version => Ok(()),
        (None, Some(_)) => Err(Outdated::Here),
        _ => Err(Outdated::There),
    }
}

/// Runs on every start, after the synced tables exist.
pub(crate) fn ensure_schema(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(TABLES)?;
    // Deleting a row here must also delete what a newer version said about it.
    for table in ["transcriptions", "api_calls", "contexts", "dictionary", "dictionary_corrections", "snippets", "context_sub_apps"] {
        conn.execute_batch(&format!("CREATE TRIGGER IF NOT EXISTS sync_forget_{table} AFTER DELETE ON {table} BEGIN
            DELETE FROM sync_unknown_fields WHERE table_name='{table}' AND row_uuid=OLD.uuid; END;"))?;
    }
    Ok(())
}

const TABLES: &str = "
    CREATE TABLE IF NOT EXISTS sync_unknown_fields (
      table_name TEXT NOT NULL, row_uuid TEXT NOT NULL, fields TEXT NOT NULL,
      PRIMARY KEY(table_name, row_uuid)) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS sync_unknown_ops (
      table_name TEXT NOT NULL, row_uuid TEXT NOT NULL, op TEXT NOT NULL,
      PRIMARY KEY(table_name, row_uuid)) WITHOUT ROWID;";

/// Remembers the fields of an applied row that this build has no column for.
pub(super) fn keep_unknown_fields(conn: &Connection, op: &SyncOp, row_uuid: &str) -> Result<()> {
    let Some(known) = synced_fields(&op.table) else { return Ok(()) };
    conn.execute_cached("DELETE FROM sync_unknown_ops WHERE table_name=?1 AND row_uuid=?2", params![op.table, op.row_uuid])?;
    let unknown: Map<String, Value> = op.payload.as_ref().and_then(Value::as_object)
        .map(|payload| payload.iter().filter(|(key, _)| !known.contains(&key.as_str())).map(|(key, value)| (key.clone(), value.clone())).collect())
        .unwrap_or_default();
    if unknown.is_empty() {
        conn.execute_cached("DELETE FROM sync_unknown_fields WHERE table_name=?1 AND row_uuid=?2", params![op.table, row_uuid])?;
    } else {
        conn.execute_cached("INSERT OR REPLACE INTO sync_unknown_fields(table_name,row_uuid,fields) VALUES (?1,?2,?3)", params![op.table, row_uuid, Value::Object(unknown).to_string()])?;
    }
    Ok(())
}

pub(super) fn add_unknown_fields(conn: &Connection, table: &str, row_uuid: &str, payload: &mut Value) -> Result<()> {
    let Some(payload) = payload.as_object_mut() else { return Ok(()) };
    let fields: Option<String> = conn.query_row_cached("SELECT fields FROM sync_unknown_fields WHERE table_name=?1 AND row_uuid=?2", params![table, row_uuid], |r| r.get(0)).optional()?;
    if let Some(fields) = fields {
        for (key, value) in serde_json::from_str::<Map<String, Value>>(&fields)? { payload.entry(key).or_insert(value); }
    }
    Ok(())
}

/// Keeps a whole change this build cannot apply. Changes to unknown tables are also logged,
/// so they reach other devices. A change to a known table is not: the log would pair its
/// time stamp with the row as it is here.
pub(super) fn keep_unknown_op(conn: &Connection, op: &SyncOp) -> Result<bool> {
    let previous = unknown_op(conn, &op.table, &op.row_uuid)?;
    if previous.is_some_and(|previous| op.stamp() <= previous.stamp()) { return Ok(false); }
    conn.execute_cached("INSERT OR REPLACE INTO sync_unknown_ops(table_name,row_uuid,op) VALUES (?1,?2,?3)",
        params![op.table, op.row_uuid, serde_json::to_string(op)?])?;
    if synced_fields(&op.table).is_none() { sync_store::append_op(conn, op, op.ts_ms, &op.origin, op.origin_seq)?; }
    Ok(true)
}

pub(super) fn unknown_op(conn: &Connection, table: &str, row_uuid: &str) -> Result<Option<SyncOp>> {
    let op: Option<String> = conn.query_row_cached("SELECT op FROM sync_unknown_ops WHERE table_name=?1 AND row_uuid=?2", params![table, row_uuid], |r| r.get(0)).optional()?;
    Ok(op.map(|op| serde_json::from_str(&op)).transpose()?)
}

/// Applies what earlier builds could only keep. Runs on every start.
pub fn apply_kept(conn: &Connection) -> Result<usize> {
    let rows = conn.prepare("SELECT table_name,row_uuid,fields FROM sync_unknown_fields")?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut ops = Vec::new();
    for (table, row_uuid, fields) in rows {
        let known = synced_fields(&table).unwrap_or_default();
        if !serde_json::from_str::<Map<String, Value>>(&fields)?.keys().any(|key| known.contains(&key.as_str())) { continue; }
        let Some((ts_ms, origin, origin_seq)) = sync_store::latest_op_stamp(conn, &table, &row_uuid)? else { continue };
        let Some(mut payload) = engine::stored_payload(conn, &table, &row_uuid)? else { continue };
        for (key, value) in serde_json::from_str::<Map<String, Value>>(&fields)? { payload[key] = value; }
        // The row keeps its time stamp. Without this its own log entry would outrank it.
        conn.execute("DELETE FROM sync_log WHERE table_name=?1 AND row_uuid=?2", params![table, row_uuid])?;
        ops.push(SyncOp { table, row_uuid, op: "upsert".into(), ts_ms, origin, origin_seq, payload: Some(payload) });
    }
    let kept = conn.prepare("SELECT op FROM sync_unknown_ops")?
        .query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    for op in kept {
        let op: SyncOp = serde_json::from_str(&op)?;
        if synced_fields(&op.table).is_none() { continue; }
        conn.execute("DELETE FROM sync_unknown_ops WHERE table_name=?1 AND row_uuid=?2", params![op.table, op.row_uuid])?;
        if sync_store::latest_op_stamp(conn, &op.table, &op.row_uuid)?.is_some_and(|stamp| (stamp.0, stamp.1.as_str(), stamp.2) == op.stamp()) {
            conn.execute("DELETE FROM sync_log WHERE table_name=?1 AND row_uuid=?2", params![op.table, op.row_uuid])?;
        }
        ops.push(op);
    }
    if ops.is_empty() { return Ok(0); }
    Ok(engine::apply_separately(conn, &ops, None)?.applied)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::data::db;

    /// Rows as the app really makes them, so a new column or table shows up here.
    pub fn real_rows() -> Vec<SyncOp> {
        let source = db::open(":memory:").unwrap();
        sync_store::ensure_self_identity(&source.lock().unwrap(), "11111111-1111-4111-8111-111111111111", "source").unwrap();
        let context = db::insert_context_returning(&source, "Team chat", Some("chat"), Some("formal"), None, Some("Use short sentences."), false).unwrap();
        db::assign_context_website(&source, context.id, "chat.example").unwrap();
        db::insert_dictionary_entry_returning(&source, "Kowalski", Some("Cowalski"), Some(context.id)).unwrap();
        db::insert_snippet_returning(&source, "sig", "Best regards from the team", "", Some(context.id)).unwrap();
        let raw = "um, can we move the meeting to Thursday afternoon, I have another call at the same time";
        let clean = "Can we move the meeting to Thursday afternoon? I have another call at the same time.";
        let used = "groq/whisper-large-v3-turbo;cleanup=groq/openai/gpt-oss-120b";
        let entry = db::insert_transcription_with_metrics(&source, raw, clean, 0, 6200, used, Some("slack"), Some(context.id), None, Some((0, 0))).unwrap();
        db::insert_api_calls(&source, &db::build_api_calls(entry.id, &entry.created_at, used, 6200, raw, clean)).unwrap();
        let conn = source.lock().unwrap();
        engine::collect_ops(&conn, 0, false, 1000, &mut engine::SnapshotProgress::default()).unwrap().0
    }

    #[test]
    fn every_synced_field_is_listed() {
        let rows = real_rows();
        assert!(rows.iter().any(|op| op.table == "transcriptions"));
        for op in rows {
            let known = synced_fields(&op.table).unwrap_or_else(|| panic!("add {} to SYNCED", op.table));
            for key in op.payload.iter().filter_map(Value::as_object).flat_map(Map::keys) {
                assert!(known.contains(&key.as_str()), "add {}.{key} to SYNCED", op.table);
            }
        }
    }

    #[test]
    fn changing_the_synced_fields_changes_the_data_version() {
        use sha2::Digest as _;
        let digest = sha2::Sha256::digest(format!("{DATA_VERSION} {SYNCED:?} {NAMED:?}"));
        assert_eq!(digest[..4], [28, 212, 163, 3], "raise DATA_VERSION, then update this digest");
    }

    fn build(app: &str, data: Option<(u32, u32)>) -> Build<'_> { Build { app_version: app, data } }

    #[test]
    fn versions_may_differ_while_the_data_fits() {
        let local = build("1.2.3", Some((5, 3)));
        check(local, build("1.9.0-nightly.4", Some((5, 3)))).unwrap();
        check(local, build("1.1.0", Some((3, 1)))).unwrap();
        check(local, build("2.0.0", Some((9, 5)))).unwrap();
        for (remote, outdated) in [(build("1.0.0", Some((2, 1))), Outdated::There), (build("3.0.0", Some((9, 6))), Outdated::Here)] {
            assert_eq!(check(local, remote), Err(outdated));
            // Both devices name the same one.
            assert_eq!(check(remote, local), Err(outdated.seen_from_there()));
        }
    }

    #[test]
    fn builds_without_data_versions_still_need_the_same_app_version() {
        let local = build("1.2.3", Some((5, 3)));
        check(local, build("1.2.3", None)).unwrap();
        for version in ["1.2.4", "1.2.3-beta.1", ""] {
            assert_eq!(check(local, build(version, None)), Err(Outdated::There));
        }
        assert!(check(build("", None), build("", None)).is_err());
    }
}
