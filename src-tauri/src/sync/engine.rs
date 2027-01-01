use anyhow::{anyhow, Context as _, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::data::db::{self, word_counts::{self, WordCounter}, CachedStatements as _};
use crate::data::store;
use crate::DbHandle;

use std::sync::Arc;

use super::badges::Badges;
use super::compat::{self, Build};
use super::ledger::Item;
use super::limits::Kind;
use super::protocol::{
    read_message, send_message, DeviceStatsDto, DictionaryCorrectionRow, Hello, Message, OpsBatch,
    PullRequest, SettingRecord, StatsExchange, SyncOp, OPS_PER_BATCH, PROTOCOL_VERSION,
    SNAPSHOT_ROW_CHUNK,
};
use super::store as sync_store;
use super::store::{latest_op_stamp as latest_stamp, SyncPeer};

#[derive(Debug, Default, Clone, Copy)]
pub struct SnapshotProgress {
    pub stage: u8,
    pub last_id: i64,
    pub origin_seq: Option<i64>,
    pub start_cursor: Option<i64>,
}

pub const SYNCABLE_SETTINGS: &[&str] = &[
    store::TRANSCRIPTION_LANGUAGE,
    store::GITHUB_USERNAME,
    store::CLEANUP_ENABLED,
    store::VOICE_COMMANDS_ENABLED,
    store::SEND_PHRASE_ENABLED,
    store::SEND_PHRASE,
    store::DEFAULT_TONE,
    store::CLEANUP_INTENSITY,
    store::AUTO_LEARN_ENABLED,
    store::AUTO_LEARN_EVENT_MODE,
    store::CONTEXTUAL_FORMATTING,
    store::CLEANUP_PROMPT_OVERRIDE,
    store::VERENU_SERVICE_CHECKS_ENABLED,
    store::GROUP_SUGGESTION_DONE,
];

/// The settings that count as chosen when two devices pair. Not these, or a device that has none
/// would keep out the GitHub username, or the answer to the offer for groups, that the other has.
pub(super) fn settings_chosen_by_pairing() -> Vec<String> {
    SYNCABLE_SETTINGS.iter().filter(|key| !NEW_IN_6.contains(key)).map(|key| key.to_string()).collect()
}

/// Settings that data version 6 takes, and an older one would drop.
const NEW_IN_6: [&str; 2] = [store::GITHUB_USERNAME, store::GROUP_SUGGESTION_DONE];
const UNRESOLVED_APP_PREFIX: &str = "?::";
const NATURAL_KEY_TOMBSTONE_TABLE: &str = "dictionary_natural_key";
const USER_DELETED_TRANSCRIPTION: &str = word_counts::USER_DELETED;
/// The data version that says how recent a word counter is.
const WORD_COUNTS_SINCE: u32 = 4;
/// The data version that takes news.
const NEWS_SINCE: u32 = 5;
/// The data version that takes the GitHub username, and the answer to the offer for context groups.
const GITHUB_SINCE: u32 = 6;
const VOCABULARY_POLICY: &str = "vocabulary_expiration_policy";
const VOCABULARY_TOPOLOGY: &str = "vocabulary_expiration_topology";

#[derive(Serialize, Deserialize)]
struct VocabularyTopology {
    device: String,
    version: i64,
    policy_ts: i64,
    policy_origin: String,
    peers: Vec<String>,
}

#[derive(Serialize, Deserialize)]
struct VocabularyMembershipDot {
    context_uuid: String,
    dictionary_uuid: String,
    dictionary_term: String,
    removed: bool,
    legacy: bool,
}

pub(crate) fn vocabulary_review_key(kind: &str, row_uuid: &str, origin: &str, origin_seq: i64) -> Result<String> {
    Ok(serde_json::to_string(&(kind, row_uuid, origin, origin_seq))?)
}

fn vocabulary_review_parts(key: &str) -> Result<(String,String,String,i64)> {
    anyhow::ensure!(key.len() <= 1024, "invalid vocabulary review identity");
    let parts: (String,String,String,i64) = serde_json::from_str(key)?;
    anyhow::ensure!(matches!(parts.0.as_str(), "dictionary" | "correction") && !parts.1.is_empty() && parts.1.len() <= 128 && parts.2.len() <= 128 && parts.3 >= 0, "invalid vocabulary review identity");
    Ok(parts)
}

#[derive(Serialize, Deserialize)]
struct VocabularyCorrectionVersion {
    correction_uuid: String,
    context_uuid: String,
    dictionary_uuid: String,
    dictionary_term: String,
    mistake: String,
    auto_learned: bool,
    created_at: String,
    seen_retired: String,
    seen_expired: String,
    retired: bool,
    legacy: bool,
}

fn vocabulary_topology(conn: &Connection) -> Result<SettingRecord> {
    let device = sync_store::self_uuid(conn)?.unwrap_or_default();
    let policy = vocabulary_policy(conn)?;
    let peers = conn.prepare("SELECT device_uuid FROM sync_peers ORDER BY device_uuid")?
        .query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let previous: Option<i64> = conn.query_row("SELECT version FROM vocabulary_policy_topology WHERE device_uuid=?1", [&device], |r| r.get(0)).optional()?;
    let peers = serde_json::to_string(&peers)?;
    let unchanged: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM vocabulary_policy_topology WHERE device_uuid=?1 AND policy_ts=?2 AND policy_origin=?3 AND peers=?4)", params![device,policy.ts_ms,policy.origin,peers], |r| r.get(0))?;
    let version = if unchanged { previous.unwrap_or(0) } else { sync_store::now_ms().max(previous.unwrap_or(0) + 1) };
    if !unchanged { conn.execute("INSERT INTO vocabulary_policy_topology(device_uuid,version,policy_ts,policy_origin,peers) VALUES (?1,?2,?3,?4,?5) ON CONFLICT(device_uuid) DO UPDATE SET version=excluded.version,policy_ts=excluded.policy_ts,policy_origin=excluded.policy_origin,peers=excluded.peers", params![device,version,policy.ts_ms,policy.origin,peers])?; }
    let rows = conn.prepare("SELECT device_uuid,version,policy_ts,policy_origin,peers FROM vocabulary_policy_topology")?
        .query_map([], |r| Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,i64>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let records = rows.into_iter().map(|(device,version,policy_ts,policy_origin,peers)| Ok(VocabularyTopology { device,version,policy_ts,policy_origin,peers: serde_json::from_str(&peers)? })).collect::<Result<Vec<_>>>()?;
    Ok(SettingRecord { key: VOCABULARY_TOPOLOGY.into(), value: serde_json::to_value(records)?, ts_ms: 0, origin: String::new() })
}

fn apply_vocabulary_topology(conn: &Connection, settings: &[SettingRecord]) -> Result<()> {
    let Some(record) = settings.iter().find(|r| r.key == VOCABULARY_TOPOLOGY) else { return Ok(()); };
    let records: Vec<VocabularyTopology> = serde_json::from_value(record.value.clone())?;
    let own = sync_store::self_uuid(conn)?.unwrap_or_default();
    for entry in records {
        if entry.device == own { continue; }
        let peers = serde_json::to_string(&entry.peers)?;
        let prior: Option<(i64,i64,String,String)> = conn.query_row("SELECT version,policy_ts,policy_origin,peers FROM vocabulary_policy_topology WHERE device_uuid=?1", [&entry.device], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).optional()?;
        if prior.as_ref().is_some_and(|p| p.0 >= entry.version) { continue; }
        if prior.as_ref().is_none_or(|p| p.1 != entry.policy_ts || p.2 != entry.policy_origin || p.3 != peers) {
            conn.execute("UPDATE vocabulary_expiration_settings SET tracking_since=datetime('now') WHERE id=1", [])?;
        }
        conn.execute("INSERT INTO vocabulary_policy_topology(device_uuid,version,policy_ts,policy_origin,peers) VALUES (?1,?2,?3,?4,?5) ON CONFLICT(device_uuid) DO UPDATE SET version=excluded.version,policy_ts=excluded.policy_ts,policy_origin=excluded.policy_origin,peers=excluded.peers", params![entry.device,entry.version,entry.policy_ts,entry.policy_origin,peers])?;
    }
    Ok(())
}

pub(crate) fn vocabulary_topology_pending(conn: &Connection) -> Result<bool> {
    let policy = vocabulary_policy(conn)?;
    let own = sync_store::self_uuid(conn)?.unwrap_or_default();
    let mut pending = conn.prepare("SELECT device_uuid FROM sync_peers")?.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    let mut visited = std::collections::HashSet::new();
    visited.insert(own);
    while let Some(device) = pending.pop() {
        if !visited.insert(device.clone()) { continue; }
        let report: Option<(i64,String,String)> = conn.query_row("SELECT policy_ts,policy_origin,peers FROM vocabulary_policy_topology WHERE device_uuid=?1", [&device], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
        let Some((ts,origin,peers)) = report else { return Ok(true); };
        if (ts,origin.as_str()) != (policy.ts_ms,policy.origin.as_str()) { return Ok(true); }
        pending.extend(serde_json::from_str::<Vec<String>>(&peers)?);
    }
    Ok(false)
}

pub(crate) fn stamp_vocabulary_policy(conn: &Connection) -> Result<()> {
    let previous = sync_store::get_setting_stamp(conn, VOCABULARY_POLICY)?.map(|s| s.ts_ms).unwrap_or(0);
    let origin = sync_store::self_uuid(conn)?.unwrap_or_default();
    sync_store::set_setting_stamp(conn, VOCABULARY_POLICY, sync_store::now_ms().max(previous + 1), &origin)?;
    conn.execute("INSERT OR IGNORE INTO vocabulary_policy_retained SELECT DISTINCT request_id FROM vocabulary_expiration_marks", [])?;
    Ok(())
}

pub(crate) fn vocabulary_policy(conn: &Connection) -> Result<SettingRecord> {
    let days: Option<i64> = conn.query_row("SELECT days FROM vocabulary_expiration_settings WHERE id=1", [], |r| r.get(0))?;
    let stamp = sync_store::get_setting_stamp(conn, VOCABULARY_POLICY)?;
    let retained = conn.prepare("SELECT request_id FROM vocabulary_policy_retained ORDER BY request_id")?.query_map([], |r| r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(SettingRecord { key: VOCABULARY_POLICY.into(), value: serde_json::json!({"days":days,"retained":retained}), ts_ms: stamp.as_ref().map(|s| s.ts_ms).unwrap_or(0), origin: stamp.map(|s| s.origin).unwrap_or_default() })
}

fn apply_vocabulary_policy(conn: &Connection, peer: &str, settings: &[SettingRecord]) -> Result<bool> {
    let Some(remote) = settings.iter().find(|record| record.key == VOCABULARY_POLICY) else { return Ok(false); };
    let days_value = remote.value.get("days").unwrap_or(&remote.value);
    let days = if days_value.is_null() { None } else {
        let value = days_value.as_i64().ok_or_else(|| anyhow!("invalid vocabulary expiration policy"))?;
        if !(7..=60).contains(&value) { return Err(anyhow!("invalid vocabulary expiration policy")); }
        Some(value)
    };
    let local = vocabulary_policy(conn)?;
    let mut changed = false;
    if (remote.ts_ms, remote.origin.as_str()) > (local.ts_ms, local.origin.as_str()) {
        let retained: Vec<String> = match remote.value.get("retained") { Some(value) => serde_json::from_value(value.clone())?, None => Vec::new() };
        if retained.iter().any(|id| Uuid::parse_str(id).is_err()) { return Err(anyhow!("invalid retained vocabulary expiration")); }
        conn.execute("DELETE FROM vocabulary_policy_retained", [])?;
        for id in retained { conn.execute("INSERT OR IGNORE INTO vocabulary_policy_retained(request_id) VALUES (?1)", [id])?; }
        conn.execute("DELETE FROM vocabulary_expiration_marks WHERE (policy_ts < ?1 OR (policy_ts = ?1 AND policy_origin < ?2)) AND request_id NOT IN (SELECT request_id FROM vocabulary_policy_retained)", params![remote.ts_ms,remote.origin])?;
        conn.execute("UPDATE vocabulary_expiration_settings SET days=?1, tracking_since=datetime('now') WHERE id=1", [days])?;
        sync_store::set_setting_stamp(conn, VOCABULARY_POLICY, remote.ts_ms, &remote.origin)?;
        changed = true;
    }
    let current = vocabulary_policy(conn)?;
    let previous: Option<(i64, String)> = conn.query_row("SELECT ts_ms,origin FROM vocabulary_policy_peer WHERE device_uuid=?1", [peer], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
    if (remote.ts_ms, remote.origin.as_str()) == (current.ts_ms, current.origin.as_str()) && previous.as_ref().is_none_or(|p| (p.0,p.1.as_str()) != (remote.ts_ms,remote.origin.as_str())) {
        conn.execute("UPDATE vocabulary_expiration_settings SET tracking_since=datetime('now') WHERE id=1", [])?;
    }
    conn.execute("INSERT INTO vocabulary_policy_peer(device_uuid,ts_ms,origin) VALUES (?1,?2,?3) ON CONFLICT(device_uuid) DO UPDATE SET ts_ms=excluded.ts_ms,origin=excluded.origin", params![peer,remote.ts_ms,remote.origin])?;
    Ok(changed)
}

pub(crate) fn cleanup_cache_send_gate() -> &'static tokio::sync::RwLock<()> {
    static GATE: std::sync::OnceLock<tokio::sync::RwLock<()>> = std::sync::OnceLock::new();
    GATE.get_or_init(|| tokio::sync::RwLock::new(()))
}

type ExistingCorrection = (i64, Option<String>, bool, i64, String, Option<String>);
type CorrectionTarget = (i64, Option<String>, i64, bool);
type CorrectionIdentity = (i64, i64, i64, String, bool);

pub trait SyncHost: Send + Sync {
    fn device_uuid(&self) -> String;
    fn device_name(&self) -> String;
    fn app_version(&self) -> String;
    /// The data version this build writes and the oldest one it merges. See `compat`.
    fn data_versions(&self) -> (u32, u32) { (compat::DATA_VERSION, compat::OLDEST_DATA_VERSION) }
    fn history_retention_days(&self) -> Option<i64> { None }
    fn settings_payload(&self) -> Result<Vec<SettingRecord>>;
    /// Names and icons of apps, if this device exchanges them.
    fn badges(&self) -> Option<Arc<Badges>> { None }
    /// Where another paired device was seen, for one that is being linked with it.
    fn places(&self, _device: &str) -> Vec<std::net::SocketAddr> { Vec::new() }
    /// What this device learned on the internet, so that the others do not have to ask.
    fn news(&self) -> Vec<(String, serde_json::Value)> { Vec::new() }
    fn hear_news(&self, _key: &str, _value: &serde_json::Value) {}
    /// Counts a message from `peer`, and tells when the next one may be read.
    fn pace(&self, _peer: &str, _kind: Kind) -> Option<tokio::time::Instant> { None }
    /// Whether this version accepts the value. A newer one may offer more choices.
    fn check_setting(&self, _key: &str, _value: &serde_json::Value) -> Result<(), String> { Ok(()) }
    fn apply_remote_setting(&self, key: &str, value: &serde_json::Value) -> Result<(), String>;
    fn apply_remote_settings(
        &self,
        settings: &[(String, serde_json::Value)],
    ) -> Result<(), String> {
        for (key, value) in settings {
            self.apply_remote_setting(key, value)?;
        }
        Ok(())
    }
    fn resolve_app_target(&self, source: &str) -> Option<String> {
        Some(source.to_string())
    }
    fn resolve_app_target_with_metadata(
        &self,
        source: &str,
        app_name: Option<&str>,
        developer: Option<&str>,
    ) -> Option<(String, Option<String>, Option<String>)> {
        self.resolve_app_target(source).map(|resolved| {
            (
                resolved,
                app_name.map(str::to_string),
                developer.map(str::to_string),
            )
        })
    }
}

pub fn unresolved_app_target(source: &str) -> String {
    format!(
        "{UNRESOLVED_APP_PREFIX}{}",
        source.trim_start_matches(UNRESOLVED_APP_PREFIX)
    )
}

pub(super) fn resolve_context_targets_in_ops(host: &dyn SyncHost, ops: Vec<SyncOp>) -> Vec<SyncOp> {
    ops.into_iter()
        .map(|mut op| {
            if op.table == "context_sub_apps" && op.op != "delete" {
                if let Some(map) = op.payload.as_mut().and_then(serde_json::Value::as_object_mut) {
                    if let Some(source) = map.get("executable").and_then(|v| v.as_str()).map(str::to_string) {
                        let app_name = map.get("app_name").and_then(|v| v.as_str()).map(str::to_string);
                        let (resolved, resolved_name) = host
                            .resolve_app_target_with_metadata(&source, app_name.as_deref(), None)
                            .map(|(resolved, name, _)| (resolved, name))
                            .unwrap_or_else(|| (unresolved_app_target(&source), app_name.clone()));
                        let platform = if resolved.starts_with(UNRESOLVED_APP_PREFIX) {
                            None
                        } else {
                            db::current_platform_tag()
                        };
                        map.insert("executable".into(), serde_json::json!(resolved));
                        map.insert("app_name".into(), serde_json::json!(resolved_name));
                        map.insert("platform".into(), serde_json::json!(platform));
                    }
                }
                return op;
            }
            if op.table != "contexts" || op.op == "delete" {
                return op;
            }
            if let Some(targets) = op
                .payload
                .as_mut()
                .and_then(|payload| payload.get_mut("targets"))
                .and_then(serde_json::Value::as_array_mut)
            {
                for target in targets {
                    let (source, app_name, developer) = match target {
                        serde_json::Value::String(s) => (Some(s.clone()), None, None),
                        serde_json::Value::Object(map) => (
                            map.get("executable")
                                .and_then(|v| v.as_str())
                                .map(str::to_string),
                            map.get("app_name")
                                .and_then(|v| v.as_str())
                                .map(str::to_string),
                            map.get("developer")
                                .and_then(|v| v.as_str())
                                .map(str::to_string),
                        ),
                        _ => (None, None, None),
                    };
                    let Some(source) = source else { continue };
                    let (resolved, resolved_name, resolved_developer) = host
                        .resolve_app_target_with_metadata(
                            &source,
                            app_name.as_deref(),
                            developer.as_deref(),
                        )
                        .unwrap_or_else(|| {
                            (
                                unresolved_app_target(&source),
                                app_name.clone(),
                                developer.clone(),
                            )
                        });
                    let platform = if resolved.starts_with(UNRESOLVED_APP_PREFIX) {
                        None
                    } else {
                        db::current_platform_tag()
                    };
                    *target = serde_json::json!({
                        "executable": resolved,
                        "platform": platform,
                        "app_name": resolved_name,
                        "developer": resolved_developer,
                    });
                }
            }
            op
        })
        .collect()
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DictionaryRow {
    pub term: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replacement_confidence: Option<String>,
    #[serde(default)]
    pub mistake: Option<String>,
    #[serde(default)]
    pub auto_learned: bool,
    #[serde(default)]
    pub correction_count: i64,
    #[serde(default = "default_confidence_tier")]
    pub confidence_tier: String,
    #[serde(default)]
    pub last_seen_at: Option<String>,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restore_basis: Option<DictionaryRestoreBasis>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DictionaryRestoreBasis { pub origin: String, pub origin_seq: i64 }

fn default_confidence_tier() -> String {
    "low".to_string()
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SnippetRow {
    pub trigger: String,
    pub expansion: String,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub use_count: i64,
    pub created_at: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(untagged)]
pub enum TargetEntry {
    Legacy(String),
    Tagged {
        executable: String,
        #[serde(default)]
        platform: Option<String>,
        #[serde(default)]
        app_name: Option<String>,
        #[serde(default)]
        developer: Option<String>,
    },
}

impl TargetEntry {
    fn executable(&self) -> &str {
        match self {
            TargetEntry::Legacy(exe) => exe,
            TargetEntry::Tagged { executable, .. } => executable,
        }
    }

    fn platform(&self) -> Option<&str> {
        match self {
            TargetEntry::Legacy(_) => None,
            TargetEntry::Tagged { platform, .. } => platform.as_deref(),
        }
    }

    fn app_name(&self) -> Option<&str> {
        match self {
            TargetEntry::Legacy(_) => None,
            TargetEntry::Tagged { app_name, .. } => app_name.as_deref(),
        }
    }

    fn developer(&self) -> Option<&str> {
        match self {
            TargetEntry::Legacy(_) => None,
            TargetEntry::Tagged { developer, .. } => developer.as_deref(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ContextAggregate {
    pub name: String,
    #[serde(default)]
    pub is_everywhere: bool,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub tone: Option<String>,
    #[serde(default)]
    pub cleanup_intensity: Option<String>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub custom_instructions: Option<String>,
    #[serde(default)]
    pub contextual_formatting_disabled: bool,
    #[serde(default)]
    pub paste_in_chunks: bool,
    #[serde(default)]
    pub t3_skill_mentions_disabled: Option<bool>,
    pub contextual_formatting_override: Option<bool>,
    /// The outer `None` is a device that does not know this setting yet. Its edits leave it alone.
    #[serde(default, deserialize_with = "db::present_nullable", skip_serializing_if = "Option::is_none")]
    pub send_phrase_override: Option<Option<bool>>,
    #[serde(default)]
    pub pinned_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub targets: Vec<TargetEntry>,
    #[serde(default)]
    pub websites: Vec<String>,
    #[serde(default)]
    pub dictionary_uuids: Vec<String>,
    #[serde(default)]
    pub dictionary_entries: Vec<DictionaryReference>,
    #[serde(default)]
    pub snippet_uuids: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub vocabulary_membership_dots: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata_stamp: Option<ContextMetadataStamp>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextMetadataStamp {
    pub ts_ms: i64,
    pub origin: String,
}

fn is_false(value: &bool) -> bool { !value }

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SubAppRow {
    pub executable: String,
    #[serde(default)]
    pub platform: Option<String>,
    #[serde(default)]
    pub app_name: Option<String>,
    pub label: String,
    #[serde(default)]
    pub icon: Option<String>,
    pub title_pattern: String,
    #[serde(default = "default_match_mode")]
    pub match_mode: String,
    #[serde(default)]
    pub context_uuid: Option<String>,
    pub created_at: String,
}

fn default_match_mode() -> String {
    "contains".to_string()
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct DictionaryReference {
    pub uuid: String,
    #[serde(default)]
    pub term: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TranscriptionRow {
    pub raw_text: String,
    pub clean_text: String,
    #[serde(default)]
    pub words: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spoken_words: Option<i64>,
    #[serde(default)]
    pub duration_ms: i64,
    #[serde(default)]
    pub api_used: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub website_domain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_uuid: Option<String>,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity_day: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity_hour: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ApiCallRow {
    #[serde(default)]
    pub transcription_uuid: Option<String>,
    pub model: String,
    pub provider: String,
    pub task: String,
    #[serde(default)]
    pub audio_ms: i64,
    #[serde(default)]
    pub input_chars: i64,
    #[serde(default)]
    pub output_chars: i64,
    pub created_at: String,
    #[serde(default)]
    pub activity_day: Option<String>,
}

#[derive(Debug, Default, Clone)]
pub struct ApplySummary {
    pub dictionary: bool,
    pub dictionary_corrections: bool,
    pub snippets: bool,
    pub contexts: bool,
    pub history: bool,
    pub settings: bool,
    pub stats: bool,
    pub deferred: bool,
    pub applied: usize,
    pub skipped: usize,
}

impl ApplySummary {
    pub fn touched_tables(&self) -> Vec<&'static str> {
        let mut tables = Vec::new();
        if self.dictionary {
            tables.push("dictionary");
        }
        if self.dictionary_corrections {
            tables.push("dictionary_corrections");
        }
        if self.snippets {
            tables.push("snippets");
        }
        if self.contexts {
            tables.push("contexts");
        }
        if self.history {
            tables.push("history");
        }
        if self.settings {
            tables.push("settings");
        }
        if self.stats {
            tables.push("stats");
        }
        tables
    }
}

struct ApplyingGuard<'a>(&'a Connection);

impl<'a> ApplyingGuard<'a> {
    fn new(conn: &'a Connection) -> Result<Self> {
        sync_store::set_sync_applying(conn, true)?;
        Ok(Self(conn))
    }
}

impl Drop for ApplyingGuard<'_> {
    fn drop(&mut self) {
        if let Err(err) = sync_store::set_sync_applying(self.0, false) {
            log::error!("sync: failed to clear applying flag: {err}");
        }
    }
}

pub fn append_self_log(
    conn: &Connection,
    table_name: &str,
    row_uuid: &str,
    op: &str,
) -> Result<()> {
    append_self_log_at(conn, table_name, row_uuid, op, sync_store::now_ms())
}

fn append_self_log_at(
    conn: &Connection,
    table_name: &str,
    row_uuid: &str,
    op: &str,
    timestamp: i64,
) -> Result<()> {
    let Some(origin) = sync_store::self_uuid(conn)? else {
        return Ok(());
    };
    let origin_seq: i64 = conn.query_row_cached(
        "SELECT COALESCE(MAX(origin_seq), 0) + 1 FROM sync_log WHERE origin = ?1",
        params![origin],
        |r| r.get(0),
    )?;
    let mut ts = timestamp;
    if table_name == "cleanup_cache" {
        if let Some((previous, _, _)) = latest_stamp(conn, table_name, row_uuid)? {
            ts = ts.max(previous.saturating_add(1));
        }
    }
    sync_store::append_op(
        conn,
        &SyncOp {
            table: table_name.to_string(),
            row_uuid: row_uuid.to_string(),
            op: op.to_string(),
            ts_ms: ts,
            origin: origin.clone(),
            origin_seq,
            payload: None,
        },
        ts,
        &origin,
        origin_seq,
    )
}

fn latest_op_name(conn: &Connection, table: &str, row_uuid: &str) -> Result<Option<String>> {
    conn.prepare_cached(
        "SELECT op FROM sync_log
          WHERE table_name = ?1 AND row_uuid = ?2
          ORDER BY seq DESC LIMIT 1",
    )?
    .query_row(
        params![table, row_uuid],
        |r| r.get(0),
    )
    .optional()
    .map_err(Into::into)
}

fn latest_is_delete(conn: &Connection, table: &str, row_uuid: &str) -> Result<bool> {
    Ok(latest_op_name(conn, table, row_uuid)?.as_deref() == Some("delete"))
}

fn latest_dictionary_stamp(
    conn: &Connection,
    row_uuid: &str,
) -> Result<Option<(i64, String, i64)>> {
    let regular = latest_stamp(conn, "dictionary", row_uuid)?;
    let natural_key = latest_stamp(conn, NATURAL_KEY_TOMBSTONE_TABLE, row_uuid)?;
    Ok(match (regular, natural_key) {
        (Some(left), Some(right)) => Some(left.max(right)),
        (left, right) => left.or(right),
    })
}

macro_rules! row_payloads {
    ($($name:ident, $ty:ident, $message:literal, $sql:literal,
        |$r:ident| { $($field:ident: $value:expr),* $(,)? };)*) => {
        $(fn $name(conn: &Connection, uuid: &str) -> Result<Option<serde_json::Value>> {
            let row = conn.prepare_cached($sql)?
                .query_row(params![uuid], |$r| Ok($ty { $($field: $value),* }))
                .optional()?;
            Ok(row.map(|row| serde_json::to_value(row).expect($message)))
        })*
    };
}

row_payloads! {
    dictionary_payload, DictionaryRow, "serialize dictionary row",
    "SELECT term, mistake, auto_learned, correction_count, confidence_tier, last_seen_at, created_at, replacement_confidence
     FROM dictionary WHERE uuid = ?1",
    |r| {
        term: r.get(0)?,
        replacement_confidence: Some(r.get(7)?),
        mistake: None,
        auto_learned: r.get::<_, i64>(2)? != 0,
        correction_count: r.get(3)?,
        confidence_tier: r.get(4)?,
        last_seen_at: r.get(5)?,
        created_at: r.get(6)?,
        restore_basis: None,
    };
    dictionary_correction_payload, DictionaryCorrectionRow, "serialize dictionary correction row",
    "SELECT COALESCE(ctx.uuid, ''), COALESCE(d.uuid, ''), d.term, c.mistake, c.auto_learned,
            c.correction_count, c.confidence_tier, c.last_seen_at, c.created_at
       FROM dictionary_corrections c
       INNER JOIN contexts ctx ON ctx.id = c.context_id
       INNER JOIN dictionary d ON d.id = c.dictionary_id
      WHERE c.uuid = ?1",
    |r| {
        context_uuid: r.get(0)?,
        dictionary_uuid: r.get(1)?,
        dictionary_term: r.get(2)?,
        mistake: r.get(3)?,
        auto_learned: r.get::<_, i64>(4)? != 0,
        correction_count: r.get(5)?,
        confidence_tier: r.get(6)?,
        last_seen_at: r.get(7)?,
        created_at: r.get(8)?,
    };
    snippet_payload, SnippetRow, "serialize snippet row",
    "SELECT trigger, expansion, instructions, use_count, created_at
     FROM snippets WHERE uuid = ?1",
    |r| {
        trigger: r.get(0)?,
        expansion: r.get(1)?,
        instructions: r.get(2)?,
        use_count: r.get(3)?,
        created_at: r.get(4)?,
    };
    sub_app_payload, SubAppRow, "serialize sub-app row",
    "SELECT s.executable, s.platform, s.app_name, s.label, s.icon, s.title_pattern,
            s.match_mode, c.uuid, s.created_at
       FROM context_sub_apps s LEFT JOIN contexts c ON c.id = s.context_id
      WHERE s.uuid = ?1",
    |r| {
        executable: r.get(0)?,
        platform: r.get(1)?,
        app_name: r.get(2)?,
        label: r.get(3)?,
        icon: r.get(4)?,
        title_pattern: r.get(5)?,
        match_mode: r.get(6)?,
        context_uuid: r.get(7)?,
        created_at: r.get(8)?,
    };
    transcription_payload, TranscriptionRow, "serialize transcription row",
    "SELECT t.raw_text, t.clean_text, t.words, t.spoken_words, t.duration_ms, t.api_used,
            t.app_name, COALESCE(c.uuid, p.context_uuid), t.created_at, t.activity_day, t.activity_hour, t.website_domain
     FROM transcriptions t LEFT JOIN contexts c ON c.id = t.context_id
     LEFT JOIN pending_transcription_contexts p ON p.transcription_uuid = t.uuid
     WHERE t.uuid = ?1",
    |r| {
        raw_text: r.get(0)?,
        clean_text: r.get(1)?,
        words: r.get(2)?,
        spoken_words: r.get(3)?,
        duration_ms: r.get(4)?,
        api_used: r.get(5)?,
        app_name: r.get(6)?,
        context_uuid: r.get(7)?,
        created_at: r.get(8)?,
        activity_day: r.get(9)?,
        activity_hour: r.get(10)?,
        website_domain: r.get(11)?,
    };
    api_call_payload, ApiCallRow, "serialize api call row",
    "SELECT t.uuid, a.model, a.provider, a.task, a.audio_ms, a.input_chars, a.output_chars, a.created_at, a.activity_day
     FROM api_calls a LEFT JOIN transcriptions t ON t.id = a.transcription_id
     WHERE a.uuid = ?1",
    |r| {
        transcription_uuid: r.get(0)?,
        model: r.get(1)?,
        provider: r.get(2)?,
        task: r.get(3)?,
        audio_ms: r.get(4)?,
        input_chars: r.get(5)?,
        output_chars: r.get(6)?,
        created_at: r.get(7)?,
        activity_day: r.get(8)?,
    };
}

fn context_aggregate(conn: &Connection, uuid: &str) -> Result<Option<serde_json::Value>> {
    let row = conn
        .prepare_cached(
            "SELECT id, name, is_everywhere, icon, tone, cleanup_intensity, color, custom_instructions,
                    contextual_formatting_disabled, pinned_at, created_at, updated_at, paste_in_chunks, t3_skill_mentions_disabled, contextual_formatting_override, send_phrase_override
             FROM contexts WHERE uuid = ?1",
        )?
        .query_row(
            params![uuid],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    ContextAggregate {
                        name: r.get(1)?,
                        is_everywhere: r.get::<_, i64>(2)? != 0,
                        icon: r.get(3)?,
                        tone: r.get(4)?,
                        cleanup_intensity: r.get(5)?,
                        color: r.get(6)?,
                        custom_instructions: r.get(7)?,
                        contextual_formatting_disabled: r.get::<_, i64>(8)? != 0,
                        pinned_at: r.get(9)?,
                        created_at: r.get(10)?,
                        updated_at: r.get(11)?,
                        paste_in_chunks: r.get::<_, i64>(12)? != 0,
                        t3_skill_mentions_disabled: Some(r.get::<_, bool>(13)?),
                        contextual_formatting_override: r.get(14)?,
                        send_phrase_override: Some(r.get(15)?),
                        targets: Vec::new(),
                        websites: Vec::new(),
                        dictionary_uuids: Vec::new(),
                        dictionary_entries: Vec::new(),
                        snippet_uuids: Vec::new(),
                        vocabulary_membership_dots: true,
                        metadata_stamp: None,
                    },
                ))
            },
        )
        .optional()?;
    let (context_id, mut aggregate) = match row {
        Some(row) => row,
        None => return Ok(None),
    };
    let key = format!("context_metadata:{uuid}");
    let default_everywhere = aggregate.is_everywhere && aggregate.name == "Everywhere"
        && aggregate.icon.is_none() && aggregate.tone.is_none() && aggregate.cleanup_intensity.is_none()
        && aggregate.color.is_none() && aggregate.custom_instructions.is_none()
        && !aggregate.contextual_formatting_disabled && aggregate.contextual_formatting_override.is_none()
        && aggregate.pinned_at.is_none() && !aggregate.paste_in_chunks
        && !aggregate.t3_skill_mentions_disabled.unwrap_or(false)
        && aggregate.send_phrase_override.flatten().is_none();
    if aggregate.is_everywhere { aggregate.metadata_stamp = Some(match sync_store::get_setting_stamp(conn, &key)? {
        Some(stamp) => ContextMetadataStamp { ts_ms: stamp.ts_ms, origin: stamp.origin },
        None if default_everywhere => ContextMetadataStamp { ts_ms: 0, origin: String::new() },
        None => ContextMetadataStamp {
            ts_ms: conn.query_row("SELECT COALESCE(CAST(strftime('%s', updated_at || 'Z') AS INTEGER), 0) * 1000 FROM contexts WHERE id=?1", [context_id], |row| row.get(0))?,
            origin: sync_store::self_uuid(conn)?.unwrap_or_default(),
        },
    }); }
    let mut stmt = conn.prepare_cached(
        "SELECT executable, platform, app_name, developer
         FROM context_targets WHERE context_id = ?1 ORDER BY executable",
    )?;
    aggregate.targets = stmt
        .query_map(params![context_id], |r| {
            Ok(TargetEntry::Tagged {
                executable: r.get(0)?,
                platform: r.get(1)?,
                app_name: r.get(2)?,
                developer: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut stmt = conn.prepare_cached(
        "SELECT domain FROM context_website_targets WHERE context_id = ?1 ORDER BY domain",
    )?;
    aggregate.websites = stmt
        .query_map(params![context_id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut stmt = conn.prepare_cached(
        "SELECT d.uuid, d.term
           FROM dictionary_contexts dc
           JOIN dictionary d ON d.id = dc.dictionary_id
          WHERE dc.context_id = ?1 AND d.uuid IS NOT NULL
          ORDER BY d.id",
    )?;
    let dictionary_entries = stmt
        .query_map(params![context_id], |r| {
            Ok(DictionaryReference {
                uuid: r.get(0)?,
                term: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    aggregate.dictionary_uuids = dictionary_entries
        .iter()
        .map(|entry| entry.uuid.clone())
        .collect();
    aggregate.dictionary_entries = dictionary_entries;
    let mut stmt = conn.prepare_cached(
        "SELECT s.uuid FROM snippet_contexts sc JOIN snippets s ON s.id = sc.snippet_id
         WHERE sc.context_id = ?1 ORDER BY s.id",
    )?;
    aggregate.snippet_uuids = stmt
        .query_map(params![context_id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some(
        serde_json::to_value(aggregate).expect("serialize context aggregate"),
    ))
}

fn row_payload(conn: &Connection, table: &str, uuid: &str) -> Result<Option<serde_json::Value>> {
    if compat::synced_fields(table).is_none() {
        return Ok(compat::unknown_op(conn, table, uuid)?.and_then(|op| op.payload));
    }
    let mut payload = stored_payload(conn, table, uuid)?;
    if let Some(payload) = payload.as_mut() { compat::add_unknown_fields(conn, table, uuid, payload)?; }
    Ok(payload)
}

/// The row as this build stores it.
pub(super) fn stored_payload(conn: &Connection, table: &str, uuid: &str) -> Result<Option<serde_json::Value>> {
    let mut payload = match table {
        "cleanup_cache" => conn.query_row_cached("SELECT clean_text, COALESCE(created_at_epoch, CAST(strftime('%s', created_at || 'Z') AS INTEGER)), COALESCE(expires_at_epoch, CAST(strftime('%s', expires_at || 'Z') AS INTEGER)), is_snippet FROM cleanup_cache WHERE key=?1 AND COALESCE(expires_at_epoch, CAST(strftime('%s', expires_at || 'Z') AS INTEGER)) > CAST(strftime('%s','now') AS INTEGER) AND COALESCE(created_at_epoch, CAST(strftime('%s', created_at || 'Z') AS INTEGER)) > CAST(strftime('%s','now','-7 days') AS INTEGER) AND COALESCE(last_hit_at_epoch, CAST(strftime('%s', last_hit_at || 'Z') AS INTEGER)) > CAST(strftime('%s','now','-2 days') AS INTEGER)", [uuid], |r| Ok(serde_json::json!({"clean_text":r.get::<_,String>(0)?, "created":r.get::<_,i64>(1)?, "expires":r.get::<_,i64>(2)?, "snippet":r.get::<_,bool>(3)?}))).optional().map_err(Into::into),
        "dictionary" => dictionary_payload(conn, uuid),
        "vocabulary_expiration_usage" => conn.query_row_cached("SELECT last_used_at FROM vocabulary_expiration_usage WHERE item_uuid=?1", [uuid], |r| Ok(serde_json::json!({"last_used_at":r.get::<_,String>(0)?}))).optional().map_err(Into::into),
        "vocabulary_expiration_marks" => conn.query_row_cached("SELECT cutoff,deleted_at,request_id,policy_ts,policy_origin FROM vocabulary_expiration_marks WHERE item_uuid=?1", [uuid], |r| Ok(serde_json::json!({"cutoff":r.get::<_,String>(0)?,"deleted_at":r.get::<_,String>(1)?,"request_id":r.get::<_,String>(2)?,"policy_ts":r.get::<_,i64>(3)?,"policy_origin":r.get::<_,String>(4)?}))).optional().map_err(Into::into),
        "vocabulary_expiration_events" => conn.query_row_cached("SELECT item_uuid,cutoff,deleted_at,policy_ts,policy_origin,version_ids FROM vocabulary_expiration_events WHERE request_id=?1", [uuid], |r| Ok(serde_json::json!({"item_uuid":r.get::<_,String>(0)?,"cutoff":r.get::<_,String>(1)?,"deleted_at":r.get::<_,String>(2)?,"policy_ts":r.get::<_,i64>(3)?,"policy_origin":r.get::<_,String>(4)?,"version_ids":r.get::<_,String>(5)?}))).optional().map_err(Into::into),
        "vocabulary_identity_links" => conn.query_row_cached("SELECT left_uuid,right_uuid FROM vocabulary_identity_links WHERE link_id=?1", [uuid], |r| Ok(serde_json::json!({"left_uuid":r.get::<_,String>(0)?,"right_uuid":r.get::<_,String>(1)?}))).optional().map_err(Into::into),
        "vocabulary_membership_dots" => conn.query_row_cached("SELECT context_uuid,dictionary_uuid,dictionary_term,removed,legacy FROM vocabulary_membership_dots WHERE dot=?1", [uuid], |r| Ok(serde_json::json!({"context_uuid":r.get::<_,String>(0)?,"dictionary_uuid":r.get::<_,String>(1)?,"dictionary_term":r.get::<_,String>(2)?,"removed":r.get::<_,bool>(3)?,"legacy":r.get::<_,bool>(4)?}))).optional().map_err(Into::into),
        "vocabulary_correction_versions" => conn.query_row_cached("SELECT correction_uuid,context_uuid,dictionary_uuid,dictionary_term,mistake,auto_learned,created_at,seen_retired,seen_expired,retired,legacy FROM vocabulary_correction_versions WHERE version_id=?1", [uuid], |r| Ok(serde_json::json!({"correction_uuid":r.get::<_,String>(0)?,"context_uuid":r.get::<_,String>(1)?,"dictionary_uuid":r.get::<_,String>(2)?,"dictionary_term":r.get::<_,String>(3)?,"mistake":r.get::<_,String>(4)?,"auto_learned":r.get::<_,bool>(5)?,"created_at":r.get::<_,String>(6)?,"seen_retired":r.get::<_,String>(7)?,"seen_expired":r.get::<_,String>(8)?,"retired":r.get::<_,bool>(9)?,"legacy":r.get::<_,bool>(10)?}))).optional().map_err(Into::into),
        "vocabulary_correction_decisions" => conn.query_row_cached("SELECT winner_version,loser_version FROM vocabulary_correction_decisions WHERE decision_id=?1", [uuid], |r| Ok(serde_json::json!({"winner_version":r.get::<_,String>(0)?,"loser_version":r.get::<_,String>(1)?}))).optional().map_err(Into::into),
        "vocabulary_review_payloads" => {
            let (kind,row_uuid,origin,origin_seq) = vocabulary_review_parts(uuid)?;
            conn.query_row_cached("SELECT dictionary_uuid,payload,ts_ms FROM vocabulary_review_payloads WHERE kind=?1 AND row_uuid=?2 AND origin=?3 AND origin_seq=?4", params![kind,row_uuid,origin,origin_seq], |r| Ok(serde_json::json!({"dictionary_uuid":r.get::<_,String>(0)?,"payload":r.get::<_,String>(1)?,"ts_ms":r.get::<_,i64>(2)?}))).optional().map_err(Into::into)
        },
        "dictionary_corrections" => dictionary_correction_payload(conn, uuid),
        word_counts::DELETED_WORDS => Ok(word_counts::deleted(conn, uuid)?.map(|deleted| if deleted.turn == 1 { serde_json::json!({"words": deleted.words}) } else { serde_json::json!({"words": deleted.words, "turn": deleted.turn}) })),
        "snippets" => snippet_payload(conn, uuid),
        "contexts" => context_aggregate(conn, uuid),
        "context_sub_apps" => sub_app_payload(conn, uuid),
        "transcriptions" | "held_transcriptions" | "held_hourly_transcriptions" => transcription_payload(conn, uuid),
        "api_calls" | "held_api_calls" => api_call_payload(conn, uuid),
        "transcription_receipts" => conn.query_row_cached("SELECT day, hour, context_uuid, words, spoken_words, duration_ms, counted, NOT EXISTS(SELECT 1 FROM backup_held_hourly_receipts h WHERE h.uuid=transcription_receipts.uuid) FROM transcription_receipts WHERE uuid=?1 AND counted=1", [uuid], |r| Ok(serde_json::json!({"uuid":uuid, "day":r.get::<_, String>(0)?, "hour":r.get::<_, i64>(1)?, "context_uuid":r.get::<_, Option<String>>(2)?, "words":r.get::<_, i64>(3)?, "spoken_words":r.get::<_, Option<i64>>(4)?, "duration_ms":r.get::<_, i64>(5)?, "counted":r.get::<_, bool>(6)?, "hourly_counted":r.get::<_, bool>(7)?}))).optional().map_err(Into::into),
        "call_receipts" => conn.query_row_cached("SELECT transcription_uuid, day, context_uuid, model, provider, task, audio_ms, input_chars, output_chars, counted FROM call_receipts WHERE uuid=?1 AND counted=1", [uuid], |r| Ok(serde_json::json!({"uuid":uuid, "transcription_uuid":r.get::<_, Option<String>>(0)?, "day":r.get::<_, String>(1)?, "context_uuid":r.get::<_, Option<String>>(2)?, "model":r.get::<_, String>(3)?, "provider":r.get::<_, String>(4)?, "task":r.get::<_, String>(5)?, "audio_ms":r.get::<_, i64>(6)?, "input_chars":r.get::<_, i64>(7)?, "output_chars":r.get::<_, i64>(8)?, "counted":r.get::<_, bool>(9)?}))).optional().map_err(Into::into),
        _ => Ok(None),
    }?;
    if table == "dictionary" {
        if let Some(value) = payload.as_mut() {
            let basis: Option<(String,i64)> = conn.query_row_cached("SELECT delete_origin,delete_seq FROM vocabulary_dictionary_restore_basis WHERE dictionary_uuid=?1", [uuid], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
            if let Some((origin,origin_seq)) = basis { value["restore_basis"] = serde_json::json!({"origin":origin,"origin_seq":origin_seq}); }
        }
    }
    if matches!(table, "transcriptions" | "held_transcriptions" | "held_hourly_transcriptions" | "transcription_receipts" | "call_receipts") {
        if let Some(value) = payload.as_mut() {
            let parent = if table == "call_receipts" { value.get("transcription_uuid").and_then(|v| v.as_str()) } else { Some(uuid) };
            if let Some(parent) = parent {
                let mut stmt = conn.prepare_cached("SELECT source_uuid FROM backup_context_event_sources WHERE transcription_uuid=?1 AND local_uuid IS ?2 ORDER BY source_uuid")?;
                let sources = stmt.query_map(params![parent,value.get("context_uuid").and_then(|v| v.as_str())], |r| r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                if !sources.is_empty() { value["context_sources"] = serde_json::json!(sources); }
            }
        }
    }
    Ok(payload)
}

fn sync_history_table<'a>(conn: &Connection, table: &'a str, uuid: &str) -> Result<&'a str> {
    let table = match table {
        "held_transcriptions" | "held_hourly_transcriptions" => "transcriptions",
        "held_api_calls" => "api_calls",
        other => other,
    };
    let query = match table {
        "transcriptions" => "SELECT EXISTS(SELECT 1 FROM backup_held_history WHERE uuid=?1 UNION ALL SELECT 1 FROM backup_preupgrade_history WHERE uuid=?1)",
        "api_calls" => "SELECT EXISTS(SELECT 1 FROM backup_held_calls WHERE uuid=?1 UNION ALL SELECT 1 FROM api_calls a JOIN transcriptions t ON t.id=a.transcription_id JOIN backup_preupgrade_history h ON h.uuid=t.uuid WHERE a.uuid=?1)",
        _ => return Ok(table),
    };
    if conn.query_row_cached(query, [uuid], |r| r.get::<_, bool>(0))? {
        Ok(if table == "transcriptions" { "held_transcriptions" } else { "held_api_calls" })
    } else if table == "transcriptions" && conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM backup_held_hourly_receipts WHERE uuid=?1)", [uuid], |r| r.get::<_, bool>(0))? {
        Ok("held_hourly_transcriptions")
    } else {
        Ok(table)
    }
}

pub(super) fn resolve_entry(conn: &Connection, entry: sync_store::LogEntry) -> Result<Option<SyncOp>> {
    if entry.table_name == "transcriptions" && entry.op == "delete" {
        return Ok(None);
    }
    if entry.table_name == "contexts" && entry.op == "upsert" {
        let alias_without_row: bool = conn.query_row_cached(
            "SELECT EXISTS(SELECT 1 FROM sync_everywhere_aliases WHERE uuid=?1)
                AND NOT EXISTS(SELECT 1 FROM contexts WHERE uuid=?1)",
            [&entry.row_uuid], |row| row.get(0),
        )?;
        if alias_without_row { return Ok(None); }
    }
    if entry.table_name == "cleanup_cache"
        && latest_stamp(conn, &entry.table_name, &entry.row_uuid)?
            != Some((entry.ts_ms, entry.origin.clone(), entry.origin_seq))
    {
        return Ok(None);
    }
    let table = if entry.op == "upsert" { sync_history_table(conn, &entry.table_name, &entry.row_uuid)? } else { &entry.table_name };
    let payload = if entry.op == "upsert" {
        row_payload(conn, table, &entry.row_uuid)?
    } else {
        None
    };
    let op = if entry.op == "upsert" && payload.is_none() {
        if matches!(entry.table_name.as_str(), "transcriptions" | "held_transcriptions" | "held_hourly_transcriptions" | "api_calls" | "held_api_calls" | "transcription_receipts" | "call_receipts") {
            return Ok(None);
        }
        if entry.table_name == "cleanup_cache" { "upsert".to_string() } else { "delete".to_string() }
    } else {
        entry.op
    };
    Ok(Some(SyncOp {
        table: table.to_string(),
        row_uuid: entry.row_uuid,
        op,
        ts_ms: entry.ts_ms,
        origin: entry.origin,
        origin_seq: entry.origin_seq,
        payload,
    }))
}

pub fn collect_ops(
    conn: &Connection,
    since_seq: i64,
    snapshot: bool,
    limit: usize,
    progress: &mut SnapshotProgress,
) -> Result<(Vec<SyncOp>, i64, bool)> {
    let _reuse = db::StatementReuse::new(conn);
    let limit = limit.max(1) as i64;
    if snapshot {
        if progress.start_cursor.is_none() {
            let mut stmt = conn.prepare("SELECT key, COALESCE(created_at_epoch, CAST(strftime('%s', created_at || 'Z') AS INTEGER)) * 1000 FROM cleanup_cache WHERE key LIKE 'cleanup-v3:%' AND NOT EXISTS (SELECT 1 FROM sync_log WHERE table_name='cleanup_cache' AND row_uuid=cleanup_cache.key)")?;
            let unstamped = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
            for (key, created) in unstamped {
                if db::shareable_cache_key(&key) {
                    append_self_log_at(conn, "cleanup_cache", &key, "upsert", created)?;
                }
            }
        }
        let start_cursor = match progress.start_cursor {
            Some(cursor) => cursor,
            None => {
                let cursor = sync_store::max_log_seq(conn)?;
                progress.start_cursor = Some(cursor);
                cursor
            }
        };
        let mut ops = Vec::new();
        let now = sync_store::now_ms();
        let origin = sync_store::self_uuid(conn)?.unwrap_or_default();
        let mut origin_seq = match progress.origin_seq {
            Some(seq) => seq,
            None => {
                let seq: i64 = conn.query_row(
                    "SELECT COALESCE(MAX(origin_seq), 0) FROM sync_log WHERE origin = ?1",
                    params![origin],
                    |r| r.get(0),
                )?;
                progress.origin_seq = Some(seq);
                seq
            }
        };
        let mut push = |table: &str,
                        uuid: String,
                        payload: Option<serde_json::Value>,
                        stamp: Option<(i64, String, i64)>,
                        ops: &mut Vec<SyncOp>| {
            let (ts_ms, op_origin, op_seq) = stamp.unwrap_or_else(|| {
                origin_seq += 1;
                (now, origin.clone(), origin_seq)
            });
            if op_origin == origin {
                origin_seq = origin_seq.max(op_seq);
            }
            ops.push(SyncOp {
                table: table.to_string(),
                row_uuid: uuid,
                op: "upsert".to_string(),
                ts_ms,
                origin: op_origin,
                origin_seq: op_seq,
                payload,
            });
        };

        while (ops.len() as i64) < limit && progress.stage <= 18 {
            let capacity = limit - ops.len() as i64;
            let chunk = capacity.min(SNAPSHOT_ROW_CHUNK);
            let stage = progress.stage;
            let table = match stage {
                0 => "dictionary",
                1 => "snippets",
                2 => "contexts",
                3 => "context_sub_apps",
                4 => "vocabulary_identity_links",
                5 => "vocabulary_membership_dots",
                6 => "vocabulary_expiration_events",
                7 => "vocabulary_correction_versions",
                8 => "vocabulary_correction_decisions",
                9 => "dictionary_corrections",
                10 => "transcriptions",
                11 => "transcription_receipts",
                12 => "api_calls",
                13 => "call_receipts",
                14 => "cleanup_cache",
                15 => "vocabulary_expiration_usage",
                16 => "vocabulary_expiration_marks",
                17 => "vocabulary_review_payloads",
                18 => "tombstones",
                _ => unreachable!("snapshot stage is complete"),
            };
            if stage == 18 {
                let mut stmt = conn.prepare_cached(
                    "SELECT seq, table_name, row_uuid, ts_ms, origin, origin_seq, op
                     FROM sync_log AS current
                     WHERE (current.op = 'delete' OR current.table_name IN (SELECT table_name FROM sync_unknown_ops) OR (current.table_name='cleanup_cache' AND current.op='upsert' AND NOT EXISTS (SELECT 1 FROM cleanup_cache WHERE key=current.row_uuid)))
                       AND current.seq > ?1
                       AND current.seq = (
                         SELECT MAX(previous.seq) FROM sync_log AS previous
                         WHERE previous.table_name = current.table_name
                           AND previous.row_uuid = current.row_uuid
                       )
                     ORDER BY current.seq ASC LIMIT ?2",
                )?;
                let rows = stmt
                    .query_map(params![progress.last_id, chunk], |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            SyncOp {
                                table: r.get(1)?,
                                row_uuid: r.get(2)?,
                                op: r.get(6)?,
                                ts_ms: r.get(3)?,
                                origin: r.get(4)?,
                                origin_seq: r.get(5)?,
                                payload: None,
                            },
                        ))
                    })?
                    .collect::<rusqlite::Result<Vec<(i64, SyncOp)>>>()?;
                let fetched = rows.len() as i64;
                if let Some((last_seq, _)) = rows.last() {
                    progress.last_id = *last_seq;
                }
                for (_, mut op) in rows {
                    // Unknown tables have no stage of their own. Known ones were sent above.
                    if op.op == "upsert" && op.table != "cleanup_cache" {
                        if compat::synced_fields(&op.table).is_some() { continue; }
                        op.payload = row_payload(conn, &op.table, &op.row_uuid)?;
                    }
                    ops.push(op);
                }
                if fetched < chunk {
                    progress.stage = 19;
                    progress.origin_seq = Some(origin_seq);
                    return Ok((ops, start_cursor, true));
                }
                progress.origin_seq = Some(origin_seq);
                return Ok((ops, 0, false));
            }
            if stage == 17 {
                let mut stmt = conn.prepare("SELECT rowid,kind,row_uuid,origin,origin_seq FROM vocabulary_review_payloads WHERE rowid>?1 ORDER BY rowid LIMIT ?2")?;
                let rows = stmt.query_map(params![progress.last_id,chunk], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,i64>(4)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
                let fetched = rows.len() as i64;
                for (id,kind,row_uuid,op_origin,op_seq) in rows {
                    progress.last_id = id;
                    let key = vocabulary_review_key(&kind,&row_uuid,&op_origin,op_seq)?;
                    push(table,key.clone(),row_payload(conn,table,&key)?,latest_stamp(conn,table,&key)?,&mut ops);
                }
                if fetched < chunk { progress.stage += 1; progress.last_id = 0; }
                else { progress.origin_seq = Some(origin_seq); return Ok((ops,0,false)); }
                continue;
            }
            if stage == 4 || stage == 5 || stage == 6 || stage == 7 || stage == 8 || stage == 15 || stage == 16 {
                let key = if stage == 4 { "link_id" } else if stage == 5 { "dot" } else if stage == 6 { "request_id" } else if stage == 7 { "version_id" } else if stage == 8 { "decision_id" } else { "item_uuid" };
                let mut stmt = conn.prepare(&format!("SELECT rowid,{key} FROM {table} WHERE rowid>?1 ORDER BY rowid LIMIT ?2"))?;
                let rows = stmt.query_map(params![progress.last_id,chunk], |r| Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
                let fetched = rows.len() as i64;
                for (id, uuid) in rows {
                    progress.last_id = id;
                    push(table, uuid.clone(), row_payload(conn,table,&uuid)?, latest_stamp(conn,table,&uuid)?, &mut ops);
                }
                if fetched < chunk { progress.stage += 1; progress.last_id = 0; }
                else { progress.origin_seq = Some(origin_seq); return Ok((ops, 0, false)); }
                continue;
            }
            if stage == 14 {
                let mut stmt = conn.prepare("SELECT rowid, key FROM cleanup_cache WHERE rowid > ?1 AND key LIKE 'cleanup-v3:%' ORDER BY rowid LIMIT ?2")?;
                let rows = stmt.query_map(params![progress.last_id, chunk], |r| Ok((r.get::<_,i64>(0)?, r.get::<_,String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
                let fetched = rows.len() as i64;
                for (id, key) in rows {
                    progress.last_id = id;
                    if db::shareable_cache_key(&key) {
                        if let Some(stamp) = latest_stamp(conn, table, &key)? {
                            let payload = row_payload(conn, table, &key)?;
                            push(table, key, payload, Some(stamp), &mut ops);
                        }
                    }
                }
                if fetched < chunk { progress.stage += 1; progress.last_id = 0; }
                else { progress.origin_seq = Some(origin_seq); return Ok((ops, 0, false)); }
                continue;
            }
            let row_query = if matches!(table, "transcription_receipts" | "call_receipts") {
                format!("SELECT rowid, uuid FROM {table} WHERE rowid > ?1 AND counted=1 ORDER BY rowid LIMIT ?2")
            } else if table == "dictionary_corrections" {
                format!(
                    "SELECT id, uuid FROM {table}
                      WHERE id > ?1 AND uuid IS NOT NULL
                      ORDER BY id LIMIT ?2"
                )
            } else {
                format!("SELECT id, uuid FROM {table} WHERE id > ?1 ORDER BY id LIMIT ?2")
            };
            let mut stmt = conn.prepare_cached(&row_query)?;
            let rows = stmt
                .query_map(params![progress.last_id, chunk], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let fetched = rows.len() as i64;
            for (id, uuid) in rows {
                progress.last_id = id;
                let wire_table = sync_history_table(conn, table, &uuid)?;
                let payload = row_payload(conn, wire_table, &uuid)?;
                if payload.is_none() { continue; }
                let mut stamp = latest_stamp(conn, table, &uuid)?;
                if stamp.is_none() && table == "contexts" {
                    let pristine: bool = conn.query_row(
                        "SELECT EXISTS(SELECT 1 FROM contexts c WHERE c.uuid=?1 AND c.is_everywhere=1
                           AND c.name='Everywhere' AND c.icon IS NULL AND c.tone IS NULL
                           AND c.cleanup_intensity IS NULL AND c.color IS NULL AND c.custom_instructions IS NULL
                           AND c.contextual_formatting_disabled=0 AND c.contextual_formatting_override IS NULL
                           AND c.pinned_at IS NULL AND c.paste_in_chunks=0 AND c.t3_skill_mentions_disabled=0
                           AND c.send_phrase_override IS NULL
                           AND NOT EXISTS(SELECT 1 FROM dictionary_contexts WHERE context_id=c.id)
                           AND NOT EXISTS(SELECT 1 FROM snippet_contexts WHERE context_id=c.id)
                           AND NOT EXISTS(SELECT 1 FROM context_targets WHERE context_id=c.id)
                           AND NOT EXISTS(SELECT 1 FROM context_website_targets WHERE context_id=c.id))",
                        [&uuid], |row| row.get(0),
                    )?;
                    if pristine {
                        stamp = Some((0, String::new(), 0));
                    }
                }
                push(wire_table, uuid, payload, stamp, &mut ops);
            }
            if fetched < chunk {
                progress.stage += 1;
                progress.last_id = 0;
                if progress.stage > 17 {
                    progress.origin_seq = Some(origin_seq);
                    return Ok((ops, start_cursor, true));
                }
            } else {
                progress.origin_seq = Some(origin_seq);
                return Ok((ops, 0, false));
            }
        }
        if progress.stage <= 18 {
            progress.origin_seq = Some(origin_seq);
            return Ok((ops, 0, false));
        }
        progress.origin_seq = Some(origin_seq);
        return Ok((ops, start_cursor, true));
    }

    let entries = sync_store::changes_since(conn, since_seq, limit)?;
    let mut ops = Vec::with_capacity(entries.len());
    let done = entries.len() < limit as usize;
    let cursor = if done {
        sync_store::max_log_seq(conn)?
    } else {
        entries.last().map(|entry| entry.seq).unwrap_or(since_seq)
    };
    for entry in entries {
        if let Some(op) = resolve_entry(conn, entry)? {
            ops.push(op);
        }
    }
    Ok((ops, cursor, done))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Applied {
    Yes,
    Skipped,
    Deferred,
}

fn apply_rank(op: &SyncOp) -> u8 {
    match (op.table.as_str(), op.is_delete()) {
        (USER_DELETED_TRANSCRIPTION, true) | (word_counts::DELETED_WORDS, false) => 0,
        ("contexts", true)
        | ("dictionary", true)
        | ("snippets", true)
        | ("context_sub_apps", true) => 0,
        ("dictionary", false) => 10,
        (NATURAL_KEY_TOMBSTONE_TABLE, true) => 15,
        ("snippets", false) => 11,
        ("contexts", false) => 20,
        ("context_sub_apps", false) => 25,
        ("vocabulary_membership_dots", _) => 26,
        ("vocabulary_correction_versions", _) => 27,
        ("vocabulary_correction_decisions", _) => 28,
        ("dictionary_corrections", _) => 30,
        ("vocabulary_expiration_usage", _) => 55,
        ("vocabulary_identity_links", _) => 24,
        ("vocabulary_expiration_events", _) => 25,
        ("transcriptions", false) => 40,
        ("held_transcriptions", false) => 40,
        ("held_hourly_transcriptions", false) => 40,
        ("transcription_receipts", false) => 40,
        ("api_calls", false) => 41,
        ("held_api_calls", false) => 41,
        ("call_receipts", false) => 41,
        ("transcriptions", true) | ("api_calls", true) => 50,
        _ => 60,
    }
}

#[cfg(test)]
pub fn apply_ops(conn: &Connection, ops: &[SyncOp]) -> Result<ApplySummary> {
    apply_ops_with_retention(conn, ops, None)
}

fn apply_ops_with_retention(conn: &Connection, ops: &[SyncOp], days: Option<i64>) -> Result<ApplySummary> {
    let cutoff = days.map(|days| (chrono::Utc::now().naive_utc() - chrono::Duration::days(days.max(1))).format("%Y-%m-%d %H:%M:%S").to_string());
    let _reuse = db::StatementReuse::new(conn);
    with_sync_savepoint(conn, |conn| {
        let summary = apply_ops_inner(conn, ops, cutoff.as_deref())?;
        let received_receipts = ops.iter().any(|op| matches!(op.table.as_str(), "transcription_receipts" | "call_receipts"));
        if summary.history || summary.contexts || received_receipts { crate::commands::settings::validate_totals(conn)?; }
        Ok(summary)
    })
}

fn apply_ops_inner(conn: &Connection, ops: &[SyncOp], cutoff: Option<&str>) -> Result<ApplySummary> {
    let _guard = ApplyingGuard::new(conn)?;
    let mut summary = ApplySummary::default();
    let mut refresh_memberships = false;
    let mut ordered: Vec<&SyncOp> = ops.iter().collect();
    ordered.sort_by_key(|op| apply_rank(op));
    for original in ordered {
        let mut normalized = None;
        if matches!(original.table.as_str(), "transcriptions" | "held_transcriptions" | "held_hourly_transcriptions" | "transcription_receipts" | "call_receipts") && !original.is_delete() {
            if let Some(uuid) = original.payload.as_ref().and_then(|payload| payload.get("context_uuid")).and_then(|value| value.as_str()) {
                let everywhere_alias: bool = conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM sync_everywhere_aliases WHERE uuid=?1)", [uuid], |r| r.get(0))?;
                let imported_alias: Option<String> = conn.query_row_cached("SELECT c.uuid FROM backup_context_aliases a JOIN contexts c ON c.uuid=a.local_uuid WHERE a.source_uuid=?1 AND NOT EXISTS(SELECT 1 FROM contexts WHERE uuid=?1)", [uuid], |r| r.get(0)).optional()?;
                let context_exists: bool = conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM contexts WHERE uuid=?1)", [uuid], |r| r.get(0))?;
                let local_everywhere: bool = conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM contexts WHERE uuid=?1 AND is_everywhere=1)", [uuid], |r| r.get(0))?;
                let parent = if original.table == "call_receipts" { original.payload.as_ref().and_then(|p| p.get("transcription_uuid")).and_then(|v| v.as_str()) } else { Some(original.row_uuid.as_str()) };
                let historical: Option<String> = if parent.is_some() {
                    conn.query_row_cached("SELECT c.uuid FROM backup_context_event_sources e JOIN contexts c ON c.uuid=e.local_uuid WHERE e.transcription_uuid=?1 AND e.source_uuid=?2 AND (EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1 AND context_id=c.id) OR EXISTS(SELECT 1 FROM transcription_receipts WHERE uuid=?1 AND context_uuid=c.uuid) OR EXISTS(SELECT 1 FROM call_receipts WHERE transcription_uuid=?1 AND context_uuid=c.uuid))", params![parent,uuid], |r| r.get(0)).optional()?
                } else { None };
                let mut mapped_event = None;
                if (everywhere_alias || local_everywhere) && parent.is_some() {
                    let mut stmt = conn.prepare_cached("SELECT e.source_uuid,c.uuid FROM backup_context_event_sources e JOIN contexts c ON c.uuid=e.local_uuid WHERE e.transcription_uuid=?1 AND NOT EXISTS(SELECT 1 FROM contexts WHERE uuid=e.source_uuid) AND (EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1 AND context_id=c.id) OR EXISTS(SELECT 1 FROM transcription_receipts WHERE uuid=?1 AND context_uuid=c.uuid) OR EXISTS(SELECT 1 FROM call_receipts WHERE transcription_uuid=?1 AND context_uuid=c.uuid)) ORDER BY e.source_uuid")?;
                    let rows = stmt.query_map([parent], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?;
                    for row in rows {
                        let (source,target) = row?;
                        if latest_is_delete(conn, "contexts", &source)? { mapped_event = Some(target); break; }
                    }
                }
                if historical.is_some() || imported_alias.is_some() || mapped_event.is_some() || everywhere_alias || (!context_exists && latest_is_delete(conn, "contexts", uuid)?) {
                    let target = if let Some(alias) = historical.or(imported_alias).or(mapped_event) { alias } else {
                        let id = db::ensure_everywhere_context_conn(conn)?;
                        conn.query_row_cached("SELECT uuid FROM contexts WHERE id=?1", [id], |r| r.get(0))?
                    };
                    let mut copy = original.clone();
                    if let Some(payload) = copy.payload.as_mut() { payload["context_uuid"] = serde_json::Value::String(target); }
                    normalized = Some(copy);
                }
            }
        }
        let op = normalized.as_ref().unwrap_or(original);
        let (applied, touched) = match op.table.as_str() {
            USER_DELETED_TRANSCRIPTION if op.is_delete() => {
                if latest_is_delete(conn, USER_DELETED_TRANSCRIPTION, &op.row_uuid)? {
                    (Applied::Skipped, &mut summary.history)
                } else {
                    if let Some(words) = word_counts::words_of(conn, &op.row_uuid)? { word_counts::note_words_of_deleted(conn, &op.row_uuid, words)?; }
                    word_counts::forget_receipt(conn, &op.row_uuid)?;
                    conn.execute_cached("DELETE FROM api_calls WHERE transcription_id IN (SELECT id FROM transcriptions WHERE uuid=?1)", [&op.row_uuid])?;
                    conn.execute_cached("DELETE FROM transcriptions WHERE uuid=?1", [&op.row_uuid])?;
                    #[cfg(desktop)]
                    crate::data::db_upgrade::drop_copies_soon();
                    log_applied(conn, op)?;
                    (Applied::Yes, &mut summary.history)
                }
            }
            word_counts::DELETED_WORDS => (apply_deleted_words(conn, op)?, &mut summary.history),
            "cleanup_cache" => (apply_cleanup_cache_op(conn, op)?, &mut summary.stats),
            "cleanup_cache_rejection" => (apply_cleanup_cache_rejection(conn, op)?, &mut summary.stats),
            "vocabulary_expiration_usage" => (apply_vocabulary_usage(conn, op)?, &mut summary.dictionary),
            "vocabulary_expiration_marks" => (apply_vocabulary_mark(conn, op)?, &mut summary.dictionary),
            "vocabulary_expiration_events" => (apply_vocabulary_expiration_event(conn, op)?, &mut summary.dictionary),
            "vocabulary_identity_links" => (apply_vocabulary_link(conn, op)?, &mut summary.dictionary),
            "vocabulary_membership_dots" => (apply_vocabulary_membership_dot(conn, op)?, &mut summary.dictionary),
            "vocabulary_correction_versions" => (apply_vocabulary_correction_version(conn, op)?, &mut summary.dictionary),
            "vocabulary_correction_decisions" => (apply_vocabulary_correction_decision(conn, op)?, &mut summary.dictionary),
            "vocabulary_review_payloads" => (apply_vocabulary_review_payload(conn, op)?, &mut summary.dictionary),
            "dictionary" | NATURAL_KEY_TOMBSTONE_TABLE => {
                (apply_dictionary_op(conn, op)?, &mut summary.dictionary)
            }
            "snippets" => (apply_snippet_op(conn, op)?, &mut summary.snippets),
            "contexts" => (apply_context_op(conn, op)?, &mut summary.contexts),
            "context_sub_apps" => {
                (apply_sub_app_op(conn, op)?, &mut summary.contexts)
            }
            "dictionary_corrections" => {
                let applied = apply_dictionary_correction_op(conn, op)?;
                if applied == Applied::Yes {
                    summary.dictionary = true;
                }
                (applied, &mut summary.dictionary_corrections)
            }
            "transcriptions" | "held_transcriptions" | "held_hourly_transcriptions" => (apply_history_with_retention(conn, op, cutoff)?, &mut summary.history),
            "api_calls" => (apply_api_call_op(conn, op)?, &mut summary.history),
            "held_api_calls" => (apply_api_call_op(conn, op)?, &mut summary.history),
            "transcription_receipts" | "call_receipts" => (apply_receipt_op(conn, op)?, &mut summary.history),
            other => {
                log::debug!("sync: keeping a change to {other:?}, which a newer version wrote");
                compat::keep_unknown_op(conn, op)?;
                summary.skipped += 1;
                continue;
            }
        };
        match applied {
            Applied::Yes => {
                keep_unknown_fields(conn, op)?;
                if matches!(original.table.as_str(), "dictionary" | "contexts" | "vocabulary_identity_links") {
                    refresh_memberships = true;
                }
                if matches!(original.table.as_str(), "transcriptions" | "held_transcriptions" | "held_hourly_transcriptions" | "transcription_receipts") && !original.is_delete() {
                    if let Some(source) = original.payload.as_ref().and_then(|p| p.get("context_uuid")).and_then(|v| v.as_str()) {
                        conn.execute_cached("INSERT OR IGNORE INTO backup_context_event_sources(transcription_uuid,source_uuid,local_uuid,source_name) SELECT ?1,a.source_uuid,a.local_uuid,a.source_name FROM backup_context_aliases a JOIN contexts c ON c.uuid=a.local_uuid WHERE a.source_uuid=?2 AND (EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1 AND context_id=c.id) OR EXISTS(SELECT 1 FROM transcription_receipts WHERE uuid=?1 AND context_uuid=c.uuid))", params![original.row_uuid,source])?;
                    }
                }
                if original.table == "call_receipts" && !original.is_delete() {
                    if let (Some(parent), Some(source)) = (original.payload.as_ref().and_then(|p| p.get("transcription_uuid")).and_then(|v| v.as_str()), original.payload.as_ref().and_then(|p| p.get("context_uuid")).and_then(|v| v.as_str())) {
                        conn.execute_cached("INSERT OR IGNORE INTO backup_context_event_sources(transcription_uuid,source_uuid,local_uuid,source_name) SELECT ?1,a.source_uuid,a.local_uuid,a.source_name FROM backup_context_aliases a JOIN call_receipts r ON r.context_uuid=a.local_uuid WHERE a.source_uuid=?2 AND r.uuid=?3 AND r.transcription_uuid=?1", params![parent,source,original.row_uuid])?;
                    }
                }
                *touched = true;
                summary.applied += 1;
            }
            Applied::Skipped => summary.skipped += 1,
            Applied::Deferred => {
                summary.deferred = true;
                summary.skipped += 1;
            }
        }
    }
    if refresh_memberships { refresh_vocabulary_memberships(conn)?; }
    if summary.dictionary || summary.contexts || summary.dictionary_corrections {
        db::record_correction_history_decisions(conn)?;
    }
    Ok(summary)
}

fn keep_unknown_fields(conn: &Connection, op: &SyncOp) -> Result<()> {
    let everywhere = op.table == "contexts" && op.payload.as_ref().and_then(|payload| payload.get("is_everywhere")).and_then(serde_json::Value::as_bool) == Some(true);
    if !everywhere { return compat::keep_unknown_fields(conn, op, &op.row_uuid); }
    let local: String = conn.query_row_cached("SELECT uuid FROM contexts WHERE is_everywhere=1", [], |r| r.get(0))?;
    compat::keep_unknown_fields(conn, op, &local)
}

/// Applies changes one by one and keeps the ones this build cannot read, so a single change
/// from a newer version does not stop every other one behind it.
pub(super) fn apply_separately(conn: &Connection, ops: &[SyncOp], days: Option<i64>) -> Result<ApplySummary> {
    let mut summary = ApplySummary::default();
    let mut ordered: Vec<&SyncOp> = ops.iter().collect();
    ordered.sort_by_key(|op| apply_rank(op));
    for op in ordered {
        match apply_ops_with_retention(conn, std::slice::from_ref(op), days) {
            Ok(applied) => summary.merge(applied),
            Err(error) if unreadable(&error) => {
                // Only the outer message. The cause can quote the text of the change.
                log::warn!("sync: keeping a {} change this version cannot read: {error}", op.table);
                compat::keep_unknown_op(conn, op)?;
                summary.skipped += 1;
            }
            Err(error) => return Err(error),
        }
    }
    Ok(summary)
}

/// Whether the change itself is at fault, and not the disk or the database.
fn unreadable(error: &anyhow::Error) -> bool {
    !error.chain().any(|cause| matches!(cause.downcast_ref::<rusqlite::Error>(),
        Some(rusqlite::Error::SqliteFailure(failure, _)) if failure.code != rusqlite::ErrorCode::ConstraintViolation))
}

pub(super) fn apply_received(conn: &Connection, ops: &[SyncOp], days: Option<i64>) -> Result<ApplySummary> {
    match apply_ops_with_retention(conn, ops, days) {
        Err(error) if unreadable(&error) => apply_separately(conn, ops, days),
        result => result,
    }
}

fn log_applied(conn: &Connection, op: &SyncOp) -> Result<()> {
    sync_store::append_op(conn, op, op.ts_ms, &op.origin, op.origin_seq)
}

// Identity links are undirected and grow only: concurrent natural-key resolutions
// can choose different winners, but activity must follow every equivalent UUID.
pub(crate) fn reconcile_vocabulary_identities(conn: &Connection, uuid: &str) -> Result<()> {
    let linked: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM vocabulary_identity_links WHERE left_uuid=?1 OR right_uuid=?1)", [uuid], |r| r.get(0))?;
    if !linked { return Ok(()); }
    let mut stmt = conn.prepare("WITH RECURSIVE members(uuid) AS (SELECT ?1 UNION SELECT CASE WHEN l.left_uuid=m.uuid THEN l.right_uuid ELSE l.left_uuid END FROM vocabulary_identity_links l JOIN members m ON l.left_uuid=m.uuid OR l.right_uuid=m.uuid) SELECT uuid FROM members")?;
    let members = stmt.query_map([uuid], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);
    let mut usage: Option<String> = None;
    let mut mark: Option<(String, String, String, i64, String)> = None;
    for member in &members {
        let value: Option<String> = conn.query_row("SELECT MAX(value) FROM (SELECT last_used_at AS value FROM vocabulary_expiration_usage WHERE item_uuid=?1 UNION ALL SELECT created_at FROM dictionary WHERE uuid=?1)", [member], |r| r.get(0))?;
        if value > usage { usage = value; }
        let candidate: Option<(String, String, String, i64, String)> = conn.query_row("SELECT cutoff,request_id,deleted_at,policy_ts,policy_origin FROM vocabulary_expiration_marks WHERE item_uuid=?1", [member], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?))).optional()?;
        if candidate > mark { mark = candidate; }
    }
    for member in &members {
        if let Some(value) = &usage {
            let changed = conn.execute("INSERT INTO vocabulary_expiration_usage(item_uuid,last_used_at) VALUES (?1,?2) ON CONFLICT(item_uuid) DO UPDATE SET last_used_at=excluded.last_used_at WHERE excluded.last_used_at>last_used_at", params![member,value])?;
            if changed > 0 { append_self_log(conn, "vocabulary_expiration_usage", member, "upsert")?; }
        }
        if let Some((cutoff, request_id, deleted_at, policy_ts, policy_origin)) = &mark {
            let changed = conn.execute("INSERT INTO vocabulary_expiration_marks(item_uuid,cutoff,deleted_at,request_id,policy_ts,policy_origin) VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(item_uuid) DO UPDATE SET cutoff=excluded.cutoff,deleted_at=excluded.deleted_at,request_id=excluded.request_id,policy_ts=excluded.policy_ts,policy_origin=excluded.policy_origin WHERE excluded.cutoff>cutoff OR (excluded.cutoff=cutoff AND excluded.request_id>request_id)", params![member,cutoff,deleted_at,request_id,policy_ts,policy_origin])?;
            if changed > 0 { append_self_log(conn, "vocabulary_expiration_marks", member, "upsert")?; }
        }
    }
    Ok(())
}

fn link_vocabulary_identities(conn: &Connection, a: &str, b: &str) -> Result<bool> {
    let (left, right) = if a < b { (a,b) } else { (b,a) };
    let id = format!("{left}:{right}");
    let changed = conn.execute("INSERT OR IGNORE INTO vocabulary_identity_links(link_id,left_uuid,right_uuid) VALUES (?1,?2,?3)", params![id,left,right])? > 0;
    reconcile_vocabulary_identities(conn, left)?;
    Ok(changed)
}

fn apply_vocabulary_link(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    if op.is_delete() { return Ok(Applied::Skipped); }
    let payload = op.payload.as_ref().ok_or_else(|| anyhow!("invalid vocabulary identity link"))?;
    let left = payload.get("left_uuid").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("invalid vocabulary identity link"))?;
    let right = payload.get("right_uuid").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("invalid vocabulary identity link"))?;
    if Uuid::parse_str(left).is_err() || Uuid::parse_str(right).is_err() || left >= right || op.row_uuid != format!("{left}:{right}") { return Err(anyhow!("invalid vocabulary identity link")); }
    if !link_vocabulary_identities(conn, left, right)? { return Ok(Applied::Skipped); }
    log_applied(conn, op)?;
    Ok(Applied::Yes)
}

fn apply_vocabulary_usage(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    if op.is_delete() { return Ok(Applied::Skipped); }
    let value = op.payload.as_ref().and_then(|p| p.get("last_used_at")).and_then(|v| v.as_str()).ok_or_else(|| anyhow!("invalid vocabulary activity"))?;
    let valid: bool = conn.query_row("SELECT datetime(?1) IS NOT NULL AND datetime(?1)=?1", [value], |r| r.get(0))?;
    if !valid || Uuid::parse_str(&op.row_uuid).is_err() { return Err(anyhow!("invalid vocabulary activity")); }
    let changed = conn.execute("INSERT INTO vocabulary_expiration_usage(item_uuid,last_used_at) VALUES (?1,?2) ON CONFLICT(item_uuid) DO UPDATE SET last_used_at=excluded.last_used_at WHERE excluded.last_used_at>last_used_at", params![op.row_uuid,value])?;
    if changed == 0 { return Ok(Applied::Skipped); }
    log_applied(conn,op)?;
    reconcile_vocabulary_identities(conn, &op.row_uuid)?;
    Ok(Applied::Yes)
}

fn apply_vocabulary_expiration_event(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    anyhow::ensure!(!op.is_delete(), "expiration events must retain their history");
    let payload = op.payload.as_ref().ok_or_else(|| anyhow!("invalid vocabulary expiration event"))?;
    let item = payload.get("item_uuid").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("invalid vocabulary expiration event"))?;
    let cutoff = payload.get("cutoff").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("invalid vocabulary expiration event"))?;
    let deleted = payload.get("deleted_at").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("invalid vocabulary expiration event"))?;
    let policy_ts = payload.get("policy_ts").and_then(|v| v.as_i64()).ok_or_else(|| anyhow!("invalid vocabulary expiration event"))?;
    let policy_origin = payload.get("policy_origin").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("invalid vocabulary expiration event"))?;
    let version_ids = payload.get("version_ids").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("invalid vocabulary expiration event"))?;
    let versions: Vec<String> = serde_json::from_str(version_ids)?;
    let valid: bool = conn.query_row("SELECT datetime(?1)=?1 AND datetime(?2)=?2", params![cutoff,deleted], |r| r.get::<_,Option<bool>>(0))?.unwrap_or(false);
    anyhow::ensure!(valid && Uuid::parse_str(&op.row_uuid).is_ok() && Uuid::parse_str(item).is_ok() && policy_origin.len() <= 128
        && version_ids.len() <= 1_000_000 && versions.len() <= 10_000 && versions.iter().all(|id| Uuid::parse_str(id).is_ok()), "invalid vocabulary expiration event");
    let previous = row_payload(conn, "vocabulary_expiration_events", &op.row_uuid)?;
    if let Some(existing) = previous {
        let existing_item = existing["item_uuid"].as_str().unwrap_or("");
        let linked: bool = conn.query_row("WITH RECURSIVE ids(uuid) AS (SELECT ?1 UNION SELECT CASE WHEN l.left_uuid=ids.uuid THEN l.right_uuid ELSE l.left_uuid END FROM vocabulary_identity_links l JOIN ids ON l.left_uuid=ids.uuid OR l.right_uuid=ids.uuid) SELECT EXISTS(SELECT 1 FROM ids WHERE uuid=?2)", params![existing_item,item], |r| r.get(0))?;
        anyhow::ensure!(linked && existing["cutoff"] == cutoff && existing["deleted_at"] == deleted
            && existing["policy_ts"] == policy_ts && existing["policy_origin"] == policy_origin && existing["version_ids"] == version_ids, "expiration event identity changed");
        return Ok(Applied::Skipped);
    }
    conn.execute("INSERT INTO vocabulary_expiration_events(request_id,item_uuid,cutoff,deleted_at,policy_ts,policy_origin,version_ids) VALUES (?1,?2,?3,?4,?5,?6,?7)", params![op.row_uuid,item,cutoff,deleted,policy_ts,policy_origin,version_ids])?;
    log_applied(conn, op)?;
    Ok(Applied::Yes)
}

fn apply_vocabulary_mark(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    if op.is_delete() { return Ok(Applied::Skipped); }
    let payload = op.payload.as_ref().ok_or_else(|| anyhow!("invalid vocabulary expiration"))?;
    let cutoff = payload.get("cutoff").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("invalid vocabulary expiration"))?;
    let deleted_at = payload.get("deleted_at").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("invalid vocabulary expiration"))?;
    let request_id = payload.get("request_id").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("invalid vocabulary expiration"))?;
    let policy_ts = payload.get("policy_ts").and_then(|v| v.as_i64()).unwrap_or(0);
    let policy_origin = payload.get("policy_origin").and_then(|v| v.as_str()).unwrap_or("");
    let valid: bool = conn.query_row("SELECT datetime(?1)=?1 AND datetime(?2)=?2", params![cutoff,deleted_at], |r| r.get::<_,Option<bool>>(0))?.unwrap_or(false);
    if !valid || Uuid::parse_str(&op.row_uuid).is_err() || Uuid::parse_str(request_id).is_err() { return Err(anyhow!("invalid vocabulary expiration")); }
    let policy = vocabulary_policy(conn)?;
    if (policy_ts,policy_origin) > (policy.ts_ms,policy.origin.as_str()) { return Ok(Applied::Deferred); }
    if (policy_ts,policy_origin) < (policy.ts_ms,policy.origin.as_str()) {
        let retained: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM vocabulary_policy_retained WHERE request_id=?1)", [request_id], |r| r.get(0))?;
        if !retained { return Ok(Applied::Skipped); }
    }
    let changed = conn.execute("INSERT INTO vocabulary_expiration_marks(item_uuid,cutoff,deleted_at,request_id,policy_ts,policy_origin) VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(item_uuid) DO UPDATE SET cutoff=excluded.cutoff,deleted_at=excluded.deleted_at,request_id=excluded.request_id,policy_ts=excluded.policy_ts,policy_origin=excluded.policy_origin WHERE excluded.cutoff>cutoff OR (excluded.cutoff=cutoff AND excluded.request_id>request_id)", params![op.row_uuid,cutoff,deleted_at,request_id,policy_ts,policy_origin])?;
    if changed == 0 { return Ok(Applied::Skipped); }
    log_applied(conn, op)?;
    reconcile_vocabulary_identities(conn, &op.row_uuid)?;
    Ok(Applied::Yes)
}

fn log_anti_entropy_delete(conn: &Connection, table: &str, row_uuid: &str) -> Result<()> {
    append_self_log(conn, table, row_uuid, "delete")
}

fn log_natural_key_delete(conn: &Connection, row_uuid: &str) -> Result<()> {
    append_self_log(conn, NATURAL_KEY_TOMBSTONE_TABLE, row_uuid, "delete")
}

fn log_contexts_referencing_dictionary(conn: &Connection, dictionary_uuid: &str) -> Result<()> {
    let ids: Vec<i64> = {
        let mut stmt = conn.prepare(
            "SELECT dc.context_id FROM dictionary_contexts dc
             JOIN dictionary d ON d.id = dc.dictionary_id WHERE d.uuid = ?1",
        )?;
        let collected = stmt
            .query_map(params![dictionary_uuid], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        collected
    };
    log_context_upserts(conn, &ids)
}

fn log_contexts_referencing_snippet(conn: &Connection, snippet_uuid: &str) -> Result<()> {
    let ids: Vec<i64> = {
        let mut stmt = conn.prepare(
            "SELECT sc.context_id FROM snippet_contexts sc
             JOIN snippets s ON s.id = sc.snippet_id WHERE s.uuid = ?1",
        )?;
        let collected = stmt
            .query_map(params![snippet_uuid], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        collected
    };
    log_context_upserts(conn, &ids)
}

fn log_context_upserts(conn: &Connection, context_ids: &[i64]) -> Result<()> {
    for context_id in context_ids {
        let uuid: Option<String> = conn
            .query_row(
                "SELECT uuid FROM contexts WHERE id = ?1",
                params![context_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(uuid) = uuid {
            append_self_log(conn, "contexts", &uuid, "upsert")?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone)]
struct DictionaryCorrectionSnapshot {
    uuid: Option<String>,
    context_id: i64,
    mistake: String,
    auto_learned: bool,
    correction_count: i64,
    confidence_tier: String,
    last_seen_at: Option<String>,
    created_at: String,
}

#[derive(Debug, Default)]
struct DictionaryChildrenSnapshot {
    context_ids: Vec<i64>,
    corrections: Vec<DictionaryCorrectionSnapshot>,
}

fn capture_dictionary_children(
    conn: &Connection,
    dictionary_uuid: &str,
) -> Result<DictionaryChildrenSnapshot> {
    let Some(dictionary_id) = conn
        .query_row(
            "SELECT id FROM dictionary WHERE uuid = ?1",
            params![dictionary_uuid],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    else {
        return Ok(DictionaryChildrenSnapshot::default());
    };

    let mut context_ids: Vec<i64> = conn
        .prepare(
            "SELECT context_id FROM dictionary_contexts
              WHERE dictionary_id = ?1 ORDER BY context_id",
        )?
        .query_map(params![dictionary_id], |r| r.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let corrections = conn
        .prepare(
            "SELECT uuid, context_id, mistake, auto_learned, correction_count,
                    confidence_tier, last_seen_at, created_at
               FROM dictionary_corrections
              WHERE dictionary_id = ?1 ORDER BY id",
        )?
        .query_map(params![dictionary_id], |r| {
            Ok(DictionaryCorrectionSnapshot {
                uuid: r.get(0)?,
                context_id: r.get(1)?,
                mistake: r.get(2)?,
                auto_learned: r.get::<_, i64>(3)? != 0,
                correction_count: r.get(4)?,
                confidence_tier: r.get(5)?,
                last_seen_at: r.get(6)?,
                created_at: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    for correction in &corrections {
        if !context_ids.contains(&correction.context_id) {
            context_ids.push(correction.context_id);
        }
    }

    Ok(DictionaryChildrenSnapshot {
        context_ids,
        corrections,
    })
}

fn correction_confidence_rank(tier: &str) -> u8 {
    match tier {
        "high" => 3,
        "medium" => 2,
        "low" => 1,
        _ => 0,
    }
}

fn later_timestamp(left: Option<String>, right: Option<String>) -> Option<String> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.max(right)),
        (left, right) => left.or(right),
    }
}

fn restore_dictionary_children(
    conn: &Connection,
    children: &DictionaryChildrenSnapshot,
    winner_dictionary_id: i64,
) -> Result<()> {
    let mut touched_contexts = Vec::new();
    for context_id in &children.context_ids {
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM contexts WHERE id = ?1)",
            params![context_id],
            |r| r.get(0),
        )?;
        if !exists {
            continue;
        }
        let inserted = conn.execute(
            "INSERT OR IGNORE INTO dictionary_contexts (context_id, dictionary_id)
             VALUES (?1, ?2)",
            params![context_id, winner_dictionary_id],
        )?;
        if inserted > 0 {
            touched_contexts.push(*context_id);
        }
    }

    for source in &children.corrections {
        let context_exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM contexts WHERE id = ?1)",
            params![source.context_id],
            |r| r.get(0),
        )?;
        if !context_exists {
            if let Some(uuid) = source.uuid.as_deref() {
                log_anti_entropy_delete(conn, "dictionary_corrections", uuid)?;
            }
            continue;
        }

        let existing: Option<ExistingCorrection> = conn
            .query_row(
                "SELECT id, uuid, auto_learned, correction_count,
                        confidence_tier, last_seen_at
                   FROM dictionary_corrections
                  WHERE context_id = ?1 AND dictionary_id = ?2 AND mistake = ?3
                  LIMIT 1",
                params![source.context_id, winner_dictionary_id, source.mistake],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get::<_, i64>(2)? != 0,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .optional()?;

        if let Some((target_id, target_uuid, target_auto, target_count, target_tier, target_last)) =
            existing
        {
            let target_is_manual = !target_auto;
            let source_is_manual = !source.auto_learned;
            let (auto_learned, correction_count, confidence_tier, last_seen_at) =
                if source_is_manual || target_is_manual {
                    if source_is_manual && !target_is_manual {
                        (
                            false,
                            source.correction_count,
                            "manual".to_string(),
                            source.last_seen_at.clone(),
                        )
                    } else {
                        (
                            false,
                            target_count,
                            "manual".to_string(),
                            target_last.clone(),
                        )
                    }
                } else {
                    (
                        true,
                        target_count + source.correction_count,
                        if correction_confidence_rank(&source.confidence_tier)
                            > correction_confidence_rank(&target_tier)
                        {
                            source.confidence_tier.clone()
                        } else {
                            target_tier.clone()
                        },
                        later_timestamp(target_last.clone(), source.last_seen_at.clone()),
                    )
                };
            conn.execute(
                "UPDATE dictionary_corrections
                    SET auto_learned = ?2, correction_count = ?3,
                        confidence_tier = ?4, last_seen_at = ?5
                  WHERE id = ?1",
                params![
                    target_id,
                    auto_learned as i64,
                    correction_count,
                    confidence_tier,
                    last_seen_at
                ],
            )?;
            if let Some(target_uuid) = target_uuid.as_deref() {
                append_self_log(conn, "dictionary_corrections", target_uuid, "upsert")?;
            }
            if let Some(source_uuid) = source.uuid.as_deref() {
                if Some(source_uuid) != target_uuid.as_deref() {
                    log_anti_entropy_delete(conn, "dictionary_corrections", source_uuid)?;
                }
            }
            continue;
        }

        let mapping_uuid = source
            .uuid
            .clone()
            .unwrap_or_else(|| Uuid::new_v4().to_string());
        let inserted = conn.execute(
            "INSERT INTO dictionary_corrections
               (uuid, context_id, dictionary_id, mistake, auto_learned,
                correction_count, confidence_tier, last_seen_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                mapping_uuid,
                source.context_id,
                winner_dictionary_id,
                source.mistake,
                source.auto_learned as i64,
                source.correction_count,
                source.confidence_tier,
                source.last_seen_at,
                source.created_at,
            ],
        );
        match inserted {
            Ok(_) => {
                append_self_log(conn, "dictionary_corrections", &mapping_uuid, "upsert")?;
                if !touched_contexts.contains(&source.context_id) {
                    touched_contexts.push(source.context_id);
                }
            }
            Err(rusqlite::Error::SqliteFailure(err, _))
                if err.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                let fresh_uuid = Uuid::new_v4().to_string();
                conn.execute(
                    "INSERT INTO dictionary_corrections
                       (uuid, context_id, dictionary_id, mistake, auto_learned,
                        correction_count, confidence_tier, last_seen_at, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    params![
                        fresh_uuid,
                        source.context_id,
                        winner_dictionary_id,
                        source.mistake,
                        source.auto_learned as i64,
                        source.correction_count,
                        source.confidence_tier,
                        source.last_seen_at,
                        source.created_at,
                    ],
                )?;
                append_self_log(conn, "dictionary_corrections", &fresh_uuid, "upsert")?;
                if let Some(source_uuid) = source.uuid.as_deref() {
                    log_anti_entropy_delete(conn, "dictionary_corrections", source_uuid)?;
                }
            }
            Err(err) => {
                return Err(anyhow!(
                    "sync: restoring dictionary correction failed: {err}"
                ))
            }
        }
    }
    log_context_upserts(conn, &touched_contexts)?;
    Ok(())
}

fn op_payload<'a, T: Deserialize<'a>>(
    op: &'a SyncOp,
    missing: &'static str,
    invalid: &'static str,
) -> Result<T> {
    T::deserialize(
        op.payload
            .as_ref()
            .ok_or_else(|| anyhow!("{missing} upsert missing payload"))?,
    )
    .with_context(|| format!("invalid {invalid} payload"))
}

#[derive(Deserialize)]
struct CleanupCacheRow {
    clean_text: String,
    created: i64,
    expires: i64,
    snippet: bool,
}

fn apply_cleanup_cache_op(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    if !db::shareable_cache_key(&op.row_uuid) || !matches!(op.op.as_str(), "upsert" | "delete") {
        return Ok(Applied::Skipped);
    }
    let mut restoring = false;
    if let Some(stamp) = latest_stamp(conn, "cleanup_cache", &op.row_uuid)? {
        if !op.newer_than(&stamp) {
            let same_upsert = !op.is_delete()
                && op.stamp() == (stamp.0, stamp.1.as_str(), stamp.2)
                && latest_op_name(conn, "cleanup_cache", &op.row_uuid)?.as_deref() == Some("upsert")
                && !conn.query_row("SELECT EXISTS(SELECT 1 FROM cleanup_cache WHERE key=?1)", [&op.row_uuid], |r| r.get::<_, bool>(0))?;
            if !same_upsert || op.payload.is_none() { return Ok(Applied::Skipped); }
            restoring = true;
        }
    }
    if op.is_delete() {
        conn.execute("DELETE FROM cleanup_cache WHERE key=?1", [&op.row_uuid])?;
        log_applied(conn, op)?;
        return Ok(Applied::Yes);
    }
    if !db::cleanup_cache_enabled_conn(conn)? { return Ok(Applied::Skipped); }
    if op.payload.is_none() {
        conn.execute("DELETE FROM cleanup_cache WHERE key=?1", [&op.row_uuid])?;
        log_applied(conn, op)?;
        return Ok(Applied::Yes);
    }
    let row: CleanupCacheRow = op_payload(op, "cleanup cache", "cleanup cache")?;
    let now = chrono::Utc::now().timestamp();
    let rejected = db::cleanup_cache_rejection_id(&op.row_uuid, &db::cleanup_cache_result_hash(&row.clean_text))
        .map(|id| conn.query_row("SELECT EXISTS(SELECT 1 FROM sync_log WHERE table_name='cleanup_cache_rejection' AND row_uuid=?1)", [id], |r| r.get::<_, bool>(0)))
        .transpose()?.unwrap_or(false);
    if rejected || row.clean_text.len() > 64 * 1024 || row.created > now + 300 || row.created <= now - 7 * 86400 || row.expires <= now {
        if restoring { return Ok(Applied::Skipped); }
        conn.execute("DELETE FROM cleanup_cache WHERE key=?1", [&op.row_uuid])?;
        log_applied(conn, op)?;
        return Ok(Applied::Yes);
    }
    let expires = row.expires.min(row.created + 7 * 86400);
    conn.execute("INSERT INTO cleanup_cache(key, clean_text, hit_count, created_at, last_hit_at, expires_at, created_at_epoch, last_hit_at_epoch, expires_at_epoch, is_snippet) VALUES (?1, ?2, 1, datetime(?3,'unixepoch'), datetime('now'), datetime(?4,'unixepoch'), ?3, CAST(strftime('%s','now') AS INTEGER), ?4, ?5) ON CONFLICT(key) DO UPDATE SET clean_text=excluded.clean_text, hit_count=1, created_at=excluded.created_at, last_hit_at=excluded.last_hit_at, expires_at=excluded.expires_at, created_at_epoch=excluded.created_at_epoch, last_hit_at_epoch=excluded.last_hit_at_epoch, expires_at_epoch=excluded.expires_at_epoch, is_snippet=excluded.is_snippet", params![op.row_uuid, row.clean_text, row.created, expires, row.snippet])?;
    db::cleanup_cache_enforce_budget_conn(conn)?;
    if restoring && !conn.query_row("SELECT EXISTS(SELECT 1 FROM cleanup_cache WHERE key=?1)", [&op.row_uuid], |r| r.get::<_, bool>(0))? {
        return Ok(Applied::Skipped);
    }
    log_applied(conn, op)?;
    Ok(Applied::Yes)
}

fn apply_cleanup_cache_rejection(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    let Some((key, hash)) = op.row_uuid.rsplit_once(':') else { return Ok(Applied::Skipped); };
    if !op.is_delete() || db::cleanup_cache_rejection_id(key, hash).as_deref() != Some(op.row_uuid.as_str()) {
        return Ok(Applied::Skipped);
    }
    if latest_stamp(conn, "cleanup_cache_rejection", &op.row_uuid)?.is_some_and(|stamp| !op.newer_than(&stamp)) {
        return Ok(Applied::Skipped);
    }
    let current: Option<String> = conn.query_row("SELECT clean_text FROM cleanup_cache WHERE key=?1", [key], |r| r.get(0)).optional()?;
    if current.as_deref().is_some_and(|text| db::cleanup_cache_result_hash(text) == hash) {
        conn.execute("DELETE FROM cleanup_cache WHERE key=?1", [key])?;
    }
    log_applied(conn, op)?;
    Ok(Applied::Yes)
}

fn apply_dictionary_op(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    if op.table == NATURAL_KEY_TOMBSTONE_TABLE {
        return apply_dictionary_natural_key_delete(conn, op);
    }
    if op.is_delete() {
        return apply_simple_delete(conn, op, "dictionary", "dictionary");
    }
    let row: DictionaryRow = op_payload(op, "dictionary", "dictionary")?;
    if let Some(basis) = &row.restore_basis {
        anyhow::ensure!(!basis.origin.is_empty() && basis.origin.len() <= 128 && basis.origin_seq > 0, "Invalid dictionary restore basis");
    }
    let deleted = latest_is_delete(conn, "dictionary", &op.row_uuid)?;
    let observed_delete = if deleted {
        let stamp = latest_stamp(conn, "dictionary", &op.row_uuid)?.context("Missing dictionary deletion stamp")?;
        row.restore_basis.as_ref().is_some_and(|basis| basis.origin == stamp.1 && basis.origin_seq == stamp.2)
    } else { false };
    if deleted && !observed_delete {
            if !has_seen_sync_op(conn, op)? {
                archive_dictionary_review(conn, op, &row.term)?;
            }
            return Ok(Applied::Skipped);
    }
    if !deleted {
        let current_basis: Option<(String,i64)> = conn.query_row("SELECT b.delete_origin,b.delete_seq FROM vocabulary_dictionary_restore_basis b JOIN dictionary d ON d.uuid=b.dictionary_uuid WHERE b.dictionary_uuid=?1", [&op.row_uuid], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
        if let Some((origin,origin_seq)) = current_basis {
            let observed = row.restore_basis.as_ref().is_some_and(|basis| basis.origin == origin && basis.origin_seq == origin_seq);
            if !observed {
                if !has_seen_sync_op(conn, op)? { archive_dictionary_review(conn, op, &row.term)?; }
                return Ok(Applied::Skipped);
            }
        }
    }
    if !observed_delete && latest_dictionary_stamp(conn, &op.row_uuid)?.is_some_and(|stamp| !op.newer_than(&stamp)) {
        return Ok(Applied::Skipped);
    }
    if row.replacement_confidence.as_deref().is_some_and(|value| !matches!(value, "low" | "default" | "high")) {
        anyhow::bail!("Invalid dictionary replacement confidence");
    }

    let insert = |conn: &Connection| -> rusqlite::Result<usize> {
        conn.execute(
            "INSERT INTO dictionary (uuid, term, mistake, auto_learned, correction_count, confidence_tier, last_seen_at, created_at, replacement_confidence)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, COALESCE(?9, 'default'))
             ON CONFLICT(uuid) DO UPDATE SET
               term = excluded.term, mistake = NULL,
               auto_learned = excluded.auto_learned,
               correction_count = excluded.correction_count,
               confidence_tier = excluded.confidence_tier,
               last_seen_at = excluded.last_seen_at,
               replacement_confidence = COALESCE(?9, dictionary.replacement_confidence)",
            params![
                op.row_uuid,
                row.term,
                Option::<String>::None,
                row.auto_learned as i64,
                row.correction_count,
                row.confidence_tier,
                row.last_seen_at,
                row.created_at,
                row.replacement_confidence
            ],
        )
    };
    let applied = apply_with_natural_key_resolution(conn, op, "dictionary", insert, &|conn| {
        conflicting_uuid(conn, "dictionary", "term", &row.term, &op.row_uuid)
    })?;
    if applied == Applied::Yes {
        if let Some(basis) = &row.restore_basis {
            conn.execute("INSERT INTO vocabulary_dictionary_restore_basis(dictionary_uuid,delete_origin,delete_seq) VALUES (?1,?2,?3) ON CONFLICT(dictionary_uuid) DO UPDATE SET delete_origin=excluded.delete_origin,delete_seq=excluded.delete_seq", params![op.row_uuid,basis.origin,basis.origin_seq])?;
        } else {
            conn.execute("DELETE FROM vocabulary_dictionary_restore_basis WHERE dictionary_uuid=?1", [&op.row_uuid])?;
        }
    }
    Ok(applied)
}

fn archive_dictionary_review(conn: &Connection, op: &SyncOp, term: &str) -> Result<()> {
    archive_vocabulary_review_payload(conn, "dictionary", &op.row_uuid, op)?;
    conn.execute("INSERT OR IGNORE INTO vocabulary_membership_reviews(context_uuid,dictionary_uuid,dictionary_term,reason)
        SELECT DISTINCT context_uuid,?1,?2,'offline_deletion' FROM vocabulary_membership_dots WHERE dictionary_uuid=?1", params![op.row_uuid,term])?;
    conn.execute("INSERT OR IGNORE INTO vocabulary_membership_reviews(context_uuid,dictionary_uuid,dictionary_term,reason)
        SELECT uuid,?1,?2,'offline_deletion' FROM contexts WHERE is_everywhere=1 AND NOT EXISTS
        (SELECT 1 FROM vocabulary_membership_reviews WHERE dictionary_uuid=?1)", params![op.row_uuid,term])?;
    Ok(())
}

fn has_seen_sync_op(conn: &Connection, op: &SyncOp) -> Result<bool> {
    Ok(conn.query_row("SELECT EXISTS(SELECT 1 FROM sync_log WHERE table_name=?1 AND row_uuid=?2 AND op=?3 AND ts_ms=?4 AND origin=?5 AND origin_seq=?6)", params![op.table,op.row_uuid,op.op,op.ts_ms,op.origin,op.origin_seq], |r| r.get(0))?)
}

fn archive_vocabulary_review_payload(conn: &Connection, kind: &str, dictionary_uuid: &str, op: &SyncOp) -> Result<()> {
    let payload = op.payload.as_ref().ok_or_else(|| anyhow!("missing vocabulary review payload"))?;
    let key = vocabulary_review_key(kind, &op.row_uuid, &op.origin, op.origin_seq)?;
    if latest_is_delete(conn, "vocabulary_review_payloads", &key)? { return Ok(()); }
    let encoded = serde_json::to_string(payload)?;
    let existing: Option<(String,String)> = conn.query_row("SELECT dictionary_uuid,payload FROM vocabulary_review_payloads WHERE kind=?1 AND row_uuid=?2 AND origin=?3 AND origin_seq=?4", params![kind,op.row_uuid,op.origin,op.origin_seq], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
    if let Some((dictionary, previous)) = existing {
        anyhow::ensure!(dictionary == dictionary_uuid && previous == encoded, "vocabulary review operation changed");
        return Ok(());
    }
    conn.execute("INSERT INTO vocabulary_review_payloads(kind,row_uuid,dictionary_uuid,payload,ts_ms,origin,origin_seq)
      VALUES (?1,?2,?3,?4,?5,?6,?7)",
      params![kind,op.row_uuid,dictionary_uuid,encoded,op.ts_ms,op.origin,op.origin_seq])?;
    append_self_log(conn, "vocabulary_review_payloads", &key, "upsert")?;
    Ok(())
}

fn apply_vocabulary_review_payload(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    let (kind,row_uuid,origin,origin_seq) = vocabulary_review_parts(&op.row_uuid)?;
    if latest_is_delete(conn, "vocabulary_review_payloads", &op.row_uuid)? { return Ok(Applied::Skipped); }
    if op.is_delete() {
        conn.execute("DELETE FROM vocabulary_review_payloads WHERE kind=?1 AND row_uuid=?2 AND origin=?3 AND origin_seq=?4", params![kind,row_uuid,origin,origin_seq])?;
        log_applied(conn, op)?;
        return Ok(Applied::Yes);
    }
    let payload = op.payload.as_ref().context("Missing vocabulary review payload")?;
    let dictionary_uuid = payload.get("dictionary_uuid").and_then(|v| v.as_str()).context("Missing review dictionary identity")?;
    let encoded = payload.get("payload").and_then(|v| v.as_str()).context("Missing saved review value")?;
    let ts_ms = payload.get("ts_ms").and_then(|v| v.as_i64()).context("Missing review timestamp")?;
    anyhow::ensure!(!dictionary_uuid.is_empty() && dictionary_uuid.len() <= 128 && encoded.len() <= 65536, "Invalid saved review value");
    let (term, context_uuid) = if kind == "dictionary" {
        let row: DictionaryRow = serde_json::from_str(encoded)?;
        (row.term, None)
    } else {
        let row: DictionaryCorrectionRow = serde_json::from_str(encoded)?;
        anyhow::ensure!(row.dictionary_uuid == dictionary_uuid, "Review dictionary identity changed");
        (row.dictionary_term, Some(row.context_uuid))
    };
    let existing: Option<(String,String)> = conn.query_row("SELECT dictionary_uuid,payload FROM vocabulary_review_payloads WHERE kind=?1 AND row_uuid=?2 AND origin=?3 AND origin_seq=?4", params![kind,row_uuid,origin,origin_seq], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
    if let Some((old_dictionary, old_payload)) = existing {
        anyhow::ensure!(old_dictionary == dictionary_uuid && old_payload == encoded, "vocabulary review operation changed");
        return Ok(Applied::Skipped);
    }
    conn.execute("INSERT INTO vocabulary_review_payloads(kind,row_uuid,dictionary_uuid,payload,ts_ms,origin,origin_seq) VALUES (?1,?2,?3,?4,?5,?6,?7)", params![kind,row_uuid,dictionary_uuid,encoded,ts_ms,origin,origin_seq])?;
    if let Some(context) = context_uuid {
        conn.execute("INSERT OR IGNORE INTO vocabulary_membership_reviews(context_uuid,dictionary_uuid,dictionary_term,reason) VALUES (?1,?2,?3,'offline_deletion')", params![context,dictionary_uuid,term])?;
    } else {
        conn.execute("INSERT OR IGNORE INTO vocabulary_membership_reviews(context_uuid,dictionary_uuid,dictionary_term,reason) SELECT uuid,?1,?2,'offline_deletion' FROM contexts WHERE is_everywhere=1", params![dictionary_uuid,term])?;
    }
    log_applied(conn, op)?;
    Ok(Applied::Yes)
}

fn resolve_correction_dictionary_id(
    conn: &Connection,
    row: &DictionaryCorrectionRow,
) -> Result<Option<i64>> {
    let by_uuid = conn
        .query_row(
            "SELECT id FROM dictionary WHERE uuid = ?1",
            params![row.dictionary_uuid],
            |r| r.get::<_, i64>(0),
        )
        .optional()?;
    if by_uuid.is_some() {
        return Ok(by_uuid);
    }

    let term = row.dictionary_term.trim();
    if term.is_empty() {
        return Ok(None);
    }
    conn.query_row(
        "SELECT id FROM dictionary WHERE term = ?1",
        params![term],
        |r| r.get::<_, i64>(0),
    )
    .optional()
    .map_err(Into::into)
}

fn with_sync_savepoint<T>(
    conn: &Connection,
    f: impl FnOnce(&Connection) -> Result<T>,
) -> Result<T> {
    conn.execute_batch("SAVEPOINT sync_dictionary_reparent")?;
    match f(conn) {
        Ok(value) => {
            conn.execute_batch("RELEASE sync_dictionary_reparent")?;
            Ok(value)
        }
        Err(error) => {
            if let Err(rollback_error) = conn.execute_batch("ROLLBACK TO sync_dictionary_reparent")
            {
                log::error!(
                    "sync: failed to roll back dictionary reparent savepoint: {rollback_error}"
                );
            }
            if let Err(release_error) = conn.execute_batch("RELEASE sync_dictionary_reparent") {
                log::error!(
                    "sync: failed to release dictionary reparent savepoint: {release_error}"
                );
            }
            Err(error)
        }
    }
}

fn correction_target_for_natural_key(
    conn: &Connection,
    context_id: i64,
    mistake: &str,
    exclude_id: Option<i64>,
) -> Result<Option<CorrectionTarget>> {
    conn.query_row(
        "SELECT id, uuid, dictionary_id, auto_learned
           FROM dictionary_corrections
          WHERE context_id = ?1 AND mistake = ?2
            AND (?3 IS NULL OR id != ?3)
          ORDER BY id LIMIT 1",
        params![context_id, mistake, exclude_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get::<_, i64>(3)? != 0)),
    )
    .optional()
    .map_err(Into::into)
}


fn correction_uuid_exists(conn: &Connection, uuid: &str) -> Result<Option<CorrectionIdentity>> {
    conn.query_row(
        "SELECT id, context_id, dictionary_id, mistake, auto_learned
           FROM dictionary_corrections WHERE uuid = ?1",
        params![uuid],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get::<_, i64>(4)? != 0,
            ))
        },
    )
    .optional()
    .map_err(Into::into)
}

fn remote_correction_wins(
    remote_auto_learned: bool,
    local_auto_learned: bool,
    remote_stamp: (i64, &str, i64),
    local_stamp: (i64, String, i64),
) -> bool {
    match (remote_auto_learned, local_auto_learned) {
        (false, true) => true,
        (true, false) => false,
        _ => remote_stamp > (local_stamp.0, local_stamp.1.as_str(), local_stamp.2),
    }
}

fn delete_local_correction_for_remote_winner(
    conn: &Connection,
    correction_id: i64,
    correction_uuid: Option<&str>,
) -> Result<()> {
    conn.execute(
        "DELETE FROM dictionary_corrections WHERE id = ?1",
        params![correction_id],
    )?;
    if let Some(uuid) = correction_uuid {
        append_self_log(conn, "dictionary_corrections", uuid, "delete")?;
    }
    Ok(())
}

type CorrectionDecisionVersion = (String, String, String, bool, String, String);

fn apply_vocabulary_correction_decision(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    anyhow::ensure!(!op.is_delete(), "correction decisions must retain their history");
    let payload = op.payload.as_ref().ok_or_else(|| anyhow!("invalid correction decision"))?;
    let winner = payload.get("winner_version").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("invalid correction decision"))?;
    let loser = payload.get("loser_version").and_then(|v| v.as_str()).ok_or_else(|| anyhow!("invalid correction decision"))?;
    anyhow::ensure!(Uuid::parse_str(winner).is_ok() && Uuid::parse_str(loser).is_ok()
        && winner != loser && op.row_uuid == format!("{winner}:{loser}"), "invalid correction decision");
    let load = |id: &str| -> Result<Option<CorrectionDecisionVersion>> {
        Ok(conn.query_row("SELECT context_uuid,dictionary_uuid,mistake,auto_learned,created_at,correction_uuid FROM vocabulary_correction_versions WHERE version_id=?1", [id],
            |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?,r.get(5)?))).optional()?)
    };
    let (Some(a),Some(b)) = (load(winner)?,load(loser)?) else { return Ok(Applied::Deferred); };
    let context = |id: &str| -> Result<String> {
        let resolved: String = conn.query_row("SELECT COALESCE((SELECT local_uuid FROM backup_context_aliases WHERE source_uuid=?1),?1)", [id], |r| r.get(0))?;
        let everywhere: bool = conn.query_row("SELECT ?1='everywhere-0000-0000-0000-000000000001' OR ?2='everywhere-0000-0000-0000-000000000001' OR EXISTS(SELECT 1 FROM sync_everywhere_aliases WHERE uuid IN (?1,?2)) OR EXISTS(SELECT 1 FROM contexts WHERE uuid IN (?1,?2) AND is_everywhere=1)", params![id,resolved], |r| r.get(0))?;
        if everywhere { return Ok("everywhere-0000-0000-0000-000000000001".to_string()); }
        Ok(resolved)
    };
    let variants = |value: &str| value.split(',').map(str::trim).filter(|part| !part.is_empty()).map(str::to_lowercase).collect::<std::collections::HashSet<_>>();
    anyhow::ensure!(context(&a.0)? == context(&b.0)? && a.1 != b.1
        && !variants(&a.2).is_disjoint(&variants(&b.2))
        && (!a.3,a.4.as_str(),a.5.as_str(),winner) > (!b.3,b.4.as_str(),b.5.as_str(),loser),
        "invalid correction decision");
    let changed = conn.execute("INSERT OR IGNORE INTO vocabulary_correction_decisions(decision_id,winner_version,loser_version) VALUES (?1,?2,?3)", params![op.row_uuid,winner,loser])?;
    if changed == 0 { return Ok(Applied::Skipped); }
    conn.execute("INSERT OR IGNORE INTO vocabulary_membership_reviews(context_uuid,dictionary_uuid,dictionary_term,reason) SELECT context_uuid,dictionary_uuid,dictionary_term,'correction_conflict' FROM vocabulary_correction_versions WHERE version_id=?1", [loser])?;
    log_applied(conn, op)?;
    Ok(Applied::Yes)
}

fn apply_vocabulary_correction_version(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    anyhow::ensure!(!op.is_delete(), "correction versions must retain retirement history");
    Uuid::parse_str(&op.row_uuid).map_err(|_| anyhow!("invalid correction version"))?;
    let row: VocabularyCorrectionVersion = op_payload(op, "correction version", "correction version")?;
    anyhow::ensure!(!row.correction_uuid.is_empty() && row.correction_uuid.len() <= 128
        && !row.context_uuid.is_empty() && row.context_uuid.len() <= 128
        && !row.dictionary_uuid.is_empty() && row.dictionary_uuid.len() <= 128
        && !row.dictionary_term.is_empty() && row.dictionary_term.len() <= 4096
        && !row.mistake.is_empty() && row.mistake.len() <= 4096
        && row.created_at.len() <= 128 && row.seen_retired.len() <= 1_000_000 && row.seen_expired.len() <= 1_000_000,
        "invalid correction version");
    let seen_retired: Vec<String> = serde_json::from_str(&row.seen_retired)?;
    let seen_expired: Vec<String> = serde_json::from_str(&row.seen_expired)?;
    anyhow::ensure!(seen_retired.len() <= 10_000 && seen_expired.len() <= 10_000
        && seen_retired.iter().all(|id| Uuid::parse_str(id).is_ok())
        && seen_expired.iter().all(|value| value.split_once(':').is_some_and(|(item, request)| Uuid::parse_str(item).is_ok() && Uuid::parse_str(request).is_ok())),
        "invalid correction version dependencies");
    let prior = row_payload(conn, "vocabulary_correction_versions", &op.row_uuid)?;
    if let Some(mut existing) = prior {
        let old_retired = existing["retired"].as_bool().unwrap_or(false);
        existing["retired"] = serde_json::Value::Bool(row.retired);
        anyhow::ensure!(existing == serde_json::to_value(&row)?, "correction version identity changed");
        if old_retired || !row.retired { return Ok(Applied::Skipped); }
        conn.execute("UPDATE vocabulary_correction_versions SET retired=1 WHERE version_id=?1", [&op.row_uuid])?;
    } else {
        conn.execute("INSERT INTO vocabulary_correction_versions(version_id,correction_uuid,context_uuid,dictionary_uuid,dictionary_term,mistake,auto_learned,created_at,seen_retired,seen_expired,retired,legacy)
          VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)", params![op.row_uuid,row.correction_uuid,row.context_uuid,row.dictionary_uuid,row.dictionary_term,row.mistake,row.auto_learned,row.created_at,row.seen_retired,row.seen_expired,row.retired,row.legacy])?;
    }
    log_applied(conn, op)?;
    Ok(Applied::Yes)
}

fn apply_vocabulary_membership_dot(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    anyhow::ensure!(!op.is_delete(), "membership dots must retain removal history");
    Uuid::parse_str(&op.row_uuid).map_err(|_| anyhow!("invalid membership dot"))?;
    let row: VocabularyMembershipDot = op_payload(op, "vocabulary membership", "vocabulary membership")?;
    anyhow::ensure!(!row.context_uuid.is_empty() && row.context_uuid.len() <= 128
        && !row.dictionary_uuid.is_empty() && row.dictionary_uuid.len() <= 128
        && !row.dictionary_term.is_empty() && row.dictionary_term.len() <= 4096,
        "invalid vocabulary membership");
    let previous: Option<(String, String, String, bool, bool)> = conn.query_row(
        "SELECT context_uuid,dictionary_uuid,dictionary_term,removed,legacy FROM vocabulary_membership_dots WHERE dot=?1",
        [&op.row_uuid], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)),
    ).optional()?;
    if let Some((context, dictionary, term, _, legacy)) = previous.as_ref() {
        anyhow::ensure!(context == &row.context_uuid && dictionary == &row.dictionary_uuid
            && term == &row.dictionary_term && *legacy == row.legacy, "membership dot identity changed");
    }
    let prior_membership: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM dictionary_contexts dc JOIN contexts c ON c.id=dc.context_id
           JOIN dictionary d ON d.id=dc.dictionary_id
          WHERE (c.uuid=?1 OR (c.is_everywhere=1 AND ?1='everywhere-0000-0000-0000-000000000001')
             OR c.uuid=(SELECT local_uuid FROM backup_context_aliases WHERE source_uuid=?1))
            AND (d.uuid=?2 OR d.term=?3))",
        params![row.context_uuid,row.dictionary_uuid,row.dictionary_term], |r| r.get(0),
    )?;
    let needs_legacy_review = row.legacy && !row.removed && previous.is_none() && !prior_membership
        && sync_store::get_setting_stamp(conn, "vocabulary_preupgrade_peers")?.is_some_and(|stamp| stamp.ts_ms != 0);
    if needs_legacy_review {
        conn.execute("INSERT OR IGNORE INTO vocabulary_membership_reviews(context_uuid,dictionary_uuid,dictionary_term,reason) VALUES (?1,?2,?3,'preupgrade')",
            params![row.context_uuid,row.dictionary_uuid,row.dictionary_term])?;
    }
    let changed = previous.as_ref().is_none_or(|old| !old.3 && row.removed);
    if changed {
        conn.execute("INSERT INTO vocabulary_membership_dots(dot,context_uuid,dictionary_uuid,dictionary_term,removed,legacy)
          VALUES (?1,?2,?3,?4,?5,?6) ON CONFLICT(dot) DO UPDATE SET removed=MAX(removed,excluded.removed)",
          params![op.row_uuid,row.context_uuid,row.dictionary_uuid,row.dictionary_term,row.removed,row.legacy])?;
        log_applied(conn, op)?;
    }
    if !materialize_vocabulary_membership(conn, &row)? {
        if row.removed || previous.as_ref().is_some_and(|old| old.3) {
            return Ok(if changed { Applied::Yes } else { Applied::Skipped });
        }
        if latest_is_delete(conn, "dictionary", &row.dictionary_uuid)?
            || latest_is_delete(conn, "contexts", &row.context_uuid)? {
            if changed {
                conn.execute("INSERT OR IGNORE INTO vocabulary_membership_reviews(context_uuid,dictionary_uuid,dictionary_term,reason) VALUES (?1,?2,?3,'offline_deletion')",
                    params![row.context_uuid,row.dictionary_uuid,row.dictionary_term])?;
            }
            return Ok(if changed { Applied::Yes } else { Applied::Skipped });
        }
        return Ok(Applied::Deferred);
    }
    Ok(if changed { Applied::Yes } else { Applied::Skipped })
}

fn materialize_vocabulary_membership(conn: &Connection, row: &VocabularyMembershipDot) -> Result<bool> {
    let context_id: Option<i64> = conn.query_row(
        "SELECT id FROM contexts WHERE uuid=?1 OR (is_everywhere=1 AND ?1='everywhere-0000-0000-0000-000000000001')
           OR uuid=(SELECT local_uuid FROM backup_context_aliases WHERE source_uuid=?1 AND NOT EXISTS(SELECT 1 FROM contexts WHERE uuid=?1))
         ORDER BY (uuid=?1) DESC LIMIT 1", [&row.context_uuid], |r| r.get(0),
    ).optional()?;
    let dictionary_id: Option<i64> = conn.query_row(
        "WITH RECURSIVE ids(uuid) AS (SELECT ?1 UNION SELECT CASE WHEN l.left_uuid=ids.uuid THEN l.right_uuid ELSE l.left_uuid END
           FROM vocabulary_identity_links l JOIN ids ON l.left_uuid=ids.uuid OR l.right_uuid=ids.uuid)
         SELECT id FROM dictionary WHERE uuid IN (SELECT uuid FROM ids) OR term=?2 ORDER BY (uuid=?1) DESC LIMIT 1",
        params![row.dictionary_uuid,row.dictionary_term], |r| r.get(0),
    ).optional()?;
    let (Some(context_id), Some(dictionary_id)) = (context_id, dictionary_id) else { return Ok(false); };
    let active: bool = conn.query_row(
        "WITH RECURSIVE ids(uuid) AS (
           SELECT ?2 UNION SELECT uuid FROM dictionary WHERE id=?3
           UNION SELECT CASE WHEN l.left_uuid=ids.uuid THEN l.right_uuid ELSE l.left_uuid END
             FROM vocabulary_identity_links l JOIN ids ON l.left_uuid=ids.uuid OR l.right_uuid=ids.uuid
         ) SELECT EXISTS(SELECT 1 FROM vocabulary_membership_dots m WHERE m.removed=0
           AND m.dictionary_uuid IN (SELECT uuid FROM ids)
           AND (m.context_uuid=?1 OR m.context_uuid=(SELECT uuid FROM contexts WHERE id=?4)
             OR m.context_uuid IN (SELECT source_uuid FROM backup_context_aliases WHERE local_uuid=(SELECT uuid FROM contexts WHERE id=?4))))",
        params![row.context_uuid,row.dictionary_uuid,dictionary_id,context_id], |r| r.get(0),
    )?;
    if active {
        conn.execute("INSERT OR IGNORE INTO dictionary_contexts(context_id,dictionary_id) VALUES (?1,?2)", params![context_id,dictionary_id])?;
    } else {
        conn.execute("DELETE FROM dictionary_contexts WHERE context_id=?1 AND dictionary_id=?2", params![context_id,dictionary_id])?;
    }
    Ok(true)
}

fn refresh_vocabulary_memberships(conn: &Connection) -> Result<()> {
    let rows = conn.prepare("SELECT DISTINCT context_uuid,dictionary_uuid,dictionary_term FROM vocabulary_membership_dots")?
        .query_map([], |r| Ok(VocabularyMembershipDot { context_uuid:r.get(0)?, dictionary_uuid:r.get(1)?, dictionary_term:r.get(2)?, removed:false, legacy:false }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for row in rows { materialize_vocabulary_membership(conn, &row)?; }
    Ok(())
}

fn apply_dictionary_correction_op(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    if op.is_delete() {
        if let Some(stamp) = latest_stamp(conn, "dictionary_corrections", &op.row_uuid)? {
            if !op.newer_than(&stamp) {
                return Ok(Applied::Skipped);
            }
        }
        let context_id: Option<i64> = conn
            .query_row(
                "SELECT context_id FROM dictionary_corrections WHERE uuid = ?1",
                params![op.row_uuid],
                |r| r.get(0),
            )
            .optional()?;
        let deleted = conn.execute(
            "DELETE FROM dictionary_corrections WHERE uuid = ?1",
            params![op.row_uuid],
        )?;
        log_applied(conn, op)?;
        if deleted > 0 {
            if let Some(context_id) = context_id {
                log_context_upserts(conn, &[context_id])?;
            }
        }
        return Ok(Applied::Yes);
    }

    if let Some(stamp) = latest_stamp(conn, "dictionary_corrections", &op.row_uuid)? {
        if !op.newer_than(&stamp) {
            let row: DictionaryCorrectionRow = op_payload(op, "dictionary correction", "dictionary correction")?;
            if latest_is_delete(conn, "dictionary", &row.dictionary_uuid)? && !has_seen_sync_op(conn, op)? {
                archive_vocabulary_review_payload(conn, "correction", &row.dictionary_uuid, op)?;
                conn.execute("INSERT OR IGNORE INTO vocabulary_membership_reviews(context_uuid,dictionary_uuid,dictionary_term,reason) VALUES (?1,?2,?3,'offline_deletion')", params![row.context_uuid,row.dictionary_uuid,row.dictionary_term])?;
            }
            return Ok(Applied::Skipped);
        }
    }
    let row: DictionaryCorrectionRow =
        op_payload(op, "dictionary correction", "dictionary correction")?;

    let Some(context_id) = conn
        .query_row(
            "SELECT id FROM contexts WHERE uuid = ?1
               OR (is_everywhere = 1 AND EXISTS(SELECT 1 FROM sync_everywhere_aliases WHERE uuid = ?1))
             ORDER BY (uuid = ?1) DESC LIMIT 1",
            params![row.context_uuid],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    else {
        if latest_is_delete(conn, "contexts", &row.context_uuid)? {
            log_anti_entropy_delete(conn, "dictionary_corrections", &op.row_uuid)?;
            return Ok(Applied::Skipped);
        }
        return Ok(Applied::Deferred);
    };
    // A newer correction can belong to a restored term whose UUID lost a
    // natural-key conflict to a peer's recreation. Older corrections must
    // still be discarded so a delayed operation cannot undo a deletion.
    let dictionary_is_deleted = latest_is_delete(conn, "dictionary", &row.dictionary_uuid)?;
    let restored_parent_conflicted = dictionary_is_deleted && conn.query_row(
        "SELECT COALESCE((SELECT MAX(seq) FROM sync_log WHERE table_name=?1 AND row_uuid=?2),0) > COALESCE((SELECT MAX(seq) FROM sync_log WHERE table_name='dictionary' AND row_uuid=?2),0)",
        params![NATURAL_KEY_TOMBSTONE_TABLE, row.dictionary_uuid], |r| r.get::<_, bool>(0),
    )?;
    let newer_than_delete = latest_stamp(conn, "dictionary", &row.dictionary_uuid)?.is_some_and(|stamp| op.newer_than(&stamp));
    if dictionary_is_deleted && !(restored_parent_conflicted && newer_than_delete) {
        archive_vocabulary_review_payload(conn, "correction", &row.dictionary_uuid, op)?;
        conn.execute("INSERT OR IGNORE INTO vocabulary_membership_reviews(context_uuid,dictionary_uuid,dictionary_term,reason) VALUES (?1,?2,?3,'offline_deletion')", params![row.context_uuid,row.dictionary_uuid,row.dictionary_term])?;
        return Ok(Applied::Skipped);
    }
    let Some(dictionary_id) = resolve_correction_dictionary_id(conn, &row)? else {
        if dictionary_is_deleted {
            log_anti_entropy_delete(conn, "dictionary_corrections", &op.row_uuid)?;
            return Ok(Applied::Skipped);
        }
        return Ok(Applied::Deferred);
    };

    let membership_removed: bool = conn.query_row(
        "WITH RECURSIVE ids(uuid) AS (
            SELECT ?1 UNION SELECT uuid FROM dictionary WHERE id=?2
            UNION SELECT CASE WHEN l.left_uuid=ids.uuid THEN l.right_uuid ELSE l.left_uuid END
              FROM vocabulary_identity_links l JOIN ids ON l.left_uuid=ids.uuid OR l.right_uuid=ids.uuid
         ) SELECT NOT EXISTS(SELECT 1 FROM dictionary_contexts WHERE context_id=?3 AND dictionary_id=?2)
           AND EXISTS(SELECT 1 FROM vocabulary_membership_dots m WHERE m.dictionary_uuid IN (SELECT uuid FROM ids)
             AND (m.context_uuid=?4 OR m.context_uuid=(SELECT uuid FROM contexts WHERE id=?3)
               OR m.context_uuid IN (SELECT source_uuid FROM backup_context_aliases WHERE local_uuid=(SELECT uuid FROM contexts WHERE id=?3))))",
        params![row.dictionary_uuid,dictionary_id,context_id,row.context_uuid], |r| r.get(0),
    )?;
    if membership_removed {
        archive_vocabulary_review_payload(conn, "correction", &row.dictionary_uuid, op)?;
        conn.execute("INSERT OR IGNORE INTO vocabulary_membership_reviews(context_uuid,dictionary_uuid,dictionary_term,reason) VALUES (?1,?2,?3,'offline_deletion')", params![row.context_uuid,row.dictionary_uuid,row.dictionary_term])?;
        return Ok(Applied::Skipped);
    }

    let existing_by_uuid = correction_uuid_exists(conn, &op.row_uuid)?;
    if let Some((
        existing_id,
        _existing_context_id,
        _existing_dictionary_id,
        _existing_mistake,
        existing_auto,
    )) = existing_by_uuid.as_ref()
    {
        if !*existing_auto && row.auto_learned {
            append_self_log(conn, "dictionary_corrections", &op.row_uuid, "upsert")?;
            return Ok(Applied::Skipped);
        }
        if let Some(conflict) =
            correction_target_for_natural_key(conn, context_id, &row.mistake, Some(*existing_id))?
        {
            if conflict.2 == dictionary_id {
            let conflict_stamp = latest_stamp(
                conn,
                "dictionary_corrections",
                conflict.1.as_deref().unwrap_or_default(),
            )?
            .unwrap_or((0, String::new(), 0));
            if !remote_correction_wins(row.auto_learned, conflict.3, op.stamp(), conflict_stamp) {
                log_anti_entropy_delete(conn, "dictionary_corrections", &op.row_uuid)?;
                return Ok(Applied::Skipped);
            }
            delete_local_correction_for_remote_winner(conn, conflict.0, conflict.1.as_deref())?;
            }
        }
        conn.execute(
            "UPDATE dictionary_corrections
                SET context_id = ?2, dictionary_id = ?3, mistake = ?4,
                    auto_learned = ?5, correction_count = ?6,
                    confidence_tier = ?7, last_seen_at = ?8, created_at = ?9
              WHERE id = ?1",
            params![
                existing_id,
                context_id,
                dictionary_id,
                row.mistake,
                row.auto_learned as i64,
                row.correction_count,
                row.confidence_tier,
                row.last_seen_at,
                row.created_at,
            ],
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO dictionary_contexts (context_id, dictionary_id)
             VALUES (?1, ?2)",
            params![context_id, dictionary_id],
        )?;
        conn.execute(
            "UPDATE dictionary SET mistake = NULL WHERE id = ?1",
            params![dictionary_id],
        )?;
        log_applied(conn, op)?;
        log_context_upserts(conn, &[context_id])?;
        return Ok(Applied::Yes);
    }

    if let Some(conflict) = correction_target_for_natural_key(conn, context_id, &row.mistake, None)?
    {
        if conflict.2 == dictionary_id {
        let conflict_stamp = conflict
            .1
            .as_deref()
            .map(|uuid| latest_stamp(conn, "dictionary_corrections", uuid))
            .transpose()?
            .flatten()
            .unwrap_or((0, String::new(), 0));
        if !remote_correction_wins(row.auto_learned, conflict.3, op.stamp(), conflict_stamp) {
            log_anti_entropy_delete(conn, "dictionary_corrections", &op.row_uuid)?;
            return Ok(Applied::Skipped);
        }
        delete_local_correction_for_remote_winner(conn, conflict.0, conflict.1.as_deref())?;
        }
    }

    conn.execute(
        "INSERT OR IGNORE INTO dictionary_contexts (context_id, dictionary_id)
         VALUES (?1, ?2)",
        params![context_id, dictionary_id],
    )?;
    conn.execute(
        "UPDATE dictionary SET mistake = NULL WHERE id = ?1",
        params![dictionary_id],
    )?;
    conn.execute(
        "INSERT INTO dictionary_corrections
           (uuid, context_id, dictionary_id, mistake, auto_learned,
            correction_count, confidence_tier, last_seen_at, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            op.row_uuid,
            context_id,
            dictionary_id,
            row.mistake,
            row.auto_learned as i64,
            row.correction_count,
            row.confidence_tier,
            row.last_seen_at,
            row.created_at,
        ],
    )?;
    log_applied(conn, op)?;
    log_context_upserts(conn, &[context_id])?;
    Ok(Applied::Yes)
}

fn apply_sub_app_op(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    if op.is_delete() {
        return apply_simple_delete(conn, op, "context_sub_apps", "context_sub_apps");
    }
    if let Some(stamp) = latest_stamp(conn, "context_sub_apps", &op.row_uuid)? {
        if !op.newer_than(&stamp) {
            return Ok(Applied::Skipped);
        }
    }
    let row: SubAppRow = op_payload(op, "sub-app", "sub-app")?;
    let mode = db::TitleMatchMode::parse(&row.match_mode)?;
    let executable = row.executable.trim().to_lowercase();
    let pattern = row.title_pattern.trim();
    if executable.is_empty() || pattern.is_empty() || row.label.trim().is_empty() {
        anyhow::bail!("sub-app payload is missing its app, rule, or name");
    }
    let context_id: Option<i64> = match row.context_uuid.as_deref() {
        Some(uuid) => conn
            .query_row(
                "SELECT id FROM contexts WHERE uuid = ?1 AND is_everywhere = 0",
                params![uuid],
                |r| r.get(0),
            )
            .optional()?,
        None => None,
    };
    conn.execute(
        "DELETE FROM context_sub_apps
          WHERE executable = ?1 AND title_pattern = ?2 AND match_mode = ?3 AND uuid <> ?4",
        params![executable, pattern, mode.as_str(), op.row_uuid],
    )?;
    conn.execute(
        "INSERT INTO context_sub_apps
           (uuid, context_id, executable, app_name, label, icon, title_pattern, match_mode, platform, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
         ON CONFLICT(uuid) DO UPDATE SET context_id = excluded.context_id,
             executable = excluded.executable, app_name = excluded.app_name,
             label = excluded.label, icon = excluded.icon,
             title_pattern = excluded.title_pattern, match_mode = excluded.match_mode,
             platform = excluded.platform, updated_at = datetime('now')",
        params![
            op.row_uuid,
            context_id,
            executable,
            row.app_name,
            row.label.trim(),
            row.icon,
            pattern,
            mode.as_str(),
            row.platform,
            row.created_at,
        ],
    )?;
    log_applied(conn, op)?;
    Ok(Applied::Yes)
}

fn apply_snippet_op(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    if op.is_delete() {
        let result = apply_simple_delete(conn, op, "snippets", "snippets");
        if matches!(result, Ok(Applied::Yes)) {
            db::invalidate_snippet_cache();
        }
        return result;
    }
    if let Some(stamp) = latest_stamp(conn, "snippets", &op.row_uuid)? {
        if !op.newer_than(&stamp) {
            return Ok(Applied::Skipped);
        }
    }
    let row: SnippetRow = op_payload(op, "snippet", "snippet")?;

    let insert = |conn: &Connection| -> rusqlite::Result<usize> {
        conn.execute(
            "INSERT INTO snippets (uuid, trigger, expansion, instructions, use_count, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(uuid) DO UPDATE SET
               trigger = excluded.trigger, expansion = excluded.expansion,
               instructions = excluded.instructions, use_count = excluded.use_count",
            params![
                op.row_uuid,
                row.trigger,
                row.expansion,
                row.instructions,
                row.use_count,
                row.created_at
            ],
        )
    };
    let result = apply_with_natural_key_resolution(conn, op, "snippets", insert, &|conn| {
        conflicting_uuid(conn, "snippets", "trigger", &row.trigger, &op.row_uuid)
    });
    if matches!(result, Ok(Applied::Yes)) {
        db::invalidate_snippet_cache();
    }
    result
}

fn apply_with_natural_key_resolution(
    conn: &Connection,
    op: &SyncOp,
    table: &str,
    insert: impl Fn(&Connection) -> rusqlite::Result<usize>,
    find_conflict: &dyn Fn(&Connection) -> Result<Option<String>>,
) -> Result<Applied> {
    match insert(conn) {
        Ok(_) => {
            log_applied(conn, op)?;
            Ok(Applied::Yes)
        }
        Err(rusqlite::Error::SqliteFailure(err, _))
            if err.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            let Some(conflict_uuid) = find_conflict(conn)? else {
                return Err(anyhow!(
                    "sync: {table} constraint failed but no conflicting row found for {}",
                    op.row_uuid
                ));
            };
            let conflict_stamp =
                latest_stamp(conn, table, &conflict_uuid)?.unwrap_or((0, String::new(), 0));
            if op.newer_than(&conflict_stamp) {
                if table == "dictionary" {
                    let dictionary_children = capture_dictionary_children(conn, &conflict_uuid)?;
                    return with_sync_savepoint(conn, |conn| {
                        if link_vocabulary_identities(conn, &conflict_uuid, &op.row_uuid)? {
                            let (left, right) = if conflict_uuid < op.row_uuid { (&conflict_uuid, &op.row_uuid) } else { (&op.row_uuid, &conflict_uuid) };
                            append_self_log(conn, "vocabulary_identity_links", &format!("{left}:{right}"), "upsert")?;
                        }
                        log_contexts_referencing_dictionary(conn, &conflict_uuid)?;
                        conn.execute(
                            "DELETE FROM dictionary WHERE uuid = ?1",
                            params![conflict_uuid],
                        )?;
                        insert(conn).context("sync: retry insert failed")?;
                        let winner_id: i64 = conn.query_row(
                            "SELECT id FROM dictionary WHERE uuid = ?1",
                            params![op.row_uuid],
                            |r| r.get(0),
                        )?;
                        restore_dictionary_children(conn, &dictionary_children, winner_id)?;
                        log_natural_key_delete(conn, &conflict_uuid)?;
                        log_applied(conn, op)?;
                        Ok(Applied::Yes)
                    });
                }

                if table == "snippets" {
                    log_contexts_referencing_snippet(conn, &conflict_uuid)?;
                }
                conn.execute(
                    &format!("DELETE FROM {table} WHERE uuid = ?1"),
                    params![conflict_uuid],
                )?;
                insert(conn).context("sync: retry insert failed")?;
                log_applied(conn, op)?;
                Ok(Applied::Yes)
            } else {
                if table == "dictionary" {
                    if link_vocabulary_identities(conn, &conflict_uuid, &op.row_uuid)? {
                        let (left, right) = if conflict_uuid < op.row_uuid { (&conflict_uuid, &op.row_uuid) } else { (&op.row_uuid, &conflict_uuid) };
                        append_self_log(conn, "vocabulary_identity_links", &format!("{left}:{right}"), "upsert")?;
                    }
                    log_natural_key_delete(conn, &op.row_uuid)?;
                } else {
                    log_anti_entropy_delete(conn, table, &op.row_uuid)?;
                }
                Ok(Applied::Skipped)
            }
        }
        Err(err) => Err(anyhow::Error::from(err).context(format!("sync: {table} upsert failed"))),
    }
}

fn conflicting_uuid(
    conn: &Connection,
    table: &str,
    column: &str,
    value: &str,
    exclude_uuid: &str,
) -> Result<Option<String>> {
    let collate = if table == "contexts" {
        "COLLATE NOCASE"
    } else {
        ""
    };
    let context_scope = if table == "contexts" {
        " AND is_everywhere = 0"
    } else {
        ""
    };
    let uuid: Option<String> = conn
        .query_row(
            &format!(
                "SELECT uuid FROM {table} WHERE {column} = ?1 {collate}{context_scope} AND uuid != ?2 LIMIT 1"
            ),
            params![value, exclude_uuid],
            |r| r.get(0),
        )
        .optional()?;
    Ok(uuid)
}

fn apply_simple_delete(
    conn: &Connection,
    op: &SyncOp,
    table: &str,
    log_table: &str,
) -> Result<Applied> {
    if table == "dictionary" {
        let observed: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM vocabulary_dictionary_restore_basis b JOIN dictionary d ON d.uuid=b.dictionary_uuid WHERE b.dictionary_uuid=?1 AND b.delete_origin=?2 AND b.delete_seq=?3)", params![op.row_uuid,op.origin,op.origin_seq], |r| r.get(0))?;
        if observed { return Ok(Applied::Skipped); }
    }
    if let Some(stamp) = latest_stamp(conn, log_table, &op.row_uuid)? {
        if !op.newer_than(&stamp) {
            return Ok(Applied::Skipped);
        }
    }
    if table == "dictionary" {
        // A pre-upgrade row has no causal evidence proving that this delete
        // observed its local edits. Preserve the complete local values before
        // the cascading delete so the user can review that ambiguity.
        let legacy: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM vocabulary_correction_versions WHERE dictionary_uuid=?1 AND legacy=1 UNION ALL SELECT 1 FROM vocabulary_membership_dots WHERE dictionary_uuid=?1 AND legacy=1)", [&op.row_uuid], |r| r.get(0))?;
        if legacy {
            if let Some(payload) = row_payload(conn, "dictionary", &op.row_uuid)? {
                let mut saved = op.clone();
                saved.payload = Some(payload);
                archive_vocabulary_review_payload(conn, "dictionary", &op.row_uuid, &saved)?;
                let mut stmt = conn.prepare("SELECT dc.uuid FROM dictionary_corrections dc JOIN dictionary d ON d.id=dc.dictionary_id WHERE d.uuid=?1")?;
                let corrections = stmt.query_map([&op.row_uuid], |r| r.get::<_,String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                for uuid in corrections {
                    if let Some(payload) = row_payload(conn, "dictionary_corrections", &uuid)? {
                        saved.row_uuid = uuid;
                        saved.payload = Some(payload);
                        archive_vocabulary_review_payload(conn, "correction", &op.row_uuid, &saved)?;
                    }
                }
                conn.execute("INSERT OR IGNORE INTO vocabulary_membership_reviews(context_uuid,dictionary_uuid,dictionary_term,reason)
                    SELECT c.uuid,d.uuid,d.term,'offline_deletion' FROM dictionary d JOIN dictionary_contexts dc ON dc.dictionary_id=d.id JOIN contexts c ON c.id=dc.context_id WHERE d.uuid=?1", [&op.row_uuid])?;
                conn.execute("INSERT OR IGNORE INTO vocabulary_membership_reviews(context_uuid,dictionary_uuid,dictionary_term,reason)
                    SELECT c.uuid,d.uuid,d.term,'offline_deletion' FROM dictionary d JOIN contexts c ON c.is_everywhere=1 WHERE d.uuid=?1 AND NOT EXISTS(SELECT 1 FROM vocabulary_membership_reviews r WHERE r.dictionary_uuid=d.uuid)", [&op.row_uuid])?;
            }
        }
        log_contexts_referencing_dictionary(conn, &op.row_uuid)?;
    } else if table == "snippets" {
        log_contexts_referencing_snippet(conn, &op.row_uuid)?;
    }
    let deleted = conn.execute(
        &format!("DELETE FROM {table} WHERE uuid = ?1"),
        params![op.row_uuid],
    )?;
    log_applied(conn, op)?;
    if deleted == 0 {
        log::debug!("sync: delete for absent {} row {}", table, op.row_uuid);
    }
    Ok(Applied::Yes)
}

fn apply_dictionary_natural_key_delete(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    if let Some(stamp) = latest_stamp(conn, NATURAL_KEY_TOMBSTONE_TABLE, &op.row_uuid)? {
        if !op.newer_than(&stamp) {
            return Ok(Applied::Skipped);
        }
    }

    let children = capture_dictionary_children(conn, &op.row_uuid)?;
    if !children.context_ids.is_empty() || !children.corrections.is_empty() {
        log_applied(conn, op)?;
        return Ok(Applied::Yes);
    }

    apply_simple_delete(conn, op, "dictionary", NATURAL_KEY_TOMBSTONE_TABLE)
}

fn learn_everywhere_alias(conn: &Connection, uuid: &str) -> Result<bool> {
    let conflicts: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM contexts WHERE uuid=?1 AND is_everywhere=0)", [uuid], |r| r.get(0))?;
    anyhow::ensure!(!conflicts, "Everywhere identity conflicts with a local Context");
    let id = db::ensure_everywhere_context_conn(conn)?;
    let local_uuid: String = conn.query_row("SELECT uuid FROM contexts WHERE id=?1", [id], |r| r.get(0))?;
    let inserted = conn.execute("INSERT OR IGNORE INTO sync_everywhere_aliases(uuid) VALUES (?1)", [uuid])?;
    let pending: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM pending_transcription_contexts WHERE context_uuid=?1)", [uuid], |r| r.get(0))?;
    db::resolve_pending_contexts(conn, uuid, id, &local_uuid)?;
    Ok(inserted > 0 || pending)
}

fn apply_context_op(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    if op.is_delete() {
        return apply_context_delete(conn, op);
    }
    let aggregate: ContextAggregate = op_payload(op, "context", "context")?;
    if aggregate.is_everywhere {
        let everywhere_id = db::ensure_everywhere_context_conn(conn)?;
        let local_uuid: String = conn.query_row("SELECT uuid FROM contexts WHERE id=?1", [everywhere_id], |row| row.get(0))?;
        let known_alias: bool = conn.query_row("SELECT EXISTS(SELECT 1 FROM sync_everywhere_aliases WHERE uuid=?1)", [&op.row_uuid], |row| row.get(0))?;
        let local_payload = context_aggregate(conn, &local_uuid)?.ok_or_else(|| anyhow!("Everywhere Context is missing"))?;
        let local: ContextAggregate = serde_json::from_value(local_payload)?;
        let local_stamp = local.metadata_stamp.unwrap_or(ContextMetadataStamp { ts_ms: 0, origin: String::new() });
        let remote_stamp = aggregate.metadata_stamp.clone().unwrap_or(ContextMetadataStamp { ts_ms: op.ts_ms, origin: op.origin.clone() });
        let metadata_newer = (remote_stamp.ts_ms, remote_stamp.origin.as_str()) > (local_stamp.ts_ms, local_stamp.origin.as_str());
        let pristine_baseline = op.ts_ms == 0 && op.origin.is_empty() && op.origin_seq == 0;
        let alias_stamp = latest_stamp(conn, "contexts", &op.row_uuid)?;
        let local_membership_stamp = latest_stamp(conn, "contexts", &local_uuid)?;
        let membership_newer = !pristine_baseline && if local_uuid != op.row_uuid && !known_alias {
            true
        } else {
            alias_stamp.into_iter().chain(local_membership_stamp).all(|stamp| op.newer_than(&stamp))
        };
        if membership_newer && context_has_missing_members(conn, &aggregate)? {
            return Ok(Applied::Deferred);
        }
        let resolved_alias = learn_everywhere_alias(conn, &op.row_uuid)?;
        if metadata_newer || membership_newer {
            apply_everywhere_aggregate(conn, &aggregate, membership_newer && !resolved_alias, metadata_newer, membership_newer)?;
            if metadata_newer {
                sync_store::set_setting_stamp(conn, &format!("context_metadata:{local_uuid}"), remote_stamp.ts_ms, &remote_stamp.origin)?;
            }
            if membership_newer { log_applied(conn, op)?; }
            if (metadata_newer && !membership_newer) || (local_uuid != op.row_uuid && !resolved_alias) {
                let local_membership = latest_stamp(conn, "contexts", &local_uuid)?
                    .unwrap_or((0, String::new(), 0));
                let incoming_membership = (op.ts_ms, op.origin.clone(), op.origin_seq);
                let (ts_ms, origin, origin_seq) = if membership_newer { local_membership.max(incoming_membership) } else { local_membership };
                let relay = SyncOp { table: "contexts".into(), row_uuid: local_uuid.clone(),
                    op: "upsert".into(), ts_ms, origin: origin.clone(), origin_seq, payload: None };
                sync_store::append_op(conn, &relay, ts_ms, &origin, origin_seq)?;
            }
        }
        if resolved_alias && !pristine_baseline { log_context_upserts(conn, &[everywhere_id])?; }
        return Ok(if resolved_alias || metadata_newer || membership_newer { Applied::Yes } else { Applied::Skipped });
    }
    if let Some(stamp) = latest_stamp(conn, "contexts", &op.row_uuid)? {
        if !op.newer_than(&stamp) {
            let resolved_alias = if aggregate.is_everywhere { learn_everywhere_alias(conn, &op.row_uuid)? } else { false };
            return Ok(if resolved_alias { Applied::Yes } else { Applied::Skipped });
        }
    }
    if context_has_missing_members(conn, &aggregate)? {
        return Ok(Applied::Deferred);
    }

    let alias: Option<(i64, String, Option<String>)> = conn.query_row("SELECT c.id,c.uuid,a.source_name FROM backup_context_aliases a JOIN contexts c ON c.uuid=a.local_uuid WHERE a.source_uuid=?1 AND NOT EXISTS(SELECT 1 FROM contexts WHERE uuid=?1)", [&op.row_uuid], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?;
    if let Some((id, target, original_name)) = alias {
        if original_name.as_deref().is_none_or(|name| name.eq_ignore_ascii_case(aggregate.name.trim())) {
            db::resolve_pending_contexts(conn, &op.row_uuid, id, &target)?;
            log_anti_entropy_delete(conn, "contexts", &op.row_uuid)?;
            return Ok(Applied::Yes);
        }
        conn.execute("DELETE FROM backup_context_aliases WHERE source_uuid=?1", [&op.row_uuid])?;
    }

    let formatting_override = aggregate
        .contextual_formatting_override
        .or_else(|| aggregate.contextual_formatting_disabled.then_some(true));
    let insert = |conn: &Connection| -> rusqlite::Result<usize> {
        conn.execute(
            "INSERT INTO contexts (uuid, name, is_everywhere, icon, tone, cleanup_intensity, color,
                                   custom_instructions, contextual_formatting_disabled, contextual_formatting_override, pinned_at,
                                   created_at, updated_at, paste_in_chunks, t3_skill_mentions_disabled, send_phrase_override)
             VALUES (?1, ?2, 0, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, COALESCE(?14, 0), ?16)
             ON CONFLICT(uuid) DO UPDATE SET
               name = excluded.name, icon = excluded.icon, tone = excluded.tone,
               cleanup_intensity = excluded.cleanup_intensity, color = excluded.color,
               custom_instructions = excluded.custom_instructions,
               contextual_formatting_disabled = excluded.contextual_formatting_disabled,
               contextual_formatting_override = excluded.contextual_formatting_override,
               pinned_at = excluded.pinned_at, updated_at = excluded.updated_at,
               paste_in_chunks = excluded.paste_in_chunks,
               t3_skill_mentions_disabled = COALESCE(?14, contexts.t3_skill_mentions_disabled),
               send_phrase_override = CASE WHEN ?15 THEN ?16 ELSE contexts.send_phrase_override END",
            params![
                op.row_uuid,
                aggregate.name,
                aggregate.icon,
                aggregate.tone,
                aggregate.cleanup_intensity,
                aggregate.color,
                aggregate.custom_instructions,
                (formatting_override == Some(true)) as i64,
                formatting_override.map(i64::from),
                aggregate.pinned_at,
                aggregate.created_at,
                aggregate.updated_at,
                aggregate.paste_in_chunks,
                aggregate.t3_skill_mentions_disabled,
                aggregate.send_phrase_override.is_some(),
                aggregate.send_phrase_override.flatten()
            ],
        )
    };
    match insert(conn) {
        Ok(_) => {}
        Err(rusqlite::Error::SqliteFailure(err, _))
            if err.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            let Some(conflict_uuid) =
                conflicting_uuid(conn, "contexts", "name", &aggregate.name, &op.row_uuid)?
            else {
                return Err(anyhow!(
                    "sync: context name conflict without conflicting row ({})",
                    aggregate.name
                ));
            };
            let conflict_stamp =
                latest_stamp(conn, "contexts", &conflict_uuid)?.unwrap_or((0, String::new(), 0));
            let alias: Option<(i64, String)> = conn.query_row("SELECT c.id,c.uuid FROM backup_context_aliases a JOIN contexts c ON c.uuid=a.local_uuid WHERE a.source_uuid=?1 AND c.uuid=?2 AND NOT EXISTS(SELECT 1 FROM contexts WHERE uuid=?1)", params![op.row_uuid,conflict_uuid], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
            if let Some((id, uuid)) = alias {
                db::resolve_pending_contexts(conn, &op.row_uuid, id, &uuid)?;
                log_anti_entropy_delete(conn, "contexts", &op.row_uuid)?;
                return Ok(Applied::Yes);
            } else if op.newer_than(&conflict_stamp) {
                delete_context_by_uuid(conn, &conflict_uuid)?;
                insert(conn).context("sync: context retry insert failed")?;
            } else {
                delete_context_by_uuid(conn, &op.row_uuid)?;
                log_anti_entropy_delete(conn, "contexts", &op.row_uuid)?;
                return Ok(Applied::Yes);
            }
        }
        Err(err) => return Err(anyhow::Error::from(err).context("sync: context upsert failed")),
    }

    let context_id: i64 = conn.query_row(
        "SELECT id FROM contexts WHERE uuid = ?1",
        params![op.row_uuid],
        |r| r.get(0),
    )?;
    let pending: Vec<String> = {
        let mut stmt = conn.prepare("SELECT transcription_uuid FROM pending_transcription_contexts WHERE context_uuid = ?1")?;
        let rows = stmt.query_map([&op.row_uuid], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for uuid in pending {
        db::resolve_pending_context(conn, &uuid, context_id, &op.row_uuid)?;
    }
    reconcile_context_children(conn, context_id, &aggregate)?;
    log_applied(conn, op)?;
    Ok(Applied::Yes)
}

fn apply_everywhere_aggregate(conn: &Connection, aggregate: &ContextAggregate, prune: bool, apply_metadata: bool, apply_members: bool) -> Result<()> {
    let everywhere_id = db::ensure_everywhere_context_conn(conn)?;
    let formatting_override = aggregate
        .contextual_formatting_override
        .or_else(|| aggregate.contextual_formatting_disabled.then_some(true));
    // A rename can still collide with a user context's name; keep the local
    // name on collision rather than deleting a user context over it.
    if apply_metadata {
    let rename = conn.execute(
        "UPDATE contexts SET name = ?1, updated_at = ?2 WHERE id = ?3",
        params![aggregate.name, aggregate.updated_at, everywhere_id],
    );
    if let Err(err) = rename {
        log::warn!("sync: skipping Everywhere rename: {err}");
    }
    conn.execute(
        "UPDATE contexts SET icon = ?1, tone = ?2, cleanup_intensity = ?3, color = ?4,
                custom_instructions = ?5, contextual_formatting_disabled = ?6, contextual_formatting_override = ?7, pinned_at = ?8, paste_in_chunks = ?10, t3_skill_mentions_disabled = COALESCE(?11, t3_skill_mentions_disabled),
                send_phrase_override = CASE WHEN ?12 THEN ?13 ELSE send_phrase_override END
         WHERE id = ?9",
        params![
            aggregate.icon,
            aggregate.tone,
            aggregate.cleanup_intensity,
            aggregate.color,
            aggregate.custom_instructions,
            (formatting_override == Some(true)) as i64,
            formatting_override.map(i64::from),
            aggregate.pinned_at,
            everywhere_id,
            aggregate.paste_in_chunks,
            aggregate.t3_skill_mentions_disabled,
            aggregate.send_phrase_override.is_some(),
            aggregate.send_phrase_override.flatten()
        ],
    )?;
    }
    if apply_members { reconcile_context_members(conn, everywhere_id, aggregate, prune)?; }
    Ok(())
}

fn delete_context_by_uuid(conn: &Connection, uuid: &str) -> Result<()> {
    let Some(context_id) = conn
        .query_row(
            "SELECT id FROM contexts WHERE uuid = ?1",
            params![uuid],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    else {
        let alias: Option<(i64, String)> = conn.query_row("SELECT c.id,c.uuid FROM backup_context_aliases a JOIN contexts c ON c.uuid=a.local_uuid WHERE a.source_uuid=?1", [uuid], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
        if let Some((id, target)) = alias {
            db::resolve_pending_contexts(conn, uuid, id, &target)?;
            return Ok(());
        }
        let everywhere_id = db::ensure_everywhere_context_conn(conn)?;
        let everywhere_uuid: String = conn.query_row("SELECT uuid FROM contexts WHERE id=?1", [everywhere_id], |r| r.get(0))?;
        db::resolve_pending_contexts(conn, uuid, everywhere_id, &everywhere_uuid)?;
        return Ok(());
    };
    let is_everywhere: bool = conn.query_row(
        "SELECT is_everywhere != 0 FROM contexts WHERE id = ?1",
        params![context_id],
        |r| r.get(0),
    )?;
    if is_everywhere {
        return Ok(());
    }
    let everywhere_id = db::ensure_everywhere_context_conn(conn)?;
    let correction_uuids: Vec<String> = conn
        .prepare(
            "SELECT uuid FROM dictionary_corrections
              WHERE context_id = ?1 AND uuid IS NOT NULL ORDER BY id",
        )?
        .query_map(params![context_id], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    db::delete_context_conn(conn, context_id)?;
    for correction_uuid in correction_uuids {
        let still_exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM dictionary_corrections WHERE uuid = ?1)",
            params![correction_uuid],
            |r| r.get(0),
        )?;
        if still_exists {
            append_self_log(conn, "dictionary_corrections", &correction_uuid, "upsert")?;
        } else {
            log_anti_entropy_delete(conn, "dictionary_corrections", &correction_uuid)?;
        }
    }
    log_context_upserts(conn, &[everywhere_id])?;
    Ok(())
}

fn apply_context_delete(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    if let Some(stamp) = latest_stamp(conn, "contexts", &op.row_uuid)? {
        if !op.newer_than(&stamp) {
            return Ok(Applied::Skipped);
        }
    }
    delete_context_by_uuid(conn, &op.row_uuid)?;
    log_applied(conn, op)?;
    Ok(Applied::Yes)
}

fn reconcile_context_children(
    conn: &Connection,
    context_id: i64,
    aggregate: &ContextAggregate,
) -> Result<()> {
    let has_unresolved_targets = aggregate
        .targets
        .iter()
        .any(|entry| entry.executable().starts_with(UNRESOLVED_APP_PREFIX));
    let my_platform = db::current_platform_tag();
    let sticky_executables: std::collections::HashSet<String> = conn
        .prepare(
            "SELECT executable FROM context_targets
               WHERE context_id = ?1
                 AND (platform = ?2 OR (?2 IS NULL AND platform IS NULL))
                 AND executable NOT LIKE '?::%' AND ?3",
        )?
        .query_map(
            params![context_id, my_platform, has_unresolved_targets],
            |r| r.get::<_, String>(0),
        )?
        .collect::<rusqlite::Result<_>>()?;
    for entry in &aggregate.targets {
        let normalized = entry.executable().trim().to_lowercase();
        if normalized.is_empty() || sticky_executables.contains(&normalized) {
            continue;
        }
        conn.execute(
            "INSERT INTO context_targets (context_id, executable, app_name, developer, platform)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(executable) DO UPDATE SET context_id = excluded.context_id,
                 app_name = excluded.app_name, developer = excluded.developer,
                 platform = excluded.platform",
            params![
                context_id,
                normalized,
                entry.app_name(),
                entry.developer(),
                entry.platform()
            ],
        )?;
    }
    let target_executables: Vec<String> = aggregate
        .targets
        .iter()
        .map(|entry| entry.executable().to_string())
        .chain(sticky_executables.iter().cloned())
        .collect();
    remove_missing(
        conn,
        "context_targets",
        "executable",
        context_id,
        &target_executables,
    )?;
    let normalized_websites = aggregate
        .websites
        .iter()
        .map(|domain| normalize_domain(domain))
        .collect::<Vec<_>>();
    for normalized in &normalized_websites {
        if normalized.is_empty() {
            continue;
        }
        conn.execute(
            "INSERT INTO context_website_targets (context_id, domain) VALUES (?1, ?2)
             ON CONFLICT(domain) DO UPDATE SET context_id = excluded.context_id",
            params![context_id, normalized],
        )?;
    }
    remove_missing(
        conn,
        "context_website_targets",
        "domain",
        context_id,
        &normalized_websites,
    )?;
    reconcile_context_members(conn, context_id, aggregate, true)?;
    Ok(())
}

fn context_has_missing_members(conn: &Connection, aggregate: &ContextAggregate) -> Result<bool> {
    for (uuid, term) in context_dictionary_references(aggregate) {
        let exists: bool = conn
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM dictionary WHERE uuid = ?1 OR (?2 <> '' AND term = ?2))",
            )?
            .query_row(params![uuid, term.trim()], |r| r.get(0))?;
        if !exists
            && !latest_is_delete(conn, "dictionary", uuid)?
            && !latest_is_delete(conn, NATURAL_KEY_TOMBSTONE_TABLE, uuid)?
        {
            return Ok(true);
        }
    }
    for uuid in &aggregate.snippet_uuids {
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM snippets WHERE uuid = ?1)",
            params![uuid],
            |r| r.get(0),
        )?;
        if !exists && !latest_is_delete(conn, "snippets", uuid)? {
            return Ok(true);
        }
    }
    Ok(false)
}

fn context_dictionary_references(
    aggregate: &ContextAggregate,
) -> impl Iterator<Item = (&str, &str)> {
    let legacy_uuids = if aggregate.dictionary_entries.is_empty() {
        aggregate.dictionary_uuids.as_slice()
    } else {
        &[]
    };
    aggregate
        .dictionary_entries
        .iter()
        .map(|entry| (entry.uuid.as_str(), entry.term.as_str()))
        .chain(legacy_uuids.iter().map(|uuid| (uuid.as_str(), "")))
}

fn reconcile_context_members(
    conn: &Connection,
    context_id: i64,
    aggregate: &ContextAggregate,
    prune: bool,
) -> Result<()> {
    if !aggregate.vocabulary_membership_dots {
    let entry_count = if aggregate.dictionary_entries.is_empty() {
        aggregate.dictionary_uuids.len()
    } else {
        aggregate.dictionary_entries.len()
    };
    let mut resolved_dictionary: Vec<i64> = Vec::with_capacity(entry_count);
    let mut unresolved_dictionary = false;
    {
        let mut stmt = conn.prepare_cached("SELECT id FROM dictionary WHERE uuid = ?1")?;
        for (uuid, term) in context_dictionary_references(aggregate) {
            let by_uuid = stmt
                .query_row(params![uuid], |r| r.get::<_, i64>(0))
                .optional()?;
            let by_term = if by_uuid.is_none() && !term.trim().is_empty() {
                conn.prepare_cached("SELECT id FROM dictionary WHERE term = ?1")?
                    .query_row(params![term.trim()], |r| r.get::<_, i64>(0))
                    .optional()?
            } else {
                None
            };
            if let Some(id) = by_uuid.or(by_term) {
                if !resolved_dictionary.contains(&id) {
                    resolved_dictionary.push(id);
                }
            } else {
                unresolved_dictionary = true;
            }
        }
    }
    for dictionary_id in &resolved_dictionary {
        conn.execute(
            "INSERT OR IGNORE INTO dictionary_contexts (context_id, dictionary_id) VALUES (?1, ?2)",
            params![context_id, dictionary_id],
        )?;
    }
    if prune && !unresolved_dictionary {
        let correction_uuids =
            correction_uuids_for_pruned_dictionary_members(conn, context_id, &resolved_dictionary)?;
        delete_members_not_in(
            conn,
            "dictionary_contexts",
            "dictionary_id",
            context_id,
            &resolved_dictionary,
        )?;
        for correction_uuid in correction_uuids {
            append_self_log(conn, "dictionary_corrections", &correction_uuid, "delete")?;
        }
    }
    }

    let mut resolved_snippets: Vec<i64> = Vec::with_capacity(aggregate.snippet_uuids.len());
    {
        let mut stmt = conn.prepare("SELECT id FROM snippets WHERE uuid = ?1")?;
        for uuid in &aggregate.snippet_uuids {
            if let Some(id) = stmt
                .query_row(params![uuid], |r| r.get::<_, i64>(0))
                .optional()?
            {
                resolved_snippets.push(id);
            }
        }
    }
    for snippet_id in &resolved_snippets {
        conn.execute(
            "INSERT OR IGNORE INTO snippet_contexts (context_id, snippet_id) VALUES (?1, ?2)",
            params![context_id, snippet_id],
        )?;
    }
    if prune { delete_members_not_in(
        conn,
        "snippet_contexts",
        "snippet_id",
        context_id,
        &resolved_snippets,
    )?; }
    Ok(())
}

fn correction_uuids_for_pruned_dictionary_members(
    conn: &Connection,
    context_id: i64,
    keep_ids: &[i64],
) -> Result<Vec<String>> {
    let keep_json = serde_json::to_string(keep_ids)?;
    conn.prepare(
        "SELECT c.uuid
           FROM dictionary_corrections c
          WHERE c.context_id = ?1
            AND c.uuid IS NOT NULL
            AND c.dictionary_id NOT IN (SELECT value FROM json_each(?2))",
    )?
    .query_map(params![context_id, keep_json], |r| r.get::<_, String>(0))?
    .collect::<rusqlite::Result<Vec<_>>>()
    .map_err(Into::into)
}

fn delete_members_not_in(
    conn: &Connection,
    table: &str,
    column: &str,
    context_id: i64,
    keep_ids: &[i64],
) -> Result<()> {
    let keep_json = serde_json::to_string(keep_ids)?;
    let n = conn.execute(
        &format!(
            "DELETE FROM {table}
             WHERE context_id = ?1
               AND {column} NOT IN (SELECT value FROM json_each(?2))"
        ),
        params![context_id, keep_json],
    )?;
    if n > 0 {
        log::debug!("sync: pruned {n} stale rows from {table} for context {context_id}");
    }
    Ok(())
}

fn remove_missing(
    conn: &Connection,
    table: &str,
    column: &str,
    context_id: i64,
    keep_values: &[String],
) -> Result<()> {
    let keep_json = serde_json::to_string(
        &keep_values
            .iter()
            .map(|s| s.trim().to_lowercase())
            .collect::<Vec<_>>(),
    )?;
    let n = conn.execute(
        &format!(
            "DELETE FROM {table}
             WHERE context_id = ?1
               AND {column} NOT IN (SELECT value FROM json_each(?2))"
        ),
        params![context_id, keep_json],
    )?;
    if n > 0 {
        log::debug!("sync: pruned {n} stale rows from {table} for context {context_id}");
    }
    Ok(())
}

fn normalize_domain(domain: &str) -> String {
    let trimmed = domain.trim().to_lowercase();
    trimmed
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .trim_start_matches("www.")
        .split('/')
        .next()
        .unwrap_or("")
        .to_string()
}

fn awaiting_pending_context(conn: &Connection, parent: &str, context: Option<&str>) -> Result<bool> {
    let Some(context) = context else { return Ok(false); };
    Ok(conn.query_row_cached("SELECT (NOT EXISTS(SELECT 1 FROM contexts WHERE uuid=?2) OR EXISTS(SELECT 1 FROM contexts WHERE uuid=?2 AND is_everywhere=1)) AND (EXISTS(SELECT 1 FROM pending_transcription_contexts WHERE transcription_uuid=?1 AND context_uuid<>?2) OR EXISTS(SELECT 1 FROM transcriptions t LEFT JOIN contexts c ON c.id=t.context_id WHERE t.uuid=?1 AND c.uuid IS NOT ?2) OR EXISTS(SELECT 1 FROM transcription_receipts WHERE uuid=?1 AND context_uuid IS NOT ?2) OR EXISTS(SELECT 1 FROM call_receipts WHERE transcription_uuid=?1 AND context_uuid IS NOT ?2))", params![parent,context], |r| r.get(0))?)
}

fn apply_deleted_words(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    #[derive(serde::Deserialize)]
    struct Payload { words: i64, #[serde(default = "first_turn")] turn: i64 }
    fn first_turn() -> i64 { 1 }
    if op.is_delete() || uuid::Uuid::parse_str(&op.row_uuid).is_err() { return Ok(Applied::Skipped); }
    let Payload { words, turn } = op_payload(op, "deleted words", "deleted words")?;
    if !word_counts::merge_deleted(conn, &op.row_uuid, word_counts::Deleted { turn, words })? { return Ok(Applied::Skipped); }
    log_applied(conn, op)?;
    Ok(Applied::Yes)
}

/// A dictation that arrives after it was deleted. An older version may not have said how many
/// words it was, and rounds the time of the delete down to a second. A dictation that is newer
/// than its delete was brought back from a backup.
fn apply_deleted_history(conn: &Connection, op: &SyncOp) -> Result<bool> {
    if !latest_is_delete(conn, USER_DELETED_TRANSCRIPTION, &op.row_uuid)? { return Ok(false); }
    let words = op.payload.as_ref().and_then(|payload| payload.get("words")).and_then(|words| words.as_i64());
    let deleted = latest_stamp(conn, USER_DELETED_TRANSCRIPTION, &op.row_uuid)?;
    if let (Some(words), Some(deleted)) = (words, deleted) { if op.ts_ms < deleted.0 + 1000 { word_counts::note_words_of_deleted(conn, &op.row_uuid, words)?; } }
    Ok(true)
}

fn apply_receipt_op(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    if op.is_delete() { return Ok(Applied::Skipped); }
    if op.table == "transcription_receipts" && apply_deleted_history(conn, op)? { return Ok(Applied::Skipped); }
    let payload = op.payload.as_ref().ok_or_else(|| anyhow!("Missing receipt payload"))?;
    anyhow::ensure!(payload.get("uuid").and_then(|v| v.as_str()) == Some(&op.row_uuid), "Receipt identity mismatch");
    let parent = if op.table == "call_receipts" { payload.get("transcription_uuid").and_then(|v| v.as_str()) } else { Some(op.row_uuid.as_str()) };
    if let Some(parent) = parent {
        if let (Some(target), Some(sources)) = (payload.get("context_uuid").and_then(|v| v.as_str()), payload.get("context_sources").and_then(|v| v.as_array())) {
            let pending: Option<String> = conn.query_row_cached("SELECT context_uuid FROM pending_transcription_contexts WHERE transcription_uuid=?1", [parent], |r| r.get(0)).optional()?;
            if let Some(source) = pending.filter(|source| sources.iter().any(|value| value.as_str() == Some(source))) {
                let target_id: Option<i64> = conn.query_row_cached("SELECT id FROM contexts WHERE uuid=?1", [target], |r| r.get(0)).optional()?;
                let matching = if op.table == "transcription_receipts" {
                    conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM transcription_receipts WHERE uuid=?1 AND day=?2 AND hour=?3 AND words=?4 AND spoken_words IS ?5 AND duration_ms=?6 UNION ALL SELECT 1 FROM transcriptions WHERE uuid=?1 AND activity_day=?2 AND activity_hour=?3 AND words=?4 AND spoken_words IS ?5 AND duration_ms=?6)", params![op.row_uuid,payload.get("day").and_then(|v| v.as_str()),payload.get("hour").and_then(|v| v.as_i64()),payload.get("words").and_then(|v| v.as_i64()),payload.get("spoken_words").and_then(|v| v.as_i64()),payload.get("duration_ms").and_then(|v| v.as_i64())], |r| r.get::<_,bool>(0))?
                } else {
                    conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM call_receipts WHERE uuid=?1 AND transcription_uuid=?2 AND day=?3 AND model=?4 AND provider=?5 AND task=?6 AND audio_ms=?7 AND input_chars=?8 AND output_chars=?9 UNION ALL SELECT 1 FROM api_calls a JOIN transcriptions t ON t.id=a.transcription_id WHERE a.uuid=?1 AND t.uuid=?2 AND a.activity_day=?3 AND a.model=?4 AND a.provider=?5 AND a.task=?6 AND a.audio_ms=?7 AND a.input_chars=?8 AND a.output_chars=?9)", params![op.row_uuid,parent,payload.get("day").and_then(|v| v.as_str()),payload.get("model").and_then(|v| v.as_str()),payload.get("provider").and_then(|v| v.as_str()),payload.get("task").and_then(|v| v.as_str()),payload.get("audio_ms").and_then(|v| v.as_i64()),payload.get("input_chars").and_then(|v| v.as_i64()),payload.get("output_chars").and_then(|v| v.as_i64())], |r| r.get::<_,bool>(0))?
                };
                if let (Some(id), true) = (target_id, matching) {
                    db::resolve_pending_context(conn, parent, id, target)?;
                    conn.execute_cached("INSERT OR IGNORE INTO backup_context_event_sources(transcription_uuid,source_uuid,local_uuid) VALUES (?1,?2,?3)", params![parent,source,target])?;
                }
            }
        }
        if awaiting_pending_context(conn, parent, payload.get("context_uuid").and_then(|v| v.as_str()))? { return Ok(Applied::Deferred); }
    }
    if op.table == "transcription_receipts" {
        let exists: bool = conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1 UNION ALL SELECT 1 FROM transcription_receipts WHERE uuid=?1)", [&op.row_uuid], |r| r.get(0))?;
        if !exists && db::has_conflicting_call_context(conn, &op.row_uuid, payload.get("context_uuid").and_then(|v| v.as_str()))? {
            conn.execute_cached("INSERT OR IGNORE INTO sync_rejected_history VALUES (?1)", [&op.row_uuid])?;
            log::warn!("sync: compacted history conflicts with an existing provider call Context");
            return Ok(Applied::Skipped);
        }
    }
    let exists: bool = conn.query_row_cached(&format!("SELECT EXISTS(SELECT 1 FROM {} WHERE uuid=?1)", op.table), [&op.row_uuid], |r| r.get(0))?;
    let conflicts = crate::commands::settings::import_sync_receipt(conn, &op.table, payload.clone())?;
    if conflicts > 0 { log::warn!("sync: compacted activity has an ambiguous or conflicting contribution"); }
    if exists { return Ok(if conflicts == 0 { Applied::Yes } else { Applied::Skipped }); }
    let inserted: bool = conn.query_row_cached(&format!("SELECT EXISTS(SELECT 1 FROM {} WHERE uuid=?1)", op.table), [&op.row_uuid], |r| r.get(0))?;
    if inserted {
        if op.table == "transcription_receipts" { conn.execute_cached("DELETE FROM sync_rejected_history WHERE uuid=?1", [&op.row_uuid])?; }
        log_applied(conn, op)?;
        Ok(Applied::Yes)
    } else {
        Ok(Applied::Skipped)
    }
}

fn resolve_replayed_receipt(conn: &Connection, op: &SyncOp) -> Result<bool> {
    let exists: bool = conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM transcription_receipts WHERE uuid=?1)", [&op.row_uuid], |r| r.get(0))?;
    if !exists { return Ok(false); }
    let row: TranscriptionRow = op_payload(op, "transcription", "transcription")?;
    let matched: bool = conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM transcription_receipts r JOIN pending_transcription_contexts p ON p.transcription_uuid=r.uuid WHERE r.uuid=?1 AND p.context_uuid IS ?2 AND r.words=?3 AND r.spoken_words IS ?4 AND r.duration_ms=?5 AND r.day=COALESCE(?6,date(?8,'localtime')) AND r.hour=COALESCE(?7,CAST(strftime('%H',?8,'localtime') AS INTEGER)))", params![op.row_uuid,row.context_uuid,row.words,row.spoken_words,row.duration_ms,row.activity_day,row.activity_hour,row.created_at], |r| r.get(0))?;
    if matched {
        if let Some(uuid) = row.context_uuid.as_deref() {
            let id: Option<i64> = conn.query_row_cached("SELECT id FROM contexts WHERE uuid=?1", [uuid], |r| r.get(0)).optional()?;
            if let Some(id) = id { db::resolve_pending_context(conn, &op.row_uuid, id, uuid)?; }
        }
    } else if conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM pending_transcription_contexts WHERE transcription_uuid=?1)", [&op.row_uuid], |r| r.get::<_, bool>(0))? {
        log::warn!("sync: retained history does not match its pending compacted receipt");
    }
    Ok(true)
}

fn apply_history_with_retention(conn: &Connection, op: &SyncOp, cutoff: Option<&str>) -> Result<Applied> {
    if op.is_delete() { return Ok(Applied::Skipped); }
    if apply_deleted_history(conn, op)? { return Ok(Applied::Skipped); }
    if let Some(payload) = op.payload.as_ref() {
        if let (Some(target), Some(sources)) = (payload.get("context_uuid").and_then(|v| v.as_str()), payload.get("context_sources").and_then(|v| v.as_array())) {
            let pending: Option<String> = conn.query_row_cached("SELECT context_uuid FROM pending_transcription_contexts WHERE transcription_uuid=?1", [&op.row_uuid], |r| r.get(0)).optional()?;
            if let Some(source) = pending.filter(|source| sources.iter().any(|value| value.as_str() == Some(source))) {
                let row: TranscriptionRow = op_payload(op, "transcription", "transcription")?;
                let id: Option<i64> = conn.query_row_cached("SELECT id FROM contexts WHERE uuid=?1", [target], |r| r.get(0)).optional()?;
                let matched: bool = conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1 AND raw_text=?2 AND clean_text=?3 AND words=?4 AND spoken_words IS ?5 AND duration_ms=?6 AND api_used=?7 AND app_name IS ?8 AND created_at=?9 AND (?10 IS NULL OR activity_day=?10) AND (?11 IS NULL OR activity_hour=?11) UNION ALL SELECT 1 FROM transcription_receipts WHERE uuid=?1 AND words=?4 AND spoken_words IS ?5 AND duration_ms=?6 AND day=COALESCE(?10,date(?9,'localtime')) AND hour=COALESCE(?11,CAST(strftime('%H',?9,'localtime') AS INTEGER)))", params![op.row_uuid,row.raw_text,row.clean_text,row.words,row.spoken_words,row.duration_ms,row.api_used,row.app_name,row.created_at,row.activity_day,row.activity_hour], |r| r.get(0))?;
                if let (Some(id), true) = (id, matched) {
                    db::resolve_pending_context(conn, &op.row_uuid, id, target)?;
                    conn.execute_cached("INSERT OR IGNORE INTO backup_context_event_sources(transcription_uuid,source_uuid,local_uuid) VALUES (?1,?2,?3)", params![op.row_uuid,source,target])?;
                }
            }
        }
    }
    if awaiting_pending_context(conn, &op.row_uuid, op.payload.as_ref().and_then(|p| p.get("context_uuid")).and_then(|v| v.as_str()))? { return Ok(Applied::Deferred); }
    if resolve_replayed_receipt(conn, op)? { return Ok(Applied::Skipped); }
    if let Some(cutoff) = cutoff {
        let row: TranscriptionRow = op_payload(op, "transcription", "transcription")?;
        let expired: bool = conn.query_row_cached("SELECT datetime(?1) < datetime(?2)", params![row.created_at, cutoff], |r| r.get(0))?;
        if expired {
            let exists: bool = conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1 UNION ALL SELECT 1 FROM transcription_receipts WHERE uuid=?1)", [&op.row_uuid], |r| r.get(0))?;
            if exists { return Ok(Applied::Skipped); }
            let (day, hour): (String, i64) = conn.query_row_cached("SELECT COALESCE(?1, date(?3, 'localtime')), COALESCE(?2, CAST(strftime('%H', ?3, 'localtime') AS INTEGER))", params![row.activity_day, row.activity_hour, row.created_at], |r| Ok((r.get(0)?, r.get(1)?)))?;
            let counted = op.table != "held_transcriptions";
            let payload = serde_json::json!({"uuid":op.row_uuid, "day":day, "hour":hour, "context_uuid":row.context_uuid, "words":row.words, "spoken_words":row.spoken_words, "duration_ms":row.duration_ms, "counted":counted, "hourly_counted":op.table != "held_hourly_transcriptions"});
            let conflicts = crate::commands::settings::import_sync_receipt(conn, "transcription_receipts", payload)?;
            if conflicts > 0 { log::warn!("sync: expired history has an uncertain historical summary overlap"); }
            let counted: Option<bool> = conn.query_row_cached("SELECT counted FROM transcription_receipts WHERE uuid=?1", [&op.row_uuid], |r| r.get(0)).optional()?;
            let Some(counted) = counted else {
                if conflicts > 0 { conn.execute_cached("INSERT OR IGNORE INTO sync_rejected_history VALUES (?1)", [&op.row_uuid])?; }
                return Ok(Applied::Skipped);
            };
            conn.execute_cached("DELETE FROM sync_rejected_history WHERE uuid=?1", [&op.row_uuid])?;
            if counted { append_self_log(conn, "transcription_receipts", &op.row_uuid, "upsert")?; }
            return Ok(Applied::Yes);
        }
    }
    if op.table == "held_transcriptions" { apply_held_transcription_op(conn, op) } else { apply_transcription_op(conn, op) }
}

fn apply_held_transcription_op(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    if op.is_delete() { return Ok(Applied::Skipped); }
    let exists: bool = conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1 UNION ALL SELECT 1 FROM transcription_receipts WHERE uuid=?1)", [&op.row_uuid], |r| r.get(0))?;
    if exists { return Ok(Applied::Skipped); }
    conn.execute_cached("INSERT OR IGNORE INTO backup_held_history(uuid) VALUES (?1)", [&op.row_uuid])?;
    let applied = apply_transcription_op(conn, op)?;
    if applied != Applied::Yes {
        conn.execute_cached("DELETE FROM backup_held_history WHERE uuid=?1 AND NOT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1)", [&op.row_uuid])?;
    }
    Ok(applied)
}

fn apply_transcription_op(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    if op.is_delete() {
        return Ok(Applied::Skipped);
    }
    if resolve_replayed_receipt(conn, op)? { return Ok(Applied::Skipped); }
    if let Some(stamp) = latest_stamp(conn, "transcriptions", &op.row_uuid)? {
        if !op.newer_than(&stamp) {
            return Ok(Applied::Skipped);
        }
    }
    let row: TranscriptionRow = op_payload(op, "transcription", "transcription")?;
    anyhow::ensure!(row.activity_day.as_ref().is_none_or(|day| chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok()) && row.activity_hour.is_none_or(|hour| (0..24).contains(&hour)), "Invalid transcription calendar bucket");
    let context_id: Option<i64> = match &row.context_uuid {
        Some(context_uuid) => conn
            .query_row(
                "SELECT id FROM contexts WHERE uuid = ?1",
                params![context_uuid],
                |r| r.get(0),
            )
            .optional()?,
        None => None,
    };
    if db::has_conflicting_call_context(conn, &op.row_uuid, row.context_uuid.as_deref())? {
        conn.execute_cached("INSERT OR IGNORE INTO sync_rejected_history VALUES (?1)", [&op.row_uuid])?;
        log::warn!("sync: history conflicts with an existing provider call Context");
        return Ok(Applied::Skipped);
    }
    let pending_context: Option<String> = conn.query_row_cached("SELECT context_uuid FROM pending_transcription_contexts WHERE transcription_uuid=?1", [&op.row_uuid], |r| r.get(0)).optional()?;
    if let Some(pending) = pending_context.as_deref() {
        if row.context_uuid.as_deref() != Some(pending) {
            conn.execute_cached("INSERT OR IGNORE INTO sync_rejected_history VALUES (?1)", [&op.row_uuid])?;
            log::warn!("sync: history has a conflicting pending Context identity");
            return Ok(Applied::Skipped);
        }
        let parent_exists: bool = conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM transcriptions WHERE uuid=?1 UNION ALL SELECT 1 FROM transcription_receipts WHERE uuid=?1)", [&op.row_uuid], |r| r.get(0))?;
        if !parent_exists {
            if let Some(id) = context_id { db::resolve_pending_context(conn, &op.row_uuid, id, pending)?; }
        }
    }
    let uncertain: bool = conn.query_row_cached("SELECT NOT EXISTS(SELECT 1 FROM transcriptions WHERE uuid = ?1) AND EXISTS(SELECT 1 FROM legacy_pruned_days WHERE day = COALESCE(?2, date(?3, 'localtime')))", params![op.row_uuid, row.activity_day, row.created_at], |r| r.get(0))?;
    if uncertain {
        conn.execute_cached("INSERT OR IGNORE INTO backup_held_history(uuid) VALUES (?1)", [&op.row_uuid])?;
        log::warn!("sync: retained a transcription with uncertain historical summary overlap");
    }
    let inserted = conn.execute_cached(
        "INSERT OR IGNORE INTO transcriptions
           (uuid, raw_text, clean_text, words, spoken_words, duration_ms, api_used, app_name, context_id, created_at, activity_day, activity_hour, website_domain)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            op.row_uuid,
            row.raw_text,
            row.clean_text,
            row.words,
            row.spoken_words,
            row.duration_ms,
            row.api_used,
            row.app_name,
            context_id,
            row.created_at,
            row.activity_day,
            row.activity_hour,
            row.website_domain.as_deref().and_then(crate::core::browser_probe::extract_domain)
        ],
    )?;
    if inserted > 0 {
        conn.execute_cached("DELETE FROM sync_rejected_history WHERE uuid=?1", [&op.row_uuid])?;
        if op.table == "held_hourly_transcriptions" {
            conn.execute_cached("INSERT OR IGNORE INTO backup_held_hourly_receipts(uuid) VALUES (?1)", [&op.row_uuid])?;
        }
        if !uncertain && (context_id.is_some() || row.context_uuid.is_none()) && db::hold_ambiguous_retained_hour(conn, &op.row_uuid, op.table == "held_hourly_transcriptions")? {
            log::warn!("sync: retained a transcription with uncertain hourly overlap");
        }
        if context_id.is_none() {
            if let Some(context_uuid) = row.context_uuid.as_deref() {
                conn.execute_cached(
                    "INSERT OR REPLACE INTO pending_transcription_contexts
                       (transcription_uuid, context_uuid) VALUES (?1, ?2)",
                    params![op.row_uuid, context_uuid],
                )?;
            }
        }
        log_applied(conn, op)?;
        Ok(Applied::Yes)
    } else {
        Ok(Applied::Skipped)
    }
}

fn apply_api_call_op(conn: &Connection, op: &SyncOp) -> Result<Applied> {
    if op.is_delete() {
        return apply_simple_delete(conn, op, "api_calls", "api_calls");
    }
    if conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM call_receipts WHERE uuid = ?1)", [&op.row_uuid], |r| r.get::<_, bool>(0))? {
        return Ok(Applied::Skipped);
    }
    if let Some(stamp) = latest_stamp(conn, "api_calls", &op.row_uuid)? {
        if !op.newer_than(&stamp) {
            return Ok(Applied::Skipped);
        }
    }
    let row: ApiCallRow = op_payload(op, "api_call", "api call")?;
    anyhow::ensure!(row.activity_day.as_ref().is_none_or(|day| chrono::NaiveDate::parse_from_str(day, "%Y-%m-%d").is_ok()), "Invalid provider calendar bucket");
    anyhow::ensure!(row.audio_ms >= 0 && row.input_chars >= 0 && row.output_chars >= 0, "Invalid provider usage");
    if conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM api_calls WHERE uuid=?1)", [&op.row_uuid], |r| r.get::<_, bool>(0))? {
        log::warn!("sync: retained provider call already exists; preserving the local record");
        return Ok(Applied::Skipped);
    }
    let Some(transcription_uuid) = row.transcription_uuid.as_deref() else {
        let day: String = conn.query_row_cached("SELECT COALESCE(?1, date(?2, 'localtime'))", params![row.activity_day, row.created_at], |r| r.get(0))?;
        let mut call = db::CompactedCall { uuid: &op.row_uuid, transcription_uuid: None, day: &day, context_uuid: None, context_id: None, model: &row.model, provider: &row.provider, task: &row.task, audio_ms: row.audio_ms, input_chars: row.input_chars, output_chars: row.output_chars, counted: op.table != "held_api_calls" };
        call.counted &= !db::has_legacy_provider(conn, &call)?;
        return match db::insert_compacted_call(conn, &call)? {
            db::ReceiptOutcome::Inserted => { if call.counted { append_self_log(conn, "call_receipts", &op.row_uuid, "upsert")?; } Ok(Applied::Yes) },
            db::ReceiptOutcome::Existing => Ok(Applied::Skipped),
            db::ReceiptOutcome::Conflict => anyhow::bail!("Conflicting provider receipt"),
        };
    };
    if latest_is_delete(conn, USER_DELETED_TRANSCRIPTION, transcription_uuid)? {
        return Ok(Applied::Skipped);
    }
    let Some(transcription_id) = conn
        .query_row_cached(
            "SELECT id FROM transcriptions WHERE uuid = ?1",
            params![transcription_uuid],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    else {
        let parent: Option<(Option<String>, bool)> = conn.query_row_cached("SELECT context_uuid, counted FROM transcription_receipts WHERE uuid = ?1", [transcription_uuid], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        if let Some((context_uuid, _parent_counted)) = parent {
            let day: String = conn.query_row_cached("SELECT COALESCE(?1, date(?2, 'localtime'))", params![row.activity_day, row.created_at], |r| r.get(0))?;
            let context_id: Option<i64> = conn.query_row_cached("SELECT id FROM contexts WHERE uuid = ?1", [context_uuid.as_deref()], |r| r.get(0)).optional()?;
            if let (Some(id), Some(uuid)) = (context_id, context_uuid.as_deref()) {
                let pending: bool = conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM pending_transcription_contexts WHERE transcription_uuid=?1 AND context_uuid=?2)", params![transcription_uuid,uuid], |r| r.get(0))?;
                if pending { db::resolve_pending_context(conn, transcription_uuid, id, uuid)?; }
            }
            let effective_context = if context_id.is_some() { context_uuid.as_deref() } else { None };
            let mut call = db::CompactedCall { uuid: &op.row_uuid, transcription_uuid: Some(transcription_uuid), day: &day, context_uuid: effective_context, context_id, model: &row.model, provider: &row.provider, task: &row.task, audio_ms: row.audio_ms, input_chars: row.input_chars, output_chars: row.output_chars, counted: op.table != "held_api_calls" };
            call.counted &= !db::has_legacy_provider(conn, &call)?;
            call.context_uuid = context_uuid.as_deref();
            match db::insert_compacted_call(conn, &call)? {
                db::ReceiptOutcome::Inserted => { if call.counted { append_self_log(conn, "call_receipts", &op.row_uuid, "upsert")?; } return Ok(Applied::Yes); },
                db::ReceiptOutcome::Existing => return Ok(Applied::Skipped),
                db::ReceiptOutcome::Conflict => anyhow::bail!("Conflicting provider receipt"),
            }
        }
        let rejected: bool = conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM sync_rejected_history WHERE uuid=?1)", [transcription_uuid], |r| r.get(0))?;
        if rejected {
            log::warn!("sync: skipping provider call for rejected history");
            return Ok(Applied::Skipped);
        }
        return Ok(Applied::Deferred);
    };
    let inserted = conn.execute_cached(
        "INSERT OR IGNORE INTO api_calls
           (uuid, transcription_id, model, provider, task, audio_ms, input_chars, output_chars, created_at, activity_day)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        params![
            op.row_uuid,
            transcription_id,
            row.model,
            row.provider,
            row.task,
            row.audio_ms,
            row.input_chars,
            row.output_chars,
            row.created_at,
            row.activity_day
        ],
    )?;
    if inserted > 0 {
        let pending: bool = conn.query_row_cached("SELECT EXISTS(SELECT 1 FROM pending_transcription_contexts WHERE transcription_uuid = ?1)", [transcription_uuid], |r| r.get(0))?;
        if pending && op.table == "held_api_calls" {
            conn.execute_cached("INSERT OR IGNORE INTO backup_held_calls(uuid) VALUES (?1)", [&op.row_uuid])?;
        }
        if !pending && db::hold_ambiguous_retained_call(conn, &op.row_uuid, op.table == "held_api_calls")? {
            log::warn!("sync: retained a provider call with uncertain historical usage overlap");
        }
        log_applied(conn, op)?;
        Ok(Applied::Yes)
    } else {
        Ok(Applied::Skipped)
    }
}

pub fn build_stats_exchange(conn: &Connection, self_uuid: &str) -> Result<StatsExchange> {
    let dto = |counter: WordCounter| DeviceStatsDto { device_id: counter.device_id, total_words: counter.total_words, dictionary_fixes: counter.dictionary_fixes, epoch: counter.epoch };
    Ok(StatsExchange {
        self_stats: dto(word_counts::own_counter(conn, self_uuid)?),
        remote_stats: word_counts::other_counters(conn)?.into_iter().map(dto).collect(),
    })
}

pub fn apply_stats_exchange(conn: &Connection, stats: &StatsExchange) -> Result<()> {
    let own = sync_store::self_uuid(conn)?;
    for dto in std::iter::once(&stats.self_stats).chain(&stats.remote_stats) { apply_counter(conn, own.as_deref(), dto)?; }
    Ok(())
}

fn apply_counter(conn: &Connection, own: Option<&str>, dto: &DeviceStatsDto) -> Result<()> {
    if dto.epoch > 0 {
        return word_counts::merge_counter(conn, own, &WordCounter { device_id: dto.device_id.clone(), epoch: dto.epoch, total_words: dto.total_words, dictionary_fixes: dto.dictionary_fixes });
    }
    if dto.device_id.is_empty() || own == Some(dto.device_id.as_str()) { return Ok(()); }
    sync_store::upsert_remote_stats(conn, &super::store::DeviceStats { device_id: dto.device_id.clone(), total_words: dto.total_words, dictionary_fixes: dto.dictionary_fixes })
}

pub fn apply_settings_exchange(
    conn: &Connection,
    host: &dyn SyncHost,
    settings: &[SettingRecord],
) -> Result<usize> {
    let mut accepted = Vec::new();
    for record in settings {
        if !SYNCABLE_SETTINGS.contains(&record.key.as_str()) {
            continue;
        }
        let local = sync_store::get_setting_stamp(conn, &record.key)?;
        let local_stamp = local
            .map(|s| (s.ts_ms, s.origin))
            .unwrap_or((0, String::new()));
        if (record.ts_ms, record.origin.as_str()) <= (local_stamp.0, local_stamp.1.as_str()) {
            continue;
        }
        if host.check_setting(&record.key, &record.value).is_err() {
            log::warn!("sync: keeping the local {} setting, this version does not accept the received one", record.key);
            continue;
        }
        accepted.push(record);
    }
    if accepted.is_empty() {
        return Ok(0);
    }
    let values: Vec<(String, serde_json::Value)> = accepted
        .iter()
        .map(|record| (record.key.clone(), record.value.clone()))
        .collect();
    if let Err(err) = host.apply_remote_settings(&values) {
        return Err(anyhow!("failed to persist synced settings: {err}"));
    }
    for record in accepted {
        sync_store::set_setting_stamp(conn, &record.key, record.ts_ms, &record.origin)?;
    }
    Ok(values.len())
}

/// Settings, vocabulary policy and word counts as separate values, so that only the ones
/// that changed are sent. `version` is the data version of the other device, once it is known.
pub(super) fn shared_items(conn: &Connection, settings: Vec<SettingRecord>, version: Option<u32>) -> Result<Vec<Item>> {
    // An older version would drop these, and would not get them again once it is updated.
    let knows_github = version.is_some_and(|version| version >= GITHUB_SINCE);
    let mut items: Vec<Item> = settings.into_iter().filter(|record| knows_github || !NEW_IN_6.contains(&record.key.as_str())).chain([vocabulary_policy(conn)?])
        .map(|record| Item { key: format!("setting:{}", record.key), ts_ms: record.ts_ms, origin: record.origin, value: record.value }).collect();
    let plain = |key: String, value: serde_json::Value| Item { key, ts_ms: 0, origin: String::new(), value };
    for entry in serde_json::from_value::<Vec<VocabularyTopology>>(vocabulary_topology(conn)?.value)? {
        items.push(plain(format!("topology:{}", entry.device), serde_json::to_value(entry)?));
    }
    let stats = build_stats_exchange(conn, &sync_store::self_uuid(conn)?.unwrap_or_default())?;
    for entry in stats.remote_stats.into_iter().chain([stats.self_stats]) {
        match version {
            Some(WORD_COUNTS_SINCE..) => items.push(plain(format!("count:{}", entry.device_id), serde_json::json!([entry.epoch, entry.total_words, entry.dictionary_fixes]))),
            Some(_) => items.push(plain(format!("stats:{}", entry.device_id), serde_json::json!([entry.total_words, entry.dictionary_fixes]))),
            None => {}
        }
    }
    Ok(items)
}

/// An older version would drop news unread, and would not get the same news again once it is updated.
pub(super) fn news_items(host: &dyn SyncHost, version: Option<u32>) -> Vec<Item> {
    if version.is_none_or(|version| version < NEWS_SINCE) { return Vec::new(); }
    host.news().into_iter().map(|(key, value)| Item { key: format!("news:{key}"), ts_ms: 0, origin: String::new(), value }).collect()
}

pub(super) fn apply_shared_items(conn: &Connection, host: &dyn SyncHost, peer: &str, items: &[Item]) -> Result<ApplySummary> {
    let mut summary = ApplySummary::default();
    let own = sync_store::self_uuid(conn)?.unwrap_or_default();
    let mut settings = Vec::new();
    let mut topology = Vec::new();
    let mut news = Vec::new();
    for item in items {
        if let Some(key) = item.key.strip_prefix("setting:") {
            settings.push(SettingRecord { key: key.into(), value: item.value.clone(), ts_ms: item.ts_ms, origin: item.origin.clone() });
        } else if let Some(key) = item.key.strip_prefix("news:") {
            news.push((key, &item.value));
        } else if item.key.starts_with("topology:") {
            topology.push(item.value.clone());
        } else if let Some((kind @ ("count" | "stats"), device)) = item.key.split_once(':') {
            let (epoch, total_words, dictionary_fixes) = if kind == "count" { serde_json::from_value(item.value.clone())? } else {
                let (words, fixes) = serde_json::from_value(item.value.clone())?;
                (0, words, fixes)
            };
            apply_counter(conn, Some(&own), &DeviceStatsDto { device_id: device.into(), total_words, dictionary_fixes, epoch })?;
            summary.stats = true;
        }
    }
    let changed = apply_settings_exchange(conn, host, &settings)? + usize::from(apply_vocabulary_policy(conn, peer, &settings)?);
    // Contributions are only taken for the username, which may have come along.
    for (key, value) in news { host.hear_news(key, value); }
    if !topology.is_empty() {
        // The other device does not send back a policy it took over, only that it has it now.
        for entry in serde_json::from_value::<Vec<VocabularyTopology>>(topology.clone().into())?.iter().filter(|entry| entry.device == peer) {
            conn.execute("INSERT INTO vocabulary_policy_peer(device_uuid,ts_ms,origin) VALUES (?1,?2,?3) ON CONFLICT(device_uuid) DO UPDATE SET ts_ms=excluded.ts_ms,origin=excluded.origin", params![peer, entry.policy_ts, entry.policy_origin])?;
        }
        apply_vocabulary_topology(conn, &[SettingRecord { key: VOCABULARY_TOPOLOGY.into(), value: topology.into(), ts_ms: 0, origin: String::new() }])?;
    }
    summary.settings = changed > 0;
    summary.applied = changed;
    Ok(summary)
}

pub(super) fn note_capabilities(conn: &Connection, peer: &str) -> Result<()> {
    note_receipt_capability(conn, peer, true)?;
    note_cleanup_cache_capability(conn, peer, true)?;
    note_vocabulary_usage_capability(conn, peer, true)
}

/// An Everywhere Context nobody has edited has no log entry. Sending it once teaches the
/// other device this one's identifier for it. The stamp of zero changes nothing else.
pub(super) fn unedited_everywhere(conn: &Connection) -> Result<Option<SyncOp>> {
    let uuid: Option<String> = conn.query_row(
        "SELECT uuid FROM contexts WHERE is_everywhere=1 AND NOT EXISTS(SELECT 1 FROM sync_log WHERE table_name='contexts' AND row_uuid=contexts.uuid)", [], |r| r.get(0)).optional()?;
    let Some(row_uuid) = uuid else { return Ok(None) };
    let payload = row_payload(conn, "contexts", &row_uuid)?;
    Ok(Some(SyncOp { table: "contexts".into(), row_uuid, op: "upsert".into(), ts_ms: 0, origin: String::new(), origin_seq: 0, payload }))
}

/// Rows from before change tracking have no log entry. Everything else about sending
/// relies on one, so they get it here.
pub(super) fn log_unlogged_rows(conn: &Connection) -> Result<usize> {
    let mut count = 0;
    let now = sync_store::now_ms();
    let tables = ["dictionary", "snippets", "contexts", "context_sub_apps", "vocabulary_identity_links", "vocabulary_membership_dots",
        "vocabulary_expiration_events", "vocabulary_correction_versions", "vocabulary_correction_decisions", "dictionary_corrections",
        "vocabulary_expiration_usage", "vocabulary_expiration_marks", "vocabulary_review_payloads", "transcriptions", "api_calls", "transcription_receipts", "call_receipts"];
    for table in tables {
        let key = match table {
            "vocabulary_identity_links" => "link_id",
            "vocabulary_membership_dots" => "dot",
            "vocabulary_expiration_events" => "request_id",
            "vocabulary_correction_versions" => "version_id",
            "vocabulary_correction_decisions" => "decision_id",
            "vocabulary_expiration_usage" | "vocabulary_expiration_marks" => "item_uuid",
            "vocabulary_review_payloads" => "json_array(kind,row_uuid,origin,origin_seq)",
            _ => "uuid",
        };
        let filter = match table {
            "transcription_receipts" | "call_receipts" => "counted=1",
            "contexts" => "NOT (is_everywhere=1 AND name='Everywhere' AND icon IS NULL AND tone IS NULL
                AND cleanup_intensity IS NULL AND color IS NULL AND custom_instructions IS NULL
                AND contextual_formatting_disabled=0 AND contextual_formatting_override IS NULL
                AND pinned_at IS NULL AND paste_in_chunks=0 AND t3_skill_mentions_disabled=0
                AND NOT EXISTS(SELECT 1 FROM dictionary_contexts WHERE context_id=contexts.id)
                AND NOT EXISTS(SELECT 1 FROM snippet_contexts WHERE context_id=contexts.id)
                AND NOT EXISTS(SELECT 1 FROM context_targets WHERE context_id=contexts.id)
                AND NOT EXISTS(SELECT 1 FROM context_website_targets WHERE context_id=contexts.id))",
            _ => "1",
        };
        let rows = conn.prepare(&format!("SELECT key FROM (SELECT {key} AS key FROM {table} WHERE {filter})
                WHERE key IS NOT NULL AND NOT EXISTS (SELECT 1 FROM sync_log WHERE table_name='{table}' AND row_uuid=key)"))?
            .query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
        for row in rows { append_self_log_at(conn, table, &row, "upsert", now)?; count += 1; }
    }
    Ok(count)
}

pub fn record_local_setting_change(conn: &Connection, key: &str) -> Result<()> {
    if !SYNCABLE_SETTINGS.contains(&key) {
        return Ok(());
    }
    sync_store::set_setting_stamp(
        conn,
        key,
        sync_store::now_ms(),
        &sync_store::self_uuid(conn)?.unwrap_or_default(),
    )
}

#[derive(Debug, Default)]
pub struct SessionSummary {
    pub applied: ApplySummary,
    pub settings_applied: usize,
}

fn hello(host: &dyn SyncHost) -> Hello {
    let (data_version, oldest_data_version) = host.data_versions();
    Hello {
        device_uuid: host.device_uuid(),
        device_name: host.device_name(),
        protocol: PROTOCOL_VERSION,
        app_version: host.app_version(),
        activity_receipts: true,
        cleanup_cache: true,
        vocabulary_usage: true,
        compressed_frames: true,
        data_version,
        oldest_data_version,
    }
}

fn note_vocabulary_usage_capability(conn: &Connection, peer: &str, supported: bool) -> Result<()> {
    let previous: Option<bool> = conn.query_row("SELECT vocabulary_usage FROM sync_peer_capabilities WHERE device_uuid=?1", [peer], |r| r.get(0)).optional()?;
    if supported && previous != Some(true) {
        conn.execute("UPDATE sync_peers SET needs_snapshot=1, recv_cursor=0 WHERE device_uuid=?1", [peer])?;
        conn.execute("UPDATE vocabulary_expiration_settings SET tracking_since=datetime('now') WHERE id=1", [])?;
    }
    conn.execute("INSERT INTO sync_peer_capabilities(device_uuid,activity_receipts,vocabulary_usage) VALUES (?1,0,?2) ON CONFLICT(device_uuid) DO UPDATE SET vocabulary_usage=excluded.vocabulary_usage", params![peer,supported])?;
    Ok(())
}

fn note_receipt_capability(conn: &Connection, peer: &str, supported: bool) -> Result<()> {
    let previous: Option<bool> = conn.query_row("SELECT activity_receipts FROM sync_peer_capabilities WHERE device_uuid=?1", [peer], |r| r.get(0)).optional()?;
    if supported && previous != Some(true) {
        conn.execute("UPDATE sync_peers SET needs_snapshot=1 WHERE device_uuid=?1", [peer])?;
    }
    conn.execute("INSERT INTO sync_peer_capabilities(device_uuid, activity_receipts) VALUES (?1, ?2) ON CONFLICT(device_uuid) DO UPDATE SET activity_receipts=excluded.activity_receipts", params![peer, supported])?;
    Ok(())
}

fn note_cleanup_cache_capability(conn: &Connection, peer: &str, supported: bool) -> Result<()> {
    let previous: Option<bool> = conn.query_row("SELECT cleanup_cache FROM sync_peer_capabilities WHERE device_uuid=?1", [peer], |r| r.get(0)).optional()?;
    if supported && previous != Some(true) {
        conn.execute("UPDATE sync_peers SET needs_snapshot=1, recv_cursor=0 WHERE device_uuid=?1", [peer])?;
    }
    conn.execute("INSERT INTO sync_peer_capabilities(device_uuid, activity_receipts, cleanup_cache) VALUES (?1, 0, ?2) ON CONFLICT(device_uuid) DO UPDATE SET cleanup_cache=excluded.cleanup_cache", params![peer, supported])?;
    Ok(())
}

pub async fn run_session<S>(
    db: &DbHandle,
    host: &dyn SyncHost,
    stream: &mut S,
    initiator: bool,
    peer: &SyncPeer,
) -> Result<SessionSummary>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    run_session_after_hello(db, host, stream, initiator, peer, None).await
}

pub async fn run_session_after_hello<S>(
    db: &DbHandle,
    host: &dyn SyncHost,
    stream: &mut S,
    initiator: bool,
    peer: &SyncPeer,
    remote_hello: Option<Hello>,
) -> Result<SessionSummary>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    use super::protocol::{read_message, send_message};

    let remote = if initiator {
        send_message(
            stream,
            Message::Hello(hello(host)),
        )
        .await?;
        match read_message(stream).await? {
            Message::HelloAck(remote) => { check_hello(&remote, &peer.device_uuid, host)?; remote },
            Message::Error { message } => return Err(super::failure::peer_error(&message)),
            _ => return Err(anyhow!("expected HelloAck")),
        }
    } else {
        let remote = if let Some(remote) = remote_hello {
            remote
        } else {
            match read_message(stream).await? {
                Message::Hello(remote) => remote,
                Message::Error { message } => return Err(super::failure::peer_error(&message)),
                _ => return Err(anyhow!("expected Hello")),
            }
        };
        if let Err(error) = check_hello(&remote, &peer.device_uuid, host) {
            let message = error.downcast_ref::<compat::Outdated>().map_or_else(|| error.to_string(), |outdated| outdated.seen_from_there().to_string());
            let _ = send_message(stream, Message::Error { message }).await;
            return Err(error);
        }
        send_message(
            stream,
            Message::HelloAck(hello(host)),
        )
        .await?;
        remote
    };
    {
        let conn = lock(db)?;
        note_receipt_capability(&conn, &peer.device_uuid, remote.activity_receipts)?;
        note_cleanup_cache_capability(&conn, &peer.device_uuid, remote.cleanup_cache)?;
        note_vocabulary_usage_capability(&conn, &peer.device_uuid, remote.vocabulary_usage)?;
    }

    let mut summary = SessionSummary::default();

    let stats = {
        let conn = lock(db)?;
        build_stats_exchange(&conn, &host.device_uuid())?
    };
    let mut settings = host.settings_payload()?;
    if remote.vocabulary_usage {
        let conn = lock(db)?;
        settings.push(vocabulary_policy(&conn)?);
        settings.push(vocabulary_topology(&conn)?);
    }
    let mut meta = Some(Message::Meta { stats, settings });
    if initiator {
        super::protocol::send_message_with_compression(stream, meta.take().unwrap(), remote.compressed_frames).await?;
    }
    let remote_meta = match read_message(stream).await? {
        Message::Meta { stats, settings } => (stats, settings),
        Message::Error { message } => return Err(super::failure::peer_error(&message)),
        _ => return Err(anyhow!("expected Meta")),
    };
    if !initiator {
        super::protocol::send_message_with_compression(stream, meta.take().unwrap(), remote.compressed_frames).await?;
    }
    {
        let conn = lock(db)?;
        apply_stats_exchange(&conn, &remote_meta.0)?;
        summary.settings_applied = apply_settings_exchange(&conn, host, &remote_meta.1)?;
        if apply_vocabulary_policy(&conn, &peer.device_uuid, &remote_meta.1)? { summary.settings_applied += 1; }
        apply_vocabulary_topology(&conn, &remote_meta.1)?;
    }
    if summary.settings_applied > 0 {
        summary.applied.settings = true;
    }
    summary.applied.stats = true;

    let mut pulled = ApplySummary::default();
    let capabilities = TransferCapabilities {
        cache: remote.cleanup_cache,
        vocabulary_usage: remote.vocabulary_usage,
        compression: remote.compressed_frames,
    };
    if initiator {
        pulled.merge(pull_from_peer(db, host, stream, peer).await?);
        serve_peer_pulls(db, stream, peer, capabilities).await?;
    } else {
        serve_peer_pulls(db, stream, peer, capabilities).await?;
        pulled.merge(pull_from_peer(db, host, stream, peer).await?);
    }
    summary.applied.merge(pulled);

    if summary.applied.deferred {
        return Err(anyhow!(
            "Sync is waiting for referenced data; the next session will retry"
        ));
    }

    send_message(stream, Message::SyncDone).await?;
    match read_message(stream).await? {
        Message::SyncDone => {}
        _ => return Err(anyhow!("expected sync completion confirmation")),
    }
    Ok(summary)
}

fn check_hello(remote: &Hello, expected_uuid: &str, host: &dyn SyncHost) -> Result<()> {
    if remote.device_uuid != expected_uuid {
        return Err(anyhow!(
            "sync peer identity does not match the paired device"
        ));
    }
    if remote.protocol != PROTOCOL_VERSION {
        return Err(anyhow!(
            "peer runs sync protocol v{} but this device speaks v{}",
            remote.protocol,
            PROTOCOL_VERSION
        ));
    }
    let (writes, oldest) = host.data_versions();
    compat::check(
        Build::new(&host.app_version(), writes, oldest),
        Build::new(&remote.app_version, remote.data_version, remote.oldest_data_version),
    )?;
    Ok(())
}

fn lock(db: &DbHandle) -> Result<std::sync::MutexGuard<'_, Connection>> {
    db.lock().map_err(|_| anyhow!("database lock was poisoned"))
}

async fn pull_from_peer<S>(
    db: &DbHandle,
    host: &dyn SyncHost,
    stream: &mut S,
    peer: &SyncPeer,
) -> Result<ApplySummary>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let mut summary = ApplySummary::default();
    let since = {
        let conn = lock(db)?;
        sync_store::peer_recv_cursor(&conn, &peer.device_uuid)?
    };
    let snapshot = since == 0;
    send_message(
        stream,
        Message::PullRequest(PullRequest {
            since_seq: since,
            snapshot,
        }),
    )
    .await?;

    loop {
        match read_message(stream).await? {
            Message::Ops(batch) => {
                // Without the database, so that nobody else waits.
                if let Some(until) = host.pace(&peer.device_uuid, if snapshot { Kind::History } else { Kind::Changes }) { tokio::time::sleep_until(until).await; }
                let OpsBatch {
                    ops, cursor, done, ..
                } = batch;
                let resolved_ops = resolve_context_targets_in_ops(host, ops);
                let applied = {
                    let conn = lock(db)?;
                    apply_received(&conn, &resolved_ops, host.history_retention_days())?
                };
                summary.merge(applied);
                let acked = cursor;
                send_message(stream, Message::Ack { seq: acked }).await?;
                if done {
                    if !summary.deferred {
                        let conn = lock(db)?;
                        sync_store::set_peer_recv_cursor(&conn, &peer.device_uuid, acked)?;
                    } else {
                        log::warn!(
                            "sync: retaining peer cursor because a correction dependency was deferred"
                        );
                    }
                    break;
                }
            }
            Message::SyncDone => return Err(anyhow!("peer ended sync before completing the pull")),
            Message::Error { message } => return Err(super::failure::peer_error(&message)),
            _ => return Err(anyhow!("unexpected message during pull")),
        }
    }
    Ok(summary)
}

#[derive(Clone, Copy)]
struct TransferCapabilities {
    cache: bool,
    vocabulary_usage: bool,
    compression: bool,
}

async fn serve_peer_pulls<S>(db: &DbHandle, stream: &mut S, peer: &SyncPeer, capabilities: TransferCapabilities) -> Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    match super::protocol::read_message(stream).await? {
        Message::PullRequest(request) => {
            serve_one_pull(db, stream, peer, request.since_seq, request.snapshot, capabilities).await
        }
        Message::SyncDone => Err(anyhow!("peer ended sync before requesting its pull")),
        Message::Error { message } => Err(super::failure::peer_error(&message)),
        _ => Err(anyhow!("expected PullRequest")),
    }
}

async fn serve_one_pull<S>(
    db: &DbHandle,
    stream: &mut S,
    peer: &SyncPeer,
    since_seq: i64,
    requested_snapshot: bool,
    capabilities: TransferCapabilities,
) -> Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let snapshot = if requested_snapshot {
        true
    } else {
        let conn = lock(db)?;
        sync_store::needs_snapshot_for(&conn, &peer.device_uuid, since_seq)?
    };
    let mut progress = SnapshotProgress::default();
    let mut next_since_seq = since_seq;
    loop {
        let send_guard = cleanup_cache_send_gate().read().await;
        let (mut ops, cursor, done) = {
            let conn = lock(db)?;
            let (mut ops, cursor, done) = collect_ops(
                &conn,
                next_since_seq,
                snapshot,
                OPS_PER_BATCH,
                &mut progress,
            )?;
            if !db::cleanup_cache_enabled_conn(&conn)? {
                ops.retain(|op| op.table != "cleanup_cache" || op.is_delete());
            }
            (ops, cursor, done)
        };
        if !capabilities.cache { ops.retain(|op| !matches!(op.table.as_str(), "cleanup_cache" | "cleanup_cache_rejection")); }
        if !capabilities.vocabulary_usage { ops.retain(|op| !matches!(op.table.as_str(), "vocabulary_expiration_usage" | "vocabulary_expiration_marks" | "vocabulary_identity_links")); }
        let final_cursor = cursor;
        tokio::time::timeout(std::time::Duration::from_secs(30), super::protocol::send_message_with_compression(
            stream,
            Message::Ops(OpsBatch {
                ops,
                cursor: final_cursor,
                done,
                snapshot,
            }),
            capabilities.compression,
        )).await.map_err(|_| anyhow!("timed out while sending sync batch"))??;
        drop(send_guard);
        match read_message(stream).await? {
            Message::Ack { seq } => {
                if seq != final_cursor {
                    return Err(anyhow!("peer acknowledged an unexpected sync cursor"));
                }
                let conn = lock(db)?;
                sync_store::set_peer_send_position(
                    &conn,
                    &peer.device_uuid,
                    seq,
                    snapshot && !done,
                )?;
            }
            Message::Error { message } => return Err(super::failure::peer_error(&message)),
            _ => return Err(anyhow!("unexpected message during serve")),
        }
        if !snapshot && !done {
            next_since_seq = cursor;
        }
        if done {
            break;
        }
    }
    Ok(())
}

impl ApplySummary {
    pub(super) fn merge(&mut self, other: ApplySummary) {
        self.dictionary |= other.dictionary;
        self.dictionary_corrections |= other.dictionary_corrections;
        self.snippets |= other.snippets;
        self.contexts |= other.contexts;
        self.history |= other.history;
        self.settings |= other.settings;
        self.stats |= other.stats;
        self.deferred |= other.deferred;
        self.applied += other.applied;
        self.skipped += other.skipped;
    }
}

#[cfg(test)]
mod payload_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn policy_change_preserves_retained_ids_before_their_marks_arrive() {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        let request = "11111111-1111-4111-8111-111111111111";
        let source_conn = source.lock().unwrap();
        let dest_conn = dest.lock().unwrap();
        sync_store::ensure_self_identity(&dest_conn, "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", "dest").unwrap();
        source_conn.execute("INSERT INTO vocabulary_expiration_marks(item_uuid,cutoff,deleted_at,request_id,policy_ts,policy_origin) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','2020-01-01 00:00:00','2020-02-01 00:00:00',?1,1,'a')", [request]).unwrap();
        let incoming = SettingRecord { key: VOCABULARY_POLICY.into(), value: json!({"days":7,"retained":[request]}), ts_ms: 2, origin:"a".into() };
        apply_vocabulary_policy(&dest_conn, "peer", &[incoming]).unwrap();
        stamp_vocabulary_policy(&dest_conn).unwrap();
        let changed = vocabulary_policy(&dest_conn).unwrap();
        assert_eq!(changed.value["retained"], json!([request]));
        apply_vocabulary_policy(&source_conn, "peer", &[changed]).unwrap();
        assert_eq!(source_conn.query_row("SELECT COUNT(*) FROM vocabulary_expiration_marks", [], |r| r.get::<_,i64>(0)).unwrap(), 1);
    }

    #[test]
    fn future_policy_mark_defers_until_metadata_arrives() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        let op = SyncOp { table:"vocabulary_expiration_marks".into(), row_uuid:"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into(), op:"upsert".into(), ts_ms:1, origin:"peer".into(), origin_seq:1, payload:Some(json!({"cutoff":"2020-01-01 00:00:00","deleted_at":"2020-02-01 00:00:00","request_id":"11111111-1111-4111-8111-111111111111","policy_ts":2,"policy_origin":"peer"})) };
        assert!(apply_ops(&conn, &[op.clone()]).unwrap().deferred);
        let policy = SettingRecord { key:VOCABULARY_POLICY.into(), value:json!({"days":7,"retained":[]}), ts_ms:2, origin:"peer".into() };
        apply_vocabulary_policy(&conn, "peer", &[policy]).unwrap();
        assert!(!apply_ops(&conn, &[op]).unwrap().deferred);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM vocabulary_expiration_marks", [], |r| r.get::<_,i64>(0)).unwrap(), 1);
    }

    #[test]
    fn vocabulary_activity_merges_monotonically_when_replayed_out_of_order() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        let make = |time: &str, seq| SyncOp {
            table: "vocabulary_expiration_usage".into(),
            row_uuid: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into(),
            op: "upsert".into(), ts_ms: seq, origin: "peer".into(), origin_seq: seq,
            payload: Some(json!({"last_used_at": time})),
        };
        apply_ops(&conn, &[make("2025-03-01 00:00:00", 1)]).unwrap();
        apply_ops(&conn, &[make("2025-02-01 00:00:00", 2)]).unwrap();
        apply_ops(&conn, &[make("2025-03-01 00:00:00", 1)]).unwrap();
        let actual: String = conn.query_row("SELECT last_used_at FROM vocabulary_expiration_usage WHERE item_uuid=?1", ["aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa"], |r| r.get(0)).unwrap();
        assert_eq!(actual, "2025-03-01 00:00:00");
    }

    #[test]
    fn agent_deleted_and_restored_library_syncs_to_peer() {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        sync_store::ensure_self_identity(&source.lock().unwrap(), "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "source").unwrap();
        sync_store::ensure_self_identity(&dest.lock().unwrap(), "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", "dest").unwrap();
        db::insert_dictionary_entry_returning(&source, "Example", Some("Exampel"), None).unwrap();
        db::insert_snippet_returning(&source, "shortcut", "some text", "", None).unwrap();
        let (initial, mut cursor, _) = collect_ops(&source.lock().unwrap(), 0, false, 1000, &mut SnapshotProgress::default()).unwrap();
        apply_ops(&dest.lock().unwrap(), &initial).unwrap();
        let listed = db::list_library_items(&source).unwrap();
        let items = listed["items"].as_array().unwrap().iter().map(|v| db::LibraryItem {
            kind:v["kind"].as_str().unwrap().into(), uuid:v["uuid"].as_str().unwrap().into()
        }).collect::<Vec<_>>();
        let preview = db::preview_library_delete(&source, items.clone()).unwrap();
        let request = "11111111-1111-4111-8111-111111111111";
        db::apply_library_delete(&source, items, preview["basis"].as_str().unwrap(), request).unwrap();
        let (deleted, next, _) = collect_ops(&source.lock().unwrap(), cursor, false, 1000, &mut SnapshotProgress::default()).unwrap();
        cursor = next;
        apply_ops(&dest.lock().unwrap(), &deleted).unwrap();
        assert!(db::query_dictionary(&dest).unwrap().is_empty());
        assert!(db::query_snippets(&dest).unwrap().is_empty());
        db::undo_library_delete(&source, request).unwrap();
        let (restored, _, _) = collect_ops(&source.lock().unwrap(), cursor, false, 1000, &mut SnapshotProgress::default()).unwrap();
        apply_ops(&dest.lock().unwrap(), &restored).unwrap();
        assert_eq!(db::query_dictionary(&dest).unwrap()[0].term, "Example");
        assert_eq!(db::query_dictionary(&dest).unwrap()[0].mistake.as_deref(), Some("Exampel"));
        assert_eq!(db::query_snippets(&dest).unwrap()[0].expansion, "some text");
    }

    #[test]
    fn restored_term_merges_with_peer_recreation() {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        sync_store::ensure_self_identity(&source.lock().unwrap(), "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "source").unwrap();
        sync_store::ensure_self_identity(&dest.lock().unwrap(), "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", "dest").unwrap();
        db::insert_dictionary_entry_returning(&source, "Example", Some("Exampel"), None).unwrap();
        let (initial, cursor, _) = collect_ops(&source.lock().unwrap(), 0, false, 1000, &mut SnapshotProgress::default()).unwrap();
        apply_ops(&dest.lock().unwrap(), &initial).unwrap();
        let item = &db::list_library_items(&source).unwrap()["items"][0];
        let items = vec![db::LibraryItem { kind:"dictionary".into(), uuid:item["uuid"].as_str().unwrap().into() }];
        let preview = db::preview_library_delete(&source, items.clone()).unwrap();
        let request = "11111111-1111-4111-8111-111111111111";
        db::apply_library_delete(&source, items, preview["basis"].as_str().unwrap(), request).unwrap();
        let (deleted, cursor, _) = collect_ops(&source.lock().unwrap(), cursor, false, 1000, &mut SnapshotProgress::default()).unwrap();
        apply_ops(&dest.lock().unwrap(), &deleted).unwrap();
        db::insert_dictionary_entry_returning(&dest, "Example", Some("Exmple"), None).unwrap();
        db::undo_library_delete(&source, request).unwrap();
        let (restored, _, _) = collect_ops(&source.lock().unwrap(), cursor, false, 1000, &mut SnapshotProgress::default()).unwrap();
        apply_ops(&dest.lock().unwrap(), &restored).unwrap();
        let entries = db::query_dictionary(&dest).unwrap();
        assert_eq!(entries.len(), 1);
        let corrections: Vec<_> = entries[0].corrections.iter().map(|c| c.mistake.as_str()).collect();
        assert!(corrections.contains(&"Exampel"));
        assert!(corrections.contains(&"Exmple"));
    }

    #[test]
    fn pending_history_sync_payload_keeps_context_identity() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        conn.execute("INSERT INTO transcriptions(uuid,raw_text,clean_text,words,duration_ms,api_used,created_at) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','a','a',5,1000,'test','2020-01-01 10:00:00')", []).unwrap();
        conn.execute("INSERT INTO pending_transcription_contexts VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb')", []).unwrap();
        let payload = transcription_payload(&conn, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa").unwrap().unwrap();
        assert_eq!(payload["context_uuid"], "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb");
    }

    #[test]
    fn unresolved_receipts_sync_without_blocking_the_batch() {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        let receipt = json!({"uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","day":"2020-01-01","hour":10,"context_uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","words":5,"spoken_words":null,"duration_ms":1000});
        crate::commands::settings::import_sync_receipt(&source.lock().unwrap(), "transcription_receipts", receipt).unwrap();
        let (ops, _, _) = collect_ops(&source.lock().unwrap(), 0, true, 1000, &mut SnapshotProgress::default()).unwrap();
        let conn = dest.lock().unwrap();
        assert!(!apply_ops(&conn, &ops).unwrap().deferred);
        assert_eq!(conn.query_row("SELECT context_uuid FROM pending_transcription_contexts", [], |r| r.get::<_, String>(0)).unwrap(), "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb");
        assert_eq!(conn.query_row("SELECT total_words FROM transcription_daily_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 5);
    }

    #[test]
    fn deleting_missing_context_rehomes_pending_activity_once() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        let mut parent = json!({"uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","day":"2020-01-01","hour":10,"context_uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","words":5,"spoken_words":null,"duration_ms":1000});
        let mut call = json!({"uuid":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","transcription_uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","day":"2020-01-01","context_uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","model":"model","provider":"provider","task":"stt","audio_ms":0,"input_chars":0,"output_chars":0});
        crate::commands::settings::import_sync_receipt(&conn, "transcription_receipts", parent.clone()).unwrap();
        crate::commands::settings::import_sync_receipt(&conn, "call_receipts", call.clone()).unwrap();
        let op = SyncOp { table:"contexts".into(), row_uuid:"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb".into(), op:"delete".into(), ts_ms:i64::MAX, origin:"peer".into(), origin_seq:1, payload:None };
        apply_ops(&conn, &[op.clone()]).unwrap();
        apply_ops(&conn, &[op.clone()]).unwrap();
        let everywhere: String = conn.query_row("SELECT uuid FROM contexts WHERE is_everywhere=1", [], |r| r.get(0)).unwrap();
        parent["context_uuid"] = json!(everywhere);
        call["context_uuid"] = parent["context_uuid"].clone();
        assert_eq!(crate::commands::settings::import_sync_receipt(&conn, "transcription_receipts", parent.clone()).unwrap(), 0);
        assert_eq!(crate::commands::settings::import_sync_receipt(&conn, "call_receipts", call.clone()).unwrap(), 0);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM pending_transcription_contexts", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(conn.query_row("SELECT SUM(total_words) FROM transcription_hourly_stats WHERE context_id=(SELECT id FROM contexts WHERE is_everywhere=1)", [], |r| r.get::<_, i64>(0)).unwrap(), 5);
        assert_eq!(conn.query_row("SELECT SUM(calls) FROM provider_daily_stats WHERE context_id=(SELECT id FROM contexts WHERE is_everywhere=1)", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        let later = db::open(":memory:").unwrap();
        let later_conn = later.lock().unwrap();
        apply_ops(&later_conn, &[op]).unwrap();
        let original_context = json!("bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb");
        parent["context_uuid"] = original_context.clone();
        call["context_uuid"] = original_context;
        let parent_op = SyncOp { table:"transcription_receipts".into(), row_uuid:"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into(), op:"upsert".into(), ts_ms:1, origin:"peer".into(), origin_seq:2, payload:Some(parent) };
        let call_op = SyncOp { table:"call_receipts".into(), row_uuid:"cccccccc-cccc-4ccc-8ccc-cccccccccccc".into(), op:"upsert".into(), ts_ms:1, origin:"peer".into(), origin_seq:3, payload:Some(call) };
        assert!(!apply_ops(&later_conn, &[parent_op, call_op]).unwrap().deferred);
        assert_eq!(later_conn.query_row("SELECT COUNT(*) FROM pending_transcription_contexts", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(later_conn.query_row("SELECT SUM(calls) FROM provider_daily_stats WHERE context_id=(SELECT id FROM contexts WHERE is_everywhere=1)", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn resolved_pending_receipts_relay_to_existing_peer() {
      for (sender_retained, retained) in [(false,false),(false,true),(true,false),(true,true)] {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        for (database, identity) in [(&source,"eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee"),(&dest,"ffffffff-ffff-4fff-8fff-ffffffffffff")] {
            let conn = database.lock().unwrap();
            sync_store::ensure_self_identity(&conn, identity, "test").unwrap();
            conn.execute("INSERT INTO contexts(uuid,name) VALUES ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','Work')", []).unwrap();
            if (retained && identity.starts_with('f')) || (sender_retained && identity.starts_with('e')) {
                conn.execute("INSERT INTO transcriptions(uuid,raw_text,clean_text,words,duration_ms,api_used,created_at,activity_day,activity_hour) VALUES ('cccccccc-cccc-4ccc-8ccc-cccccccccccc','a','a',5,1000,'test','2020-01-01 10:00:00','2020-01-01',10)", []).unwrap();
                conn.execute("INSERT INTO pending_transcription_contexts VALUES ('cccccccc-cccc-4ccc-8ccc-cccccccccccc','aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa')", []).unwrap();
                conn.execute("INSERT INTO api_calls(uuid,transcription_id,model,provider,task,audio_ms,input_chars,output_chars,created_at,activity_day) SELECT 'dddddddd-dddd-4ddd-8ddd-dddddddddddd',id,'model','provider','stt',1,0,0,'2020-01-01 10:00:00','2020-01-01' FROM transcriptions WHERE uuid='cccccccc-cccc-4ccc-8ccc-cccccccccccc'", []).unwrap();
            } else {
                crate::commands::settings::import_sync_receipt(&conn, "transcription_receipts", json!({"uuid":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","day":"2020-01-01","hour":10,"context_uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","words":5,"spoken_words":null,"duration_ms":1000})).unwrap();
                crate::commands::settings::import_sync_receipt(&conn, "call_receipts", json!({"uuid":"dddddddd-dddd-4ddd-8ddd-dddddddddddd","transcription_uuid":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","day":"2020-01-01","context_uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","model":"model","provider":"provider","task":"stt","audio_ms":1,"input_chars":0,"output_chars":0})).unwrap();
            }
        }
        let conn = source.lock().unwrap();
        let before = sync_store::max_log_seq(&conn).unwrap();
        conn.execute("INSERT INTO backup_context_aliases(source_uuid,local_uuid,source_name) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','Work')", []).unwrap();
        let id: i64 = conn.query_row("SELECT id FROM contexts WHERE name='Work'", [], |r| r.get(0)).unwrap();
        db::resolve_pending_contexts(&conn, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", id, "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb").unwrap();
        let (ops, _, _) = collect_ops(&conn, before, false, 1000, &mut SnapshotProgress::default()).unwrap();
        drop(conn);
        let conn = dest.lock().unwrap();
        assert!(!apply_ops(&conn, &ops).unwrap().deferred);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM pending_transcription_contexts", [], |r| r.get::<_,i64>(0)).unwrap(), 0);
        assert_eq!(conn.query_row("SELECT total_words FROM transcription_context_daily_stats WHERE context_uuid='bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb'", [], |r| r.get::<_,i64>(0)).unwrap(), 5);
        assert_eq!(conn.query_row("SELECT (SELECT COUNT(*) FROM api_calls)+(SELECT COALESCE(SUM(calls),0) FROM provider_daily_stats)", [], |r| r.get::<_,i64>(0)).unwrap(), 1);
      }
    }

    #[test]
    fn pending_receipt_resolution_records_mapped_context() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        conn.execute("INSERT INTO contexts(uuid,name) VALUES ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','Work')", []).unwrap();
        let receipt = json!({"uuid":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","day":"2020-01-01","hour":10,"context_uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","words":5,"spoken_words":null,"duration_ms":1000});
        crate::commands::settings::import_sync_receipt(&conn, "transcription_receipts", receipt.clone()).unwrap();
        conn.execute("INSERT INTO backup_context_aliases(source_uuid,local_uuid,source_name) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','Work')", []).unwrap();
        let context = SyncOp { table:"contexts".into(), row_uuid:"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into(), op:"upsert".into(), ts_ms:1, origin:"peer".into(), origin_seq:1, payload:Some(json!({"name":"Work","created_at":"2020-01-01","updated_at":"2020-01-01"})) };
        apply_ops(&conn, &[context]).unwrap();
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM backup_context_event_sources WHERE transcription_uuid='cccccccc-cccc-4ccc-8ccc-cccccccccccc'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        let deletion = SyncOp { table:"contexts".into(), row_uuid:"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into(), op:"delete".into(), ts_ms:i64::MAX, origin:"peer".into(), origin_seq:2, payload:None };
        apply_ops(&conn, &[deletion]).unwrap();
        let everywhere_id = db::ensure_everywhere_context_conn(&conn).unwrap();
        let everywhere: String = conn.query_row("SELECT uuid FROM contexts WHERE id=?1", [everywhere_id], |r| r.get(0)).unwrap();
        let mut moved = receipt;
        moved["context_uuid"] = json!(everywhere);
        let op = SyncOp { table:"transcription_receipts".into(), row_uuid:"cccccccc-cccc-4ccc-8ccc-cccccccccccc".into(), op:"upsert".into(), ts_ms:1, origin:"peer".into(), origin_seq:3, payload:Some(moved) };
        assert!(!apply_ops(&conn, &[op]).unwrap().deferred);
    }

    #[test]
    fn matching_existing_call_receipt_records_source_context() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        conn.execute("INSERT INTO contexts(uuid,name) VALUES ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','Work')", []).unwrap();
        let mut call = json!({"uuid":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","transcription_uuid":"dddddddd-dddd-4ddd-8ddd-dddddddddddd","day":"2020-01-01","context_uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","model":"model","provider":"provider","task":"stt","audio_ms":1,"input_chars":0,"output_chars":0});
        crate::commands::settings::import_sync_receipt(&conn, "call_receipts", call.clone()).unwrap();
        conn.execute("INSERT INTO backup_context_aliases(source_uuid,local_uuid,source_name) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','Work')", []).unwrap();
        call["context_uuid"] = json!("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa");
        let mut op = SyncOp { table:"call_receipts".into(), row_uuid:"cccccccc-cccc-4ccc-8ccc-cccccccccccc".into(), op:"upsert".into(), ts_ms:1, origin:"peer".into(), origin_seq:1, payload:Some(call) };
        assert!(!apply_ops(&conn, &[op.clone()]).unwrap().deferred);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM backup_context_event_sources WHERE transcription_uuid='dddddddd-dddd-4ddd-8ddd-dddddddddddd'", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        let deletion = SyncOp { table:"contexts".into(), row_uuid:"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into(), op:"delete".into(), ts_ms:i64::MAX, origin:"peer".into(), origin_seq:2, payload:None };
        apply_ops(&conn, &[deletion]).unwrap();
        let everywhere_id = db::ensure_everywhere_context_conn(&conn).unwrap();
        let everywhere: String = conn.query_row("SELECT uuid FROM contexts WHERE id=?1", [everywhere_id], |r| r.get(0)).unwrap();
        op.payload.as_mut().unwrap()["context_uuid"] = json!(everywhere);
        assert!(!apply_ops(&conn, &[op]).unwrap().deferred);
    }

    #[test]
    fn rejected_context_collision_resolves_pending_receipts() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        conn.execute("INSERT INTO contexts(uuid,name) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','Work')", []).unwrap();
        let receipt = json!({"uuid":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","day":"2020-01-01","hour":10,"context_uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","words":5,"spoken_words":null,"duration_ms":1000});
        crate::commands::settings::import_sync_receipt(&conn, "transcription_receipts", receipt.clone()).unwrap();
        let context = SyncOp { table:"contexts".into(), row_uuid:"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb".into(), op:"upsert".into(), ts_ms:1, origin:"peer".into(), origin_seq:1, payload:Some(json!({"name":"Work","created_at":"2020-01-01","updated_at":"2020-01-01"})) };
        apply_ops(&conn, &[context]).unwrap();
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM pending_transcription_contexts", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        let replay = SyncOp { table:"transcription_receipts".into(), row_uuid:"cccccccc-cccc-4ccc-8ccc-cccccccccccc".into(), op:"upsert".into(), ts_ms:1, origin:"peer".into(), origin_seq:2, payload:Some(receipt) };
        assert!(!apply_ops(&conn, &[replay]).unwrap().deferred);
        assert_eq!(conn.query_row("SELECT total_words FROM transcription_context_daily_stats WHERE context_uuid=(SELECT uuid FROM contexts WHERE is_everywhere=1)", [], |r| r.get::<_, i64>(0)).unwrap(), 5);
    }

    #[test]
    fn synced_provider_overflow_rolls_back() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        conn.execute("INSERT INTO transcriptions(uuid,raw_text,clean_text,words,duration_ms,api_used,created_at) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','a','a',1,1000,'test','2020-01-01 10:00:00')", []).unwrap();
        conn.execute("INSERT INTO api_calls(uuid,transcription_id,model,provider,task,audio_ms,input_chars,output_chars,created_at) SELECT 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb',id,'model','provider','stt',?1,0,0,'2020-01-01 10:00:00' FROM transcriptions", [i64::MAX]).unwrap();
        let call = SyncOp { table:"api_calls".into(), row_uuid:"cccccccc-cccc-4ccc-8ccc-cccccccccccc".into(), op:"upsert".into(), ts_ms:1, origin:"peer".into(), origin_seq:1, payload:Some(json!({"transcription_uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","model":"model","provider":"provider","task":"stt","audio_ms":1,"input_chars":0,"output_chars":0,"created_at":"2020-01-01 10:00:00"})) };
        assert!(apply_ops(&conn, &[call]).is_err());
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM api_calls", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM sync_log WHERE row_uuid='cccccccc-cccc-4ccc-8ccc-cccccccccccc'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn moved_call_waits_for_known_parent_context_deletion() {
        for retained in [false, true] {
            let db = db::open(":memory:").unwrap();
            let conn = db.lock().unwrap();
            conn.execute("INSERT INTO contexts(uuid,name) VALUES ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','Synthetic')", []).unwrap();
            if retained {
                conn.execute("INSERT INTO transcriptions(uuid,raw_text,clean_text,words,duration_ms,api_used,context_id,created_at,activity_day,activity_hour) SELECT 'aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','a','a',5,1000,'test',id,'2020-01-01 10:00:00','2020-01-01',10 FROM contexts WHERE name='Synthetic'", []).unwrap();
            } else {
                crate::commands::settings::import_sync_receipt(&conn, "transcription_receipts", json!({"uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","day":"2020-01-01","hour":10,"context_uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","words":5,"spoken_words":null,"duration_ms":1000})).unwrap();
            }
            let everywhere_id = db::ensure_everywhere_context_conn(&conn).unwrap();
            let everywhere: String = conn.query_row("SELECT uuid FROM contexts WHERE id=?1", [everywhere_id], |r| r.get(0)).unwrap();
            let call = SyncOp { table:"call_receipts".into(), row_uuid:"cccccccc-cccc-4ccc-8ccc-cccccccccccc".into(), op:"upsert".into(), ts_ms:1, origin:"peer".into(), origin_seq:1, payload:Some(json!({"uuid":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","transcription_uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","day":"2020-01-01","context_uuid":everywhere,"model":"model","provider":"provider","task":"stt","audio_ms":0,"input_chars":0,"output_chars":0})) };
            assert!(apply_ops(&conn, &[call.clone()]).unwrap().deferred);
            let deletion = SyncOp { table:"contexts".into(), row_uuid:"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb".into(), op:"delete".into(), ts_ms:i64::MAX, origin:"peer".into(), origin_seq:2, payload:None };
            apply_ops(&conn, &[deletion]).unwrap();
            assert!(!apply_ops(&conn, &[call.clone()]).unwrap().deferred);
            assert!(!apply_ops(&conn, &[call]).unwrap().deferred);
            assert_eq!(conn.query_row("SELECT SUM(calls) FROM provider_daily_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        }
    }

    #[test]
    fn moved_call_before_context_tombstone_retries_after_reconciliation() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        let parent = json!({"uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","day":"2020-01-01","hour":10,"context_uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","words":5,"spoken_words":null,"duration_ms":1000});
        let first = json!({"uuid":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","transcription_uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","day":"2020-01-01","context_uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","model":"model","provider":"provider","task":"stt","audio_ms":0,"input_chars":0,"output_chars":0});
        crate::commands::settings::import_sync_receipt(&conn, "transcription_receipts", parent).unwrap();
        crate::commands::settings::import_sync_receipt(&conn, "call_receipts", first).unwrap();
        let second = SyncOp { table:"call_receipts".into(), row_uuid:"dddddddd-dddd-4ddd-8ddd-dddddddddddd".into(), op:"upsert".into(), ts_ms:1, origin:"peer".into(), origin_seq:1, payload:Some(json!({"uuid":"dddddddd-dddd-4ddd-8ddd-dddddddddddd","transcription_uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","day":"2020-01-01","context_uuid":"eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee","model":"model","provider":"provider","task":"stt","audio_ms":0,"input_chars":0,"output_chars":0})) };
        assert!(apply_ops(&conn, &[second.clone()]).unwrap().deferred);
        conn.execute("INSERT INTO sync_everywhere_aliases VALUES ('eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee')", []).unwrap();
        assert!(apply_ops(&conn, &[second.clone()]).unwrap().deferred);
        let deletion = SyncOp { table:"contexts".into(), row_uuid:"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb".into(), op:"delete".into(), ts_ms:2, origin:"peer".into(), origin_seq:2, payload:None };
        apply_ops(&conn, &[deletion]).unwrap();
        assert!(!apply_ops(&conn, &[second]).unwrap().deferred);
        assert_eq!(conn.query_row("SELECT SUM(calls) FROM provider_daily_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
    }

    #[test]
    fn replayed_everywhere_alias_resolves_existing_pending_activity() {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        let (ops, _, _) = collect_ops(&source.lock().unwrap(), 0, true, 1000, &mut SnapshotProgress::default()).unwrap();
        let everywhere = ops.into_iter().find(|op| op.table == "contexts" && op.payload.as_ref().is_some_and(|p| p.get("is_everywhere") == Some(&json!(true)))).unwrap();
        let conn = dest.lock().unwrap();
        apply_ops(&conn, &[everywhere.clone()]).unwrap();
        conn.execute("DELETE FROM sync_everywhere_aliases WHERE uuid=?1", [&everywhere.row_uuid]).unwrap();
        let receipt = json!({"uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","day":"2020-01-01","hour":10,"context_uuid":everywhere.row_uuid,"words":5,"spoken_words":null,"duration_ms":1000});
        crate::commands::settings::import_sync_receipt(&conn, "transcription_receipts", receipt).unwrap();
        apply_ops(&conn, &[everywhere.clone()]).unwrap();
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM sync_everywhere_aliases WHERE uuid=?1", [&everywhere.row_uuid], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM pending_transcription_contexts", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(conn.query_row("SELECT total_words FROM transcription_context_daily_stats WHERE context_uuid=(SELECT uuid FROM contexts WHERE is_everywhere=1)", [], |r| r.get::<_, i64>(0)).unwrap(), 5);
    }

    #[test]
    fn moved_parent_before_tombstone_retries_without_losing_history() {
        for retained in [false, true] {
            let db = db::open(":memory:").unwrap();
            let conn = db.lock().unwrap();
            let call = json!({"uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","transcription_uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","day":"2020-01-01","context_uuid":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","model":"model","provider":"provider","task":"stt","audio_ms":0,"input_chars":0,"output_chars":0});
            crate::commands::settings::import_sync_receipt(&conn, "call_receipts", call).unwrap();
            let id = db::ensure_everywhere_context_conn(&conn).unwrap();
            let everywhere: String = conn.query_row("SELECT uuid FROM contexts WHERE id=?1", [id], |r| r.get(0)).unwrap();
            let (table,payload) = if retained {
                ("transcriptions", json!({"raw_text":"a","clean_text":"a","words":5,"duration_ms":1000,"api_used":"test","context_uuid":everywhere,"created_at":"2020-01-01 10:00:00","activity_day":"2020-01-01","activity_hour":10}))
            } else {
                ("transcription_receipts", json!({"uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","day":"2020-01-01","hour":10,"context_uuid":everywhere,"words":5,"spoken_words":null,"duration_ms":1000}))
            };
            let parent = SyncOp { table:table.into(), row_uuid:"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb".into(), op:"upsert".into(), ts_ms:1, origin:"peer".into(), origin_seq:1, payload:Some(payload) };
            assert!(apply_ops(&conn, &[parent.clone()]).unwrap().deferred);
            let deletion = SyncOp { table:"contexts".into(), row_uuid:"cccccccc-cccc-4ccc-8ccc-cccccccccccc".into(), op:"delete".into(), ts_ms:2, origin:"peer".into(), origin_seq:2, payload:None };
            apply_ops(&conn, &[deletion]).unwrap();
            assert!(!apply_ops(&conn, &[parent]).unwrap().deferred);
            assert_eq!(conn.query_row("SELECT SUM(total_words) FROM transcription_daily_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 5);
            assert_eq!(conn.query_row("SELECT SUM(calls) FROM provider_daily_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        }
    }

    #[test]
    fn raw_replay_resolves_pending_compacted_history_without_restoring_text() {
        for retention in [None, Some(7)] {
            let db = db::open(":memory:").unwrap();
            let conn = db.lock().unwrap();
            let receipt = json!({"uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","day":"2020-01-01","hour":10,"context_uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","words":5,"spoken_words":null,"duration_ms":1000});
            crate::commands::settings::import_sync_receipt(&conn, "transcription_receipts", receipt).unwrap();
            conn.execute("INSERT INTO contexts(uuid,name) VALUES ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','Recovered')", []).unwrap();
            let op = SyncOp { table:"transcriptions".into(), row_uuid:"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into(), op:"upsert".into(), ts_ms:i64::MAX, origin:"peer".into(), origin_seq:1, payload:Some(json!({"raw_text":"a","clean_text":"a","words":5,"duration_ms":1000,"api_used":"test","context_uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","created_at":"2020-01-01 10:00:00","activity_day":"2020-01-01","activity_hour":10})) };
            apply_ops_with_retention(&conn, &[op.clone()], retention).unwrap();
            apply_ops_with_retention(&conn, &[op], retention).unwrap();
            assert_eq!(conn.query_row("SELECT COUNT(*) FROM transcriptions", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
            assert_eq!(conn.query_row("SELECT COUNT(*) FROM pending_transcription_contexts", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
            assert_eq!(conn.query_row("SELECT total_words FROM transcription_context_daily_stats WHERE context_uuid='bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb'", [], |r| r.get::<_, i64>(0)).unwrap(), 5);
        }
    }

    #[test]
    fn expired_history_and_call_sync_with_missing_context() {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        {
            let conn = source.lock().unwrap();
            conn.execute("INSERT INTO transcriptions(uuid,raw_text,clean_text,words,duration_ms,api_used,created_at) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','a','a',5,1000,'test',datetime('now','-40 days'))", []).unwrap();
            conn.execute("INSERT INTO pending_transcription_contexts VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb')", []).unwrap();
            conn.execute("INSERT INTO api_calls(uuid,transcription_id,model,provider,task,created_at) SELECT 'cccccccc-cccc-4ccc-8ccc-cccccccccccc',id,'model','provider','stt',datetime('now','-40 days') FROM transcriptions", []).unwrap();
        }
        let (ops, _, _) = collect_ops(&source.lock().unwrap(), 0, true, 1000, &mut SnapshotProgress::default()).unwrap();
        let conn = dest.lock().unwrap();
        assert!(!apply_ops_with_retention(&conn, &ops, Some(30)).unwrap().deferred);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM transcription_receipts", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM call_receipts", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(conn.query_row("SELECT SUM(calls) FROM provider_daily_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn sync_parent_resolves_call_only_pending_context_before_pruning() {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        {
            let conn = source.lock().unwrap();
            conn.execute("INSERT INTO contexts(uuid,name) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','Synthetic')", []).unwrap();
            conn.execute("INSERT INTO transcriptions(uuid,raw_text,clean_text,words,duration_ms,api_used,context_id,created_at,activity_day,activity_hour) SELECT 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','a','a',5,1000,'test',id,'2020-01-01 10:00:00','2020-01-01',10 FROM contexts WHERE name='Synthetic'", []).unwrap();
        }
        let call = json!({"uuid":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","transcription_uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","day":"2020-01-01","context_uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","model":"model","provider":"provider","task":"stt","audio_ms":0,"input_chars":0,"output_chars":0});
        {
            let conn = dest.lock().unwrap();
            crate::commands::settings::import_sync_receipt(&conn, "call_receipts", call.clone()).unwrap();
            conn.execute("INSERT INTO contexts(uuid,name) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','Synthetic')", []).unwrap();
        }
        let (ops, _, _) = collect_ops(&source.lock().unwrap(), 0, true, 1000, &mut SnapshotProgress::default()).unwrap();
        let history: Vec<_> = ops.into_iter().filter(|op| op.table == "transcriptions").collect();
        apply_ops(&dest.lock().unwrap(), &history).unwrap();
        db::prune_transcriptions_older_than(&dest, 7).unwrap();
        let conn = dest.lock().unwrap();
        crate::commands::settings::import_sync_receipt(&conn, "call_receipts", call).unwrap();
        assert_eq!(conn.query_row("SELECT total_words FROM transcription_context_daily_stats WHERE context_uuid='aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa'", [], |r| r.get::<_, i64>(0)).unwrap(), 5);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM pending_transcription_contexts", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn compacted_held_calls_do_not_become_sync_deletions() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        let entry = sync_store::LogEntry { seq: 1, table_name: "held_api_calls".into(), row_uuid: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into(), op: "upsert".into(), ts_ms: 1, origin: "peer".into(), origin_seq: 1 };
        assert!(resolve_entry(&conn, entry).unwrap().is_none());
    }

    #[test]
    fn forwarded_history_uses_the_strongest_local_hold() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        conn.execute("INSERT INTO backup_held_history VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa')", []).unwrap();
        conn.execute("INSERT INTO transcriptions(uuid,raw_text,clean_text,words,duration_ms,api_used,created_at) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','a','a',5,1000,'test','2020-01-01 10:00:00')", []).unwrap();
        let entry = sync_store::LogEntry { seq: 1, table_name: "held_hourly_transcriptions".into(), row_uuid: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into(), op: "upsert".into(), ts_ms: 1, origin: "peer".into(), origin_seq: 1 };
        assert_eq!(resolve_entry(&conn, entry).unwrap().unwrap().table, "held_transcriptions");
    }

    #[test]
    fn delayed_context_preserves_hourly_hold_and_checks_provider_overlap() {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        {
            let conn = source.lock().unwrap();
            conn.execute("INSERT INTO contexts(uuid,name) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','Synthetic')", []).unwrap();
            conn.execute("INSERT INTO transcriptions(uuid,raw_text,clean_text,words,duration_ms,api_used,context_id,created_at,activity_day,activity_hour) SELECT 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','a','a',5,1000,'test',id,'2020-01-01 10:00:00','2020-01-01',10 FROM contexts WHERE name='Synthetic'", []).unwrap();
            conn.execute("INSERT INTO backup_held_hourly_receipts VALUES ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb')", []).unwrap();
            conn.execute("INSERT INTO api_calls(uuid,transcription_id,model,provider,task,created_at,activity_day) SELECT 'cccccccc-cccc-4ccc-8ccc-cccccccccccc',id,'model','provider','stt','2020-01-01 10:00:00','2020-01-01' FROM transcriptions", []).unwrap();
        }
        let (ops, _, _) = collect_ops(&source.lock().unwrap(), 0, true, 1000, &mut SnapshotProgress::default()).unwrap();
        let history: Vec<_> = ops.iter().filter(|op| matches!(op.table.as_str(), "held_hourly_transcriptions" | "api_calls")).cloned().collect();
        let contexts: Vec<_> = ops.iter().filter(|op| op.table == "contexts").cloned().collect();
        assert_eq!(history.len(), 2);
        let conn = dest.lock().unwrap();
        assert!(!apply_ops(&conn, &history).unwrap().deferred);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM transcriptions", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        sync_store::set_sync_applying(&conn, true).unwrap();
        conn.execute("INSERT INTO contexts(uuid,name) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','Synthetic')", []).unwrap();
        sync_store::set_sync_applying(&conn, false).unwrap();
        conn.execute("INSERT INTO provider_daily_stats SELECT '2020-01-01',id,'model','provider','stt',1,0,0,0 FROM contexts WHERE name='Synthetic'", []).unwrap();
        apply_ops(&conn, &contexts).unwrap();
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM backup_held_hourly_receipts", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM backup_held_calls", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM pending_transcription_contexts", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn pending_context_survives_retention_and_moves_compacted_usage() {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        source.lock().unwrap().execute("INSERT INTO contexts(uuid,name) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','Synthetic')", []).unwrap();
        {
            let conn = dest.lock().unwrap();
            conn.execute("INSERT INTO transcriptions(uuid,raw_text,clean_text,words,duration_ms,api_used,created_at,activity_day,activity_hour) VALUES ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','a','a',5,1000,'test','2020-01-01 10:00:00','2020-01-01',10)", []).unwrap();
            conn.execute("INSERT INTO pending_transcription_contexts VALUES ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa')", []).unwrap();
            conn.execute("INSERT INTO api_calls(uuid,transcription_id,model,provider,task,created_at,activity_day) SELECT 'cccccccc-cccc-4ccc-8ccc-cccccccccccc',id,'model','provider','stt','2020-01-01 10:00:00','2020-01-01' FROM transcriptions", []).unwrap();
            conn.execute("INSERT INTO api_calls(uuid,transcription_id,model,provider,task,created_at,activity_day) SELECT 'dddddddd-dddd-4ddd-8ddd-dddddddddddd',id,'model','provider','stt','2020-01-01 10:00:00','2020-01-01' FROM transcriptions", []).unwrap();
        }
        db::compact_api_calls_older_than(&dest, 7).unwrap();
        db::prune_transcriptions_older_than(&dest, 7).unwrap();
        let (ops, _, _) = collect_ops(&source.lock().unwrap(), 0, true, 1000, &mut SnapshotProgress::default()).unwrap();
        let contexts: Vec<_> = ops.into_iter().filter(|op| op.table == "contexts").collect();
        let conn = dest.lock().unwrap();
        assert_eq!(conn.query_row("SELECT context_uuid FROM transcription_receipts", [], |r| r.get::<_, String>(0)).unwrap(), "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa");
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM call_receipts WHERE context_uuid='aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa'", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
        assert_eq!(crate::commands::settings::import_sync_receipt(&conn, "transcription_receipts", json!({"uuid":"eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee","day":"2020-01-01","hour":10,"context_uuid":null,"words":7,"spoken_words":null,"duration_ms":1000})).unwrap(), 0);
        assert_eq!(crate::commands::settings::import_sync_receipt(&conn, "call_receipts", json!({"uuid":"ffffffff-ffff-4fff-8fff-ffffffffffff","transcription_uuid":null,"day":"2020-01-01","context_uuid":null,"model":"model","provider":"provider","task":"stt","audio_ms":0,"input_chars":0,"output_chars":0})).unwrap(), 0);
        apply_ops(&conn, &contexts).unwrap();
        assert_eq!(conn.query_row("SELECT total_words FROM transcription_context_daily_stats WHERE context_uuid='aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa'", [], |r| r.get::<_, i64>(0)).unwrap(), 5);
        assert_eq!(conn.query_row("SELECT total_words FROM transcription_hourly_stats WHERE context_id=(SELECT id FROM contexts WHERE name='Synthetic')", [], |r| r.get::<_, i64>(0)).unwrap(), 5);
        assert_eq!(conn.query_row("SELECT calls FROM provider_daily_stats WHERE context_id=(SELECT id FROM contexts WHERE name='Synthetic')", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
        assert_eq!(conn.query_row("SELECT total_words FROM transcription_hourly_stats WHERE context_id=0", [], |r| r.get::<_, i64>(0)).unwrap(), 7);
        assert_eq!(conn.query_row("SELECT calls FROM provider_daily_stats WHERE context_id=0", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM pending_transcription_contexts", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn pending_retained_call_is_not_held_after_sibling_compaction() {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        source.lock().unwrap().execute("INSERT INTO contexts(uuid,name) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','Synthetic')", []).unwrap();
        {
            let conn = dest.lock().unwrap();
            conn.execute("INSERT INTO transcriptions(uuid,raw_text,clean_text,words,duration_ms,api_used,created_at) VALUES ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','a','a',5,1000,'test','2020-01-01 10:00:00')", []).unwrap();
            conn.execute("INSERT INTO pending_transcription_contexts VALUES ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa')", []).unwrap();
            conn.execute("INSERT INTO api_calls(uuid,transcription_id,model,provider,task,created_at,activity_day) SELECT 'cccccccc-cccc-4ccc-8ccc-cccccccccccc',id,'model','provider','stt','2020-01-01 10:00:00','2020-01-01' FROM transcriptions", []).unwrap();
            conn.execute("INSERT INTO api_calls(uuid,transcription_id,model,provider,task,created_at,activity_day) SELECT 'dddddddd-dddd-4ddd-8ddd-dddddddddddd',id,'model','provider','stt','2099-01-01 10:00:00','2020-01-01' FROM transcriptions", []).unwrap();
        }
        db::compact_api_calls_older_than(&dest, 7).unwrap();
        let (ops, _, _) = collect_ops(&source.lock().unwrap(), 0, true, 1000, &mut SnapshotProgress::default()).unwrap();
        let contexts: Vec<_> = ops.into_iter().filter(|op| op.table == "contexts").collect();
        let conn = dest.lock().unwrap();
        apply_ops(&conn, &contexts).unwrap();
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM backup_held_calls", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(conn.query_row("SELECT calls FROM provider_daily_stats WHERE context_id=(SELECT id FROM contexts WHERE name='Synthetic')", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM api_calls", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn held_history_is_excluded_when_best_wpm_is_recomputed() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        conn.execute("INSERT INTO backup_held_history VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa')", []).unwrap();
        conn.execute("INSERT INTO transcriptions(uuid,raw_text,clean_text,words,duration_ms,api_used,created_at) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','a','a',100,1000,'test','2020-01-01 10:00:00'),('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','b','b',2,1000,'test','2020-01-01 10:00:00'),('cccccccc-cccc-4ccc-8ccc-cccccccccccc','c','c',1,1000,'test','2020-01-01 10:00:00')", []).unwrap();
        conn.execute("DELETE FROM transcriptions WHERE uuid='bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb'", []).unwrap();
        let best: f64 = conn.query_row("SELECT best_wpm FROM transcription_daily_stats WHERE day='2020-01-01'", [], |r| r.get(0)).unwrap();
        assert_eq!(best, 60.0);
    }

    #[test]
    fn preupgrade_ambiguous_history_and_calls_sync_as_held() {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        let conn = source.lock().unwrap();
        sync_store::ensure_self_identity(&conn, "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "source").unwrap();
        conn.execute("INSERT INTO transcriptions(uuid,raw_text,clean_text,words,duration_ms,api_used,created_at,activity_day,activity_hour) VALUES ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','a','a',5,1000,'test','2020-01-01 01:00:00','2020-01-01',1)", []).unwrap();
        conn.execute("INSERT INTO api_calls(uuid,transcription_id,model,provider,task,created_at,activity_day) SELECT 'cccccccc-cccc-4ccc-8ccc-cccccccccccc',id,'model','provider','stt','2020-01-01 01:00:00','2020-01-01' FROM transcriptions", []).unwrap();
        conn.execute("INSERT INTO backup_preupgrade_history VALUES ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb')", []).unwrap();
        let (ops, _, _) = collect_ops(&conn, 0, true, 1000, &mut SnapshotProgress::default()).unwrap();
        assert!(ops.iter().any(|op| op.table == "held_transcriptions"));
        assert!(ops.iter().any(|op| op.table == "held_api_calls"));
        drop(conn);
        let conn = dest.lock().unwrap();
        apply_ops(&conn, &ops).unwrap();
        assert_eq!(conn.query_row("SELECT COALESCE(SUM(total_words),0) FROM transcription_daily_stats", [], |r| r.get::<_,i64>(0)).unwrap(), 0);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM backup_held_calls", [], |r| r.get::<_,i64>(0)).unwrap(), 1);
    }

    #[test]
    fn held_history_and_calls_sync_without_inflating_statistics() {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        crate::sync::store::ensure_self_identity(&source.lock().unwrap(), "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "source").unwrap();
        {
            let conn = source.lock().unwrap();
            conn.execute("INSERT INTO backup_held_history VALUES ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb')", []).unwrap();
            conn.execute("INSERT INTO transcriptions(uuid, raw_text, clean_text, words, duration_ms, api_used, created_at) VALUES ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb', 'synthetic', 'synthetic', 5, 1000, 'test', '2020-01-01 12:00:00')", []).unwrap();
            conn.execute("INSERT INTO api_calls(uuid, transcription_id, model, provider, task, created_at) SELECT 'cccccccc-cccc-4ccc-8ccc-cccccccccccc', id, 'model', 'test', 'stt', '2020-01-01 12:00:00' FROM transcriptions", []).unwrap();
            conn.execute("INSERT INTO backup_held_calls VALUES ('cccccccc-cccc-4ccc-8ccc-cccccccccccc')", []).unwrap();
        }
        let (ops, _, done) = collect_ops(&source.lock().unwrap(), 0, true, 1000, &mut SnapshotProgress::default()).unwrap();
        assert!(done);
        assert!(ops.iter().any(|op| op.table == "held_transcriptions"));
        assert!(ops.iter().any(|op| op.table == "held_api_calls"));
        let conn = dest.lock().unwrap();
        apply_ops(&conn, &ops).unwrap();
        apply_ops(&conn, &ops).unwrap();
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM transcriptions", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM api_calls", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(conn.query_row("SELECT COALESCE(SUM(total_words),0) FROM transcription_daily_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        drop(conn);
        let expired = db::open(":memory:").unwrap();
        let conn = expired.lock().unwrap();
        apply_ops_with_retention(&conn, &ops, Some(7)).unwrap();
        assert_eq!(conn.query_row("SELECT counted FROM call_receipts", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(conn.query_row("SELECT COALESCE(SUM(calls),0) FROM provider_daily_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn sync_compacts_incoming_history_outside_destination_retention() {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        crate::sync::store::ensure_self_identity(&source.lock().unwrap(), "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "source").unwrap();
        source.lock().unwrap().execute("INSERT INTO transcriptions(uuid, raw_text, clean_text, words, duration_ms, api_used, created_at) VALUES ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb', 'synthetic', 'synthetic', 5, 1000, 'test', '2020-01-01 12:00:00')", []).unwrap();
        let (ops, _, _) = collect_ops(&source.lock().unwrap(), 0, true, 1000, &mut SnapshotProgress::default()).unwrap();
        let conn = dest.lock().unwrap();
        apply_ops_with_retention(&conn, &ops, Some(7)).unwrap();
        apply_ops_with_retention(&conn, &ops, Some(7)).unwrap();
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM transcriptions", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM transcription_receipts", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(conn.query_row("SELECT SUM(total_words) FROM transcription_daily_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 5);
    }

    #[test]
    fn retained_sync_keeps_legacy_provider_and_hourly_overlaps_uncounted() {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        {
            let conn = source.lock().unwrap();
            conn.execute("INSERT INTO transcriptions(uuid,raw_text,clean_text,words,duration_ms,api_used,created_at,activity_day,activity_hour) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','a','a',5,1000,'test','2020-01-01 10:00:00','2020-01-01',10)", []).unwrap();
            conn.execute("INSERT INTO api_calls(uuid,transcription_id,model,provider,task,created_at,activity_day) SELECT 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb',id,'model','provider','stt','2020-01-01 10:00:00','2020-01-01' FROM transcriptions", []).unwrap();
        }
        {
            let conn = dest.lock().unwrap();
            conn.execute("INSERT INTO transcription_hourly_stats VALUES ('2020-01-01',10,0,5)", []).unwrap();
            conn.execute("INSERT INTO provider_daily_stats VALUES ('2020-01-01',0,'model','provider','stt',1,0,0,0)", []).unwrap();
        }
        let (ops, _, _) = collect_ops(&source.lock().unwrap(), 0, true, 1000, &mut SnapshotProgress::default()).unwrap();
        let conn = dest.lock().unwrap();
        apply_ops(&conn, &ops).unwrap();
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM backup_held_hourly_receipts", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM backup_held_calls", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        assert_eq!(conn.query_row("SELECT total_words FROM transcription_daily_stats WHERE day='2020-01-01'", [], |r| r.get::<_, i64>(0)).unwrap(), 5);
    }

    #[test]
    fn upgrading_a_peer_requests_one_new_snapshot() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        sync_store::upsert_peer(&conn, "peer", "peer", "fingerprint").unwrap();
        sync_store::set_peer_send_position(&conn, "peer", 42, false).unwrap();
        note_receipt_capability(&conn, "peer", false).unwrap();
        assert!(!sync_store::peer_send_position(&conn, "peer").unwrap().1);
        note_receipt_capability(&conn, "peer", true).unwrap();
        assert!(sync_store::peer_send_position(&conn, "peer").unwrap().1);
        sync_store::set_peer_send_position(&conn, "peer", 42, false).unwrap();
        note_receipt_capability(&conn, "peer", true).unwrap();
        assert!(!sync_store::peer_send_position(&conn, "peer").unwrap().1);
    }

    #[test]
    fn compacted_activity_syncs_in_snapshot_and_incremental_exchange() {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        crate::sync::store::ensure_self_identity(&source.lock().unwrap(), "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa", "source").unwrap();
        crate::sync::store::ensure_self_identity(&dest.lock().unwrap(), "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", "dest").unwrap();
        let entry = db::insert_transcription_returning(&source, "one two", "one two", 2, 1000, "test", None, None).unwrap();
        source.lock().unwrap().execute("UPDATE transcriptions SET created_at='2020-01-01 12:00:00' WHERE id=?1", [entry.id]).unwrap();
        db::insert_api_calls(&source, &[db::ApiCall { transcription_id:entry.id, model:"synthetic".into(), provider:"test".into(), task:"stt".into(), audio_ms:1000, input_chars:0, output_chars:1, created_at:"2020-01-01 12:00:00".into() }]).unwrap();
        db::prune_transcriptions_older_than(&source, 7).unwrap();
        let mut progress = SnapshotProgress::default();
        let (ops, _, done) = collect_ops(&source.lock().unwrap(), 0, true, 1000, &mut progress).unwrap();
        assert!(done);
        assert!(ops.iter().any(|op| op.table == "transcription_receipts"));
        assert!(ops.iter().any(|op| op.table == "call_receipts"));
        let conn = dest.lock().unwrap();
        apply_ops(&conn, &ops).unwrap();
        apply_ops(&conn, &ops).unwrap();
        assert_eq!(conn.query_row("SELECT SUM(total_words) FROM transcription_daily_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
        assert_eq!(conn.query_row("SELECT SUM(total_words) FROM transcription_hourly_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
        assert_eq!(conn.query_row("SELECT SUM(calls) FROM provider_daily_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
        drop(conn);
        let (incremental, _, _) = collect_ops(&source.lock().unwrap(), 0, false, 1000, &mut SnapshotProgress::default()).unwrap();
        apply_ops(&dest.lock().unwrap(), &incremental).unwrap();
        assert_eq!(dest.lock().unwrap().query_row("SELECT SUM(total_words) FROM transcription_daily_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
    }

    #[test]
    fn sync_does_not_restore_a_pruned_transcription() {
        let db = db::open(":memory:").unwrap();
        let entry = db::insert_transcription_returning(&db, "synthetic", "synthetic", 1, 1000, "test", None, None).unwrap();
        let (uuid, payload) = {
            let conn = db.lock().unwrap();
            conn.execute("UPDATE transcriptions SET created_at='2020-01-01 12:00:00' WHERE id=?1", [entry.id]).unwrap();
            let uuid: String = conn.query_row("SELECT uuid FROM transcriptions WHERE id=?1", [entry.id], |r| r.get(0)).unwrap();
            let payload = row_payload(&conn, "transcriptions", &uuid).unwrap();
            (uuid, payload)
        };
        db::prune_transcriptions_older_than(&db, 7).unwrap();
        let conn = db.lock().unwrap();
        let op = SyncOp { table:"transcriptions".into(), row_uuid:uuid, op:"upsert".into(), ts_ms:i64::MAX, origin:"peer".into(), origin_seq:1, payload };
        assert!(matches!(apply_transcription_op(&conn, &op).unwrap(), Applied::Skipped));
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM transcriptions", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(conn.query_row("SELECT SUM(total_words) FROM transcription_daily_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn sync_keeps_usage_for_a_call_arriving_after_its_parent_was_pruned() {
        let source = db::open(":memory:").unwrap();
        let dest = db::open(":memory:").unwrap();
        let entry = db::insert_transcription_returning(&source, "synthetic", "synthetic", 1, 1000, "test", None, None).unwrap();
        source.lock().unwrap().execute("UPDATE transcriptions SET created_at='2020-01-01 12:00:00' WHERE id=?1", [entry.id]).unwrap();
        db::insert_api_calls(&source, &[db::ApiCall { transcription_id:entry.id, model:"synthetic".into(), provider:"test".into(), task:"stt".into(), audio_ms:1000, input_chars:0, output_chars:1, created_at:"2020-01-01 12:00:00".into() }]).unwrap();
        let (transcription, call) = {
            let conn = source.lock().unwrap();
            let id: String = conn.query_row("SELECT uuid FROM transcriptions WHERE id=?1", [entry.id], |r| r.get(0)).unwrap();
            let call_id: String = conn.query_row("SELECT uuid FROM api_calls LIMIT 1", [], |r| r.get(0)).unwrap();
            let make_op = |table: &str, uuid: String| SyncOp { table:table.into(), payload:row_payload(&conn, table, &uuid).unwrap(), row_uuid:uuid, op:"upsert".into(), ts_ms:1, origin:"peer".into(), origin_seq:1 };
            (make_op("transcriptions", id), make_op("api_calls", call_id))
        };
        apply_transcription_op(&dest.lock().unwrap(), &transcription).unwrap();
        db::prune_transcriptions_older_than(&dest, 7).unwrap();
        let conn = dest.lock().unwrap();
        assert!(matches!(apply_api_call_op(&conn, &call).unwrap(), Applied::Yes));
        assert!(matches!(apply_api_call_op(&conn, &call).unwrap(), Applied::Skipped));
        assert_eq!(conn.query_row("SELECT SUM(calls) FROM provider_daily_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn sync_defers_calls_until_their_parent_arrives() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        let op = SyncOp { table:"api_calls".into(), row_uuid:"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa".into(), op:"upsert".into(), ts_ms:1, origin:"peer".into(), origin_seq:1, payload:Some(json!({"transcription_uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb", "model":"synthetic", "provider":"test", "task":"stt", "created_at":"2020-01-01 12:00:00"})) };
        assert!(matches!(apply_api_call_op(&conn, &op).unwrap(), Applied::Deferred));
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM call_receipts", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn raw_call_resolves_compacted_parent_context_before_counting() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        let parent = json!({"uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","day":"2020-01-01","hour":10,"context_uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","words":5,"spoken_words":null,"duration_ms":1000});
        let first = json!({"uuid":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","transcription_uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","day":"2020-01-01","context_uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","model":"synthetic","provider":"test","task":"stt","audio_ms":0,"input_chars":0,"output_chars":0});
        crate::commands::settings::import_sync_receipt(&conn, "transcription_receipts", parent.clone()).unwrap();
        crate::commands::settings::import_sync_receipt(&conn, "call_receipts", first).unwrap();
        conn.execute("INSERT INTO contexts(uuid,name) VALUES ('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','Recovered')", []).unwrap();
        let op = SyncOp { table:"api_calls".into(), row_uuid:"dddddddd-dddd-4ddd-8ddd-dddddddddddd".into(), op:"upsert".into(), ts_ms:i64::MAX, origin:"peer".into(), origin_seq:1, payload:Some(json!({"transcription_uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","model":"synthetic","provider":"test","task":"stt","created_at":"2020-01-01 10:00:00","activity_day":"2020-01-01"})) };
        assert!(matches!(apply_api_call_op(&conn, &op).unwrap(), Applied::Yes));
        crate::commands::settings::import_sync_receipt(&conn, "transcription_receipts", parent).unwrap();
        assert_eq!(conn.query_row("SELECT SUM(calls) FROM provider_daily_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM call_receipts WHERE counted=1", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
    }

    #[test]
    fn raw_call_does_not_duplicate_a_retained_uuid() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        conn.execute("INSERT INTO transcriptions(uuid,raw_text,clean_text,words,duration_ms,api_used) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','a','a',1,1000,'test')", []).unwrap();
        conn.execute("INSERT INTO api_calls(uuid,transcription_id,model,provider,task) SELECT 'bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb',id,'synthetic','test','stt' FROM transcriptions", []).unwrap();
        let op = SyncOp { table:"api_calls".into(), row_uuid:"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb".into(), op:"upsert".into(), ts_ms:i64::MAX, origin:"peer".into(), origin_seq:1, payload:Some(json!({"transcription_uuid":null,"model":"synthetic","provider":"test","task":"stt","created_at":"2020-01-01 10:00:00"})) };
        assert!(matches!(apply_api_call_op(&conn, &op).unwrap(), Applied::Skipped));
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM call_receipts", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM api_calls", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn retained_parent_rejects_context_conflicting_with_orphan_call() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        conn.execute("INSERT INTO contexts(uuid,name) VALUES ('aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa','First'),('bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb','Second')", []).unwrap();
        let call = json!({"uuid":"cccccccc-cccc-4ccc-8ccc-cccccccccccc","transcription_uuid":"dddddddd-dddd-4ddd-8ddd-dddddddddddd","day":"2020-01-01","context_uuid":"aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa","model":"model","provider":"provider","task":"stt","audio_ms":0,"input_chars":0,"output_chars":0});
        crate::commands::settings::import_sync_receipt(&conn, "call_receipts", call).unwrap();
        let mut op = SyncOp { table:"transcriptions".into(), row_uuid:"dddddddd-dddd-4ddd-8ddd-dddddddddddd".into(), op:"upsert".into(), ts_ms:i64::MAX, origin:"peer".into(), origin_seq:1, payload:Some(json!({"raw_text":"a","clean_text":"a","words":5,"duration_ms":1000,"api_used":"test","context_uuid":"bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb","created_at":"2020-01-01 10:00:00"})) };
        assert!(matches!(apply_transcription_op(&conn, &op).unwrap(), Applied::Skipped));
        let dependent = SyncOp { table:"api_calls".into(), row_uuid:"eeeeeeee-eeee-4eee-8eee-eeeeeeeeeeee".into(), op:"upsert".into(), ts_ms:i64::MAX, origin:"peer".into(), origin_seq:2, payload:Some(json!({"transcription_uuid":"dddddddd-dddd-4ddd-8ddd-dddddddddddd","model":"model","provider":"provider","task":"stt","created_at":"2020-01-01 10:00:00"})) };
        assert!(!apply_ops(&conn, &[dependent]).unwrap().deferred);
        op.payload.as_mut().unwrap()["context_uuid"] = json!("aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa");
        assert!(matches!(apply_transcription_op(&conn, &op).unwrap(), Applied::Yes));
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM sync_rejected_history", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert_eq!(conn.query_row("SELECT SUM(calls) FROM provider_daily_stats", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
    }

    #[test]
    fn peers_without_nullable_formatting_overrides_are_rejected() {
        let host = crate::sync::tests::TestHost::new("local");
        let mut hello = Hello {
            device_uuid: "peer".into(),
            device_name: "Peer".into(),
            protocol: 2,
            app_version: host.app_version(),
            activity_receipts: false,
            cleanup_cache: false,
            vocabulary_usage: false,
            compressed_frames: false,
            data_version: 0,
            oldest_data_version: 0,
        };
        assert!(check_hello(&hello, "peer", &host).is_err());
        hello.protocol = PROTOCOL_VERSION;
        assert!(check_hello(&hello, "peer", &host).is_ok());
    }

    #[test]
    fn sync_record_payloads_preserve_wire_bytes_and_round_trip() {
        let db = db::open(":memory:").unwrap();
        let conn = db.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO contexts (id, uuid, name, icon, tone, cleanup_intensity, color,
                custom_instructions, contextual_formatting_disabled, paste_in_chunks, pinned_at,
                created_at, updated_at)
             VALUES (2, 'context', 'Work', 'W', 'casual', 'light', '#123456', 'Keep café',
                1, 1, '2026-01-02', '2026-01-01', '2026-01-02');
             INSERT INTO dictionary (id, uuid, term, mistake, auto_learned, correction_count,
                confidence_tier, replacement_confidence, last_seen_at, created_at)
             VALUES (1, 'dictionary', 'café', 'legacy mistake', 1, 7, 'high', 'high', '2026-01-02', '2026-01-01');
             INSERT INTO dictionary_contexts (context_id, dictionary_id) VALUES (2, 1);
             INSERT INTO dictionary_corrections (uuid, dictionary_id, context_id, mistake,
                auto_learned, correction_count, confidence_tier, last_seen_at, created_at)
             VALUES ('correction', 1, 2, 'cafe', 1, 3, 'medium', NULL, '2026-01-01');
             INSERT INTO snippets (id, uuid, trigger, expansion, instructions, use_count, created_at)
             VALUES (1, 'snippet', 'sig', 'Line one\nLine two', 'Keep lines', 4, '2026-01-01');
             INSERT INTO snippet_contexts (context_id, snippet_id) VALUES (2, 1);
             INSERT INTO context_targets (context_id, executable, platform, app_name, developer)
             VALUES (2, 'editor', 'linux', 'Editor', 'Example');
             INSERT INTO context_website_targets (context_id, domain) VALUES (2, 'example.com');
             INSERT INTO context_sub_apps (uuid, context_id, executable, platform, app_name,
                label, icon, title_pattern, match_mode, created_at)
             VALUES ('subapp', 2, 'editor', NULL, 'Editor', 'Work tabs', NULL, 'Work', 'contains', '2026-01-01');
             INSERT INTO transcriptions (id, uuid, context_id, raw_text, clean_text, words,
                spoken_words, duration_ms, api_used, app_name, created_at, activity_day, activity_hour)
             VALUES (1, 'transcription', 2, 'raw café', 'Clean café.', 2, 3, 1234, 'provider/model', NULL, '2026-01-01', '2026-01-01', 0);
             INSERT INTO api_calls (uuid, transcription_id, model, provider, task, audio_ms,
                input_chars, output_chars, created_at, activity_day)
             VALUES ('call', 1, 'model', 'provider', 'cleanup', 1234, 8, 11, '2026-01-01', '2026-01-01');",
        ).unwrap();
        let cases = [
            (
                "dictionary",
                "dictionary",
                json!({
                    "term": "café", "mistake": null, "auto_learned": true,
                    "correction_count": 7, "confidence_tier": "high", "replacement_confidence": "high", "last_seen_at": "2026-01-02",
                    "created_at": "2026-01-01"
                }),
            ),
            (
                "dictionary_corrections",
                "correction",
                json!({
                    "context_uuid": "context", "dictionary_uuid": "dictionary", "dictionary_term": "café",
                    "mistake": "cafe", "auto_learned": true, "correction_count": 3,
                    "confidence_tier": "medium", "last_seen_at": null, "created_at": "2026-01-01"
                }),
            ),
            (
                "snippets",
                "snippet",
                json!({
                    "trigger": "sig", "expansion": "Line one\nLine two", "instructions": "Keep lines",
                    "use_count": 4, "created_at": "2026-01-01"
                }),
            ),
            (
                "contexts",
                "context",
                json!({
                    "name": "Work", "is_everywhere": false, "icon": "W", "tone": "casual",
                    "cleanup_intensity": "light", "color": "#123456", "custom_instructions": "Keep café",
                    "contextual_formatting_disabled": true, "contextual_formatting_override": null, "send_phrase_override": null, "paste_in_chunks": true,
                    "t3_skill_mentions_disabled": false,
                    "pinned_at": "2026-01-02", "created_at": "2026-01-01", "updated_at": "2026-01-02",
                    "targets": [{"executable": "editor", "platform": "linux", "app_name": "Editor", "developer": "Example"}],
                    "websites": ["example.com"], "dictionary_uuids": ["dictionary"],
                    "dictionary_entries": [{"uuid": "dictionary", "term": "café"}], "snippet_uuids": ["snippet"],
                    "vocabulary_membership_dots": true
                }),
            ),
            (
                "context_sub_apps",
                "subapp",
                json!({
                    "executable": "editor", "platform": null, "app_name": "Editor", "label": "Work tabs",
                    "icon": null, "title_pattern": "Work", "match_mode": "contains",
                    "context_uuid": "context", "created_at": "2026-01-01"
                }),
            ),
            (
                "transcriptions",
                "transcription",
                json!({
                    "raw_text": "raw café", "clean_text": "Clean café.", "words": 2, "spoken_words": 3,
                    "duration_ms": 1234, "api_used": "provider/model",
                    "context_uuid": "context", "created_at": "2026-01-01", "activity_day": "2026-01-01", "activity_hour": 0
                }),
            ),
            (
                "api_calls",
                "call",
                json!({
                    "transcription_uuid": "transcription", "model": "model", "provider": "provider",
                    "task": "cleanup", "audio_ms": 1234, "input_chars": 8, "output_chars": 11,
                    "created_at": "2026-01-01", "activity_day": "2026-01-01"
                }),
            ),
        ];
        for (table, uuid, expected) in cases {
            let actual = row_payload(&conn, table, uuid).unwrap().unwrap();
            assert_eq!(
                serde_json::to_vec(&actual).unwrap(),
                serde_json::to_vec(&expected).unwrap(),
                "{table}"
            );
            let op = SyncOp {
                table: table.into(),
                row_uuid: uuid.into(),
                op: "upsert".into(),
                ts_ms: 1,
                origin: "fixture".into(),
                origin_seq: 1,
                payload: Some(actual),
            };
            macro_rules! round_trip {
                ($ty:ty) => {{
                    let row: $ty = op_payload(&op, "missing", "invalid").unwrap();
                    serde_json::to_value(row).unwrap()
                }};
            }
            let decoded = match table {
                "dictionary" => round_trip!(DictionaryRow),
                "dictionary_corrections" => round_trip!(DictionaryCorrectionRow),
                "snippets" => round_trip!(SnippetRow),
                "contexts" => round_trip!(ContextAggregate),
                "context_sub_apps" => round_trip!(SubAppRow),
                "transcriptions" => round_trip!(TranscriptionRow),
                "api_calls" => round_trip!(ApiCallRow),
                _ => unreachable!(),
            };
            assert_eq!(
                serde_json::to_vec(&decoded).unwrap(),
                serde_json::to_vec(&expected).unwrap(),
                "{table} round trip"
            );
            assert!(
                row_payload(&conn, table, "absent").unwrap().is_none(),
                "{table} missing UUID"
            );
        }
        conn.execute("UPDATE transcriptions SET website_domain = 'docs.example.test' WHERE uuid = 'transcription'", []).unwrap();
        let payload = row_payload(&conn, "transcriptions", "transcription").unwrap().unwrap();
        assert_eq!(payload["website_domain"], "docs.example.test");
        let decoded: TranscriptionRow = serde_json::from_value(payload).unwrap();
        assert_eq!(decoded.website_domain.as_deref(), Some("docs.example.test"));
        assert!(row_payload(&conn, "unknown", "dictionary")
            .unwrap()
            .is_none());
    }
}
