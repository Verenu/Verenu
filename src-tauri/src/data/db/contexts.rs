use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::*;

pub const EVERYWHERE_CONTEXT_ID: i64 = 1;

pub const MAX_USER_CONTEXTS: i64 = 200;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Context {
    pub id: i64,
    pub name: String,
    pub is_everywhere: bool,
    pub icon: Option<String>,
    pub tone: Option<String>,
    pub cleanup_intensity: Option<String>,
    pub color: Option<String>,
    pub custom_instructions: Option<String>,
    pub contextual_formatting_disabled: bool,
    #[serde(default)]
    pub paste_in_chunks: bool,
    #[serde(default)]
    pub t3_skill_mentions_disabled: bool,
    /// `None` inherits the global smart-formatting setting, `Some(false)`
    /// explicitly enables it, and `Some(true)` explicitly disables it.
    pub contextual_formatting_override: Option<bool>,
    /// Whether the send phrase works here. `None` follows Everywhere and the setting.
    #[serde(default)]
    pub send_phrase_override: Option<bool>,
    /// `NULL` when unpinned. Pinned contexts sort newest-pin-first in the
    /// sidebar; Everywhere is pinned implicitly by the UI and never sets this.
    pub pinned_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ContextAssignment {
    pub id: i64,
    pub name: String,
    pub is_everywhere: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ContextTarget {
    pub id: i64,
    pub context_id: i64,
    pub executable: String,
    pub app_name: Option<String>,
    pub developer: Option<String>,
    pub platform: Option<String>,
    pub created_at: String,
}

pub fn current_platform_tag() -> Option<&'static str> {
    if cfg!(windows) {
        Some("windows")
    } else if cfg!(target_os = "macos") {
        Some("macos")
    } else if cfg!(target_os = "linux") {
        Some("linux")
    } else {
        None
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ContextWebsiteTarget {
    pub id: i64,
    pub context_id: i64,
    pub domain: String,
    pub created_at: String,
}

const CONTEXT_COLUMNS: &str = "id, name, is_everywhere, icon, tone, cleanup_intensity, color, custom_instructions, contextual_formatting_disabled, pinned_at, created_at, updated_at, paste_in_chunks, t3_skill_mentions_disabled, contextual_formatting_override, send_phrase_override";

fn context_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Context> {
    Ok(Context {
        id: row.get(0)?,
        name: row.get(1)?,
        is_everywhere: row.get::<_, i64>(2)? != 0,
        icon: row.get(3)?,
        tone: row.get(4)?,
        cleanup_intensity: row.get(5)?,
        color: row.get(6)?,
        custom_instructions: row.get(7)?,
        contextual_formatting_disabled: row.get::<_, i64>(8)? != 0,
        paste_in_chunks: row.get::<_, i64>(12)? != 0,
        t3_skill_mentions_disabled: row.get::<_, i64>(13)? != 0,
        pinned_at: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
        contextual_formatting_override: row.get::<_, Option<i64>>(14)?.map(|value| value != 0),
        send_phrase_override: row.get(15)?,
    })
}

fn normalize_context_name(name: &str) -> Result<String> {
    let normalized = require_nonempty_trimmed("Context name", name)?;
    validate_char_limit("Context name", &normalized, CONTEXT_NAME_CHAR_LIMIT)?;
    Ok(normalized)
}

fn normalize_custom_instructions(custom_instructions: Option<&str>) -> Result<Option<String>> {
    let Some(normalized) = normalize_optional_trimmed(custom_instructions) else {
        return Ok(None);
    };
    validate_char_limit(
        "Custom instructions",
        &normalized,
        CONTEXT_CUSTOM_INSTRUCTIONS_CHAR_LIMIT,
    )?;
    Ok(Some(normalized))
}

fn normalize_executable(executable: &str) -> Result<String> {
    let normalized = require_nonempty_trimmed("Executable", executable)?.to_lowercase();
    validate_char_limit("Executable", &normalized, CONTEXT_EXECUTABLE_CHAR_LIMIT)?;
    Ok(normalized)
}

fn normalize_domain(domain: &str) -> Result<String> {
    let trimmed = require_nonempty_trimmed("Website", domain)?.to_lowercase();
    let without_scheme = trimmed.split("://").last().unwrap_or(&trimmed);
    let host = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(without_scheme);
    let host = host.split('@').next_back().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    let normalized = require_nonempty_trimmed("Website", host)?;
    validate_char_limit("Website", &normalized, CONTEXT_DOMAIN_CHAR_LIMIT)?;
    Ok(normalized)
}

pub(crate) fn ensure_everywhere_context_conn(conn: &rusqlite::Connection) -> Result<i64> {
    conn.execute(
        "INSERT OR IGNORE INTO contexts (id, name, is_everywhere) VALUES (?1, 'Everywhere', 1)",
        params![EVERYWHERE_CONTEXT_ID],
    )?;
    conn.query_row(
        "SELECT id FROM contexts WHERE is_everywhere = 1",
        [],
        |row| row.get(0),
    )
    .map_err(Into::into)
}

pub fn everywhere_context_id(db: &Db) -> Result<i64> {
    let conn = lock_conn(db)?;
    ensure_everywhere_context_conn(&conn)
}

pub fn query_contexts(db: &Db) -> Result<Vec<Context>> {
    let conn = lock_conn(db)?;
    query_all(
        &conn,
        &format!("SELECT {CONTEXT_COLUMNS} FROM contexts ORDER BY id ASC"),
        [], context_from_row,
    )
}

/// Whether any group turns the send phrase on.
#[cfg_attr(not(desktop), allow(dead_code))]
pub fn any_context_sends(db: &Db) -> Result<bool> {
    row_exists(&*lock_conn(db)?, "SELECT 1 FROM contexts WHERE send_phrase_override = 1", [])
}

pub fn count_user_contexts(db: &Db) -> Result<i64> {
    count_user_contexts_conn(&*lock_conn(db)?)
}

fn count_user_contexts_conn(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM contexts WHERE is_everywhere = 0", [], |row| row.get(0))?)
}

fn require_context_capacity(conn: &Connection) -> Result<()> {
    if count_user_contexts_conn(conn)? >= MAX_USER_CONTEXTS {
        anyhow::bail!("You've reached the limit of {MAX_USER_CONTEXTS} context groups");
    }
    Ok(())
}

pub fn query_context(db: &Db, context_id: i64) -> Result<Context> {
    let conn = lock_conn(db)?;
    query_context_conn(&conn, context_id)
}

/// Patch settings under the database lock, rejecting changes since the caller's read.
pub fn patch_context_settings_extended(
    db: &Db,
    context_id: i64,
    expected: serde_json::Value,
    patch: serde_json::Value,
) -> Result<Context> {
    let mut conn = lock_conn(db)?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let current = query_context_conn(&tx, context_id)?;
    if serde_json::to_value(&current)? != expected {
        anyhow::bail!("Context changed since it was read; fetch it again before retrying");
    }
    let fields = patch.as_object().ok_or_else(|| anyhow::anyhow!("patch must be an object"))?;
    for key in fields.keys() {
        if !["name", "icon", "tone", "cleanup_intensity", "custom_instructions", "contextual_formatting_override", "paste_in_chunks", "color", "t3_skill_mentions_disabled", "send_phrase_override"].contains(&key.as_str()) {
            anyhow::bail!("Unknown patch field: {key}");
        }
    }
    let string = |key: &str, existing: Option<String>| -> Result<Option<String>> {
        match fields.get(key) {
            None => Ok(existing),
            Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::String(value)) => Ok(Some(value.clone())),
            _ => anyhow::bail!("{key} must be a string or null"),
        }
    };
    let override_value = match fields.get("contextual_formatting_override") {
        None => current.contextual_formatting_override,
        Some(serde_json::Value::Null) => None,
        Some(serde_json::Value::Bool(value)) => Some(*value),
        _ => anyhow::bail!("contextual_formatting_override must be a boolean or null"),
    };
    let paste = match fields.get("paste_in_chunks") {
        None => current.paste_in_chunks,
        Some(serde_json::Value::Bool(value)) => *value,
        _ => anyhow::bail!("paste_in_chunks must be a boolean"),
    };
    let icon = string("icon", current.icon)?;
    let tone = string("tone", current.tone)?;
    let intensity = string("cleanup_intensity", current.cleanup_intensity)?;
    let instructions = string("custom_instructions", current.custom_instructions)?;
    if let Some(name) = fields.get("name") {
        let name = name.as_str().ok_or_else(|| anyhow::anyhow!("name must be a string"))?;
        let name = normalize_context_name(name)?;
        tx.execute("UPDATE contexts SET name = ?2 WHERE id = ?1", params![context_id, name])?;
    }
    if fields.contains_key("color") {
        let color = string("color", None)?;
        tx.execute("UPDATE contexts SET color = ?2 WHERE id = ?1", params![context_id, normalize_optional_trimmed(color.as_deref())])?;
    }
    if let Some(value) = fields.get("t3_skill_mentions_disabled") {
        let value = value.as_bool().ok_or_else(|| anyhow::anyhow!("t3_skill_mentions_disabled must be a boolean"))?;
        tx.execute("UPDATE contexts SET t3_skill_mentions_disabled = ?2 WHERE id = ?1", params![context_id, value])?;
    }
    if let Some(value) = fields.get("send_phrase_override") {
        let value = match value {
            serde_json::Value::Null => None,
            serde_json::Value::Bool(value) => Some(*value),
            _ => anyhow::bail!("send_phrase_override must be a boolean or null"),
        };
        tx.execute("UPDATE contexts SET send_phrase_override = ?2 WHERE id = ?1", params![context_id, value])?;
    }
    update_context_settings_with_override_and_delivery_conn(
        &tx, context_id, icon.as_deref(), tone.as_deref(), intensity.as_deref(),
        instructions.as_deref(), override_value, Some(paste),
    )?;
    let result = query_context_conn(&tx, context_id)?;
    tx.commit()?;
    Ok(result)
}

/// Returns instruction layers in application order: Everywhere first, then
/// the selected group. Empty layers are omitted so callers can join this with
/// snippet and protected instructions without introducing blank prompt gaps.
pub fn query_effective_context_instructions(db: &Db, context_id: i64) -> Result<Option<String>> {
    let conn = lock_conn(db)?;
    let context = query_context_conn(&conn, context_id)?;
    let everywhere_id = ensure_everywhere_context_conn(&conn)?;
    let everywhere_instructions: Option<String> = conn.query_row(
        "SELECT custom_instructions FROM contexts WHERE id = ?1",
        params![everywhere_id],
        |row| row.get(0),
    )?;
    let local_instructions = context.custom_instructions.filter(|_| context_id != everywhere_id);
    let layers: Vec<&str> = [&everywhere_instructions, &local_instructions]
        .into_iter()
        .flatten()
        .map(|instructions| instructions.trim())
        .filter(|instructions| !instructions.is_empty())
        .collect();
    Ok((!layers.is_empty()).then(|| layers.join("\n\n")))
}

fn context_assignment_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ContextAssignment> {
    Ok(ContextAssignment {
        id: row.get(0)?,
        name: row.get(1)?,
        is_everywhere: row.get::<_, i64>(2)? != 0,
    })
}

pub fn query_dictionary_entry_contexts(db: &Db, term: &str) -> Result<Vec<ContextAssignment>> {
    let normalized_term = require_nonempty_trimmed("Term", term)?;
    let conn = lock_conn(db)?;
    query_all(
        &conn,
        "SELECT c.id, c.name, c.is_everywhere
         FROM contexts c
         INNER JOIN dictionary_contexts dc ON dc.context_id = c.id
         INNER JOIN dictionary d ON d.id = dc.dictionary_id
         WHERE d.term = ?1
           AND NOT EXISTS (SELECT 1 FROM vocabulary_expiration_marks m LEFT JOIN vocabulary_expiration_usage u ON u.item_uuid=m.item_uuid WHERE m.item_uuid=d.uuid AND MAX(d.created_at,COALESCE(u.last_used_at,'')) <= m.cutoff)
         ORDER BY c.is_everywhere DESC, c.name COLLATE NOCASE ASC",
        params![normalized_term],
        context_assignment_from_row,
    )
}

pub fn query_snippet_entry_contexts(db: &Db, trigger: &str) -> Result<Vec<ContextAssignment>> {
    let normalized_trigger = require_nonempty_trimmed("Trigger", trigger)?;
    let conn = lock_conn(db)?;
    query_all(
        &conn,
        "SELECT c.id, c.name, c.is_everywhere
         FROM contexts c
         INNER JOIN snippet_contexts sc ON sc.context_id = c.id
         INNER JOIN snippets s ON s.id = sc.snippet_id
         WHERE s.trigger = ?1
         ORDER BY c.is_everywhere DESC, c.name COLLATE NOCASE ASC",
        params![normalized_trigger],
        context_assignment_from_row,
    )
}

pub(super) fn query_context_conn(conn: &rusqlite::Connection, context_id: i64) -> Result<Context> {
    conn.query_row(
        &format!("SELECT {CONTEXT_COLUMNS} FROM contexts WHERE id = ?1"),
        params![context_id],
        context_from_row,
    )
    .map_err(Into::into)
}

#[cfg(test)]
pub fn insert_context_returning(
    db: &Db,
    name: &str,
    icon: Option<&str>,
    tone: Option<&str>,
    cleanup_intensity: Option<&str>,
    custom_instructions: Option<&str>,
    contextual_formatting_disabled: bool,
) -> Result<Context> {
    insert_context_with_delivery(db, name, icon, tone, cleanup_intensity, custom_instructions, contextual_formatting_disabled, false)
}

#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub fn insert_context_with_delivery(
    db: &Db, name: &str, icon: Option<&str>, tone: Option<&str>, cleanup_intensity: Option<&str>,
    custom_instructions: Option<&str>, contextual_formatting_disabled: bool, paste_in_chunks: bool,
) -> Result<Context> {
    insert_context_with_override_and_delivery(db, name, icon, tone, cleanup_intensity, custom_instructions, contextual_formatting_disabled.then_some(true), paste_in_chunks)
}

#[allow(clippy::too_many_arguments)]
pub fn insert_context_with_override_and_delivery(
    db: &Db, name: &str, icon: Option<&str>, tone: Option<&str>, cleanup_intensity: Option<&str>,
    custom_instructions: Option<&str>, contextual_formatting_override: Option<bool>, paste_in_chunks: bool,
) -> Result<Context> {
    let normalized_name = normalize_context_name(name)?;
    if normalized_name.eq_ignore_ascii_case("Everywhere") {
        anyhow::bail!("The Everywhere context already exists");
    }
    let normalized_custom_instructions = normalize_custom_instructions(custom_instructions)?;

    let conn = lock_conn(db)?;
    require_context_capacity(&conn)?;
    conn.execute(
        "INSERT INTO contexts (name, is_everywhere, icon, tone, cleanup_intensity, custom_instructions, contextual_formatting_disabled, paste_in_chunks, contextual_formatting_override) VALUES (?1, 0, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            normalized_name,
            normalize_optional_trimmed(icon),
            normalize_optional_trimmed(tone),
            normalize_optional_trimmed(cleanup_intensity),
            normalized_custom_instructions,
            contextual_formatting_override == Some(true),
            paste_in_chunks,
            contextual_formatting_override,
        ],
    )?;
    let id = conn.last_insert_rowid();
    query_context_conn(&conn, id)
}

/// Ids are never used twice, so a deleted group still counts.
pub(super) fn had_groups_conn(conn: &Connection) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM contexts WHERE is_everywhere = 0)
             OR COALESCE((SELECT seq FROM sqlite_sequence WHERE name = 'contexts'), 0) > ?1",
        params![EVERYWHERE_CONTEXT_ID],
        |row| row.get(0),
    )?)
}

#[derive(Debug, Deserialize)]
pub struct SuggestedGroup {
    pub name: String,
    pub icon: String,
    pub tone: String,
    pub cleanup_intensity: String,
    pub custom_instructions: String,
    pub apps: Vec<SuggestedApp>,
    pub websites: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct SuggestedApp {
    pub executable: String,
    pub name: String,
}

/// Adds all suggested groups or none, and returns their ids. `None` when a group exists or existed
/// by now, such as one that just synced, so a suggestion never takes an app or website from it.
pub fn insert_suggested_groups(db: &Db, groups: &[SuggestedGroup]) -> Result<Option<Vec<i64>>> {
    let mut conn = lock_conn(db)?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if had_groups_conn(&tx)? {
        return Ok(None);
    }
    let mut ids = Vec::with_capacity(groups.len());
    for group in groups {
        tx.execute("INSERT INTO contexts (name, is_everywhere) VALUES (?1, 0)", params![normalize_context_name(&group.name)?])?;
        let id = tx.last_insert_rowid();
        update_context_settings_with_override_and_delivery_conn(
            &tx, id, Some(&group.icon), Some(&group.tone), Some(&group.cleanup_intensity), Some(&group.custom_instructions), None, None,
        )?;
        for app in &group.apps {
            tx.execute(
                "INSERT INTO context_targets (context_id, executable, app_name, platform) VALUES (?1, ?2, ?3, ?4)",
                params![id, normalize_executable(&app.executable)?, normalize_optional_trimmed(Some(&app.name)), current_platform_tag()],
            )?;
        }
        for website in &group.websites {
            tx.execute("INSERT INTO context_website_targets (context_id, domain) VALUES (?1, ?2)", params![id, normalize_domain(website)?])?;
        }
        // Of two groups with one name, sync keeps the newer. A group someone made on another device
        // has to win over a suggestion, so this counts as old until the person changes it.
        tx.execute("UPDATE sync_log SET ts_ms = 1 WHERE table_name = 'contexts' AND row_uuid = (SELECT uuid FROM contexts WHERE id = ?1)", params![id])?;
        ids.push(id);
    }
    tx.commit()?;
    Ok(Some(ids))
}

fn duplicate_context_name(conn: &Connection, source_name: &str) -> Result<String> {
    for copy_number in 1..10_000 {
        let suffix = if copy_number == 1 {
            " copy".to_string()
        } else {
            format!(" copy {copy_number}")
        };
        let base_len = CONTEXT_NAME_CHAR_LIMIT.saturating_sub(suffix.chars().count());
        let base: String = source_name.chars().take(base_len).collect();
        let candidate = format!("{}{suffix}", base.trim_end());
        if !row_exists(conn, "SELECT 1 FROM contexts WHERE name = ?1", [&candidate])? {
            return Ok(candidate);
        }
    }
    anyhow::bail!("Could not find an available name for the duplicated context")
}

pub fn duplicate_context(db: &Db, context_id: i64) -> Result<Context> {
    let mut conn = lock_conn(db)?;
    let tx = conn.transaction()?;
    let source = query_context_conn(&tx, context_id)?;
    if source.is_everywhere {
        anyhow::bail!("The Everywhere context cannot be duplicated");
    }

    require_context_capacity(&tx)?;

    let name = duplicate_context_name(&tx, &source.name)?;
    tx.execute(
        "INSERT INTO contexts (
           name, is_everywhere, icon, tone, cleanup_intensity, color,
           custom_instructions, contextual_formatting_disabled, paste_in_chunks, t3_skill_mentions_disabled, contextual_formatting_override, send_phrase_override
         ) VALUES (?1, 0, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            name,
            source.icon,
            source.tone,
            source.cleanup_intensity,
            source.color,
            source.custom_instructions,
            source.contextual_formatting_disabled,
            source.paste_in_chunks,
            source.t3_skill_mentions_disabled,
            source.contextual_formatting_override,
            source.send_phrase_override,
        ],
    )?;
    let duplicate_id = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO dictionary_contexts (context_id, dictionary_id)
         SELECT ?1, dictionary_id FROM dictionary_contexts WHERE context_id = ?2",
        params![duplicate_id, context_id],
    )?;
    tx.execute(
        "INSERT INTO snippet_contexts (context_id, snippet_id)
         SELECT ?1, snippet_id FROM snippet_contexts WHERE context_id = ?2",
        params![duplicate_id, context_id],
    )?;
    tx.commit()?;
    query_context_conn(&conn, duplicate_id)
}

pub fn update_context(db: &Db, context_id: i64, name: &str) -> Result<()> {
    let normalized_name = normalize_context_name(name)?;
    let conn = lock_conn(db)?;
    let changed = conn.execute(
        "UPDATE contexts SET name = ?2, updated_at = datetime('now') WHERE id = ?1",
        params![context_id, normalized_name],
    )?;
    require_row_changed(changed, "Context", context_id)
}

pub fn save_context_if_unchanged(db: &Db, original: Context, updated: Context) -> Result<Context> {
    let name = normalize_context_name(&updated.name)?;
    let instructions = normalize_custom_instructions(updated.custom_instructions.as_deref())?;
    let mut conn = lock_conn(db)?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let current = query_context_conn(&tx, original.id)?;
    if original.id != updated.id || current.name != original.name || current.icon != original.icon
        || current.tone != original.tone || current.cleanup_intensity != original.cleanup_intensity
        || current.color != original.color || current.custom_instructions != original.custom_instructions
        || current.contextual_formatting_override != original.contextual_formatting_override
        || current.paste_in_chunks != original.paste_in_chunks
        || current.t3_skill_mentions_disabled != original.t3_skill_mentions_disabled
        || current.send_phrase_override != original.send_phrase_override {
        anyhow::bail!("This context changed while you were editing. Close and reopen it to see the latest changes.");
    }
    tx.execute(
        "UPDATE contexts SET name = ?2, icon = ?3, tone = ?4, cleanup_intensity = ?5, color = ?6, custom_instructions = ?7, contextual_formatting_disabled = ?8, contextual_formatting_override = ?9, paste_in_chunks = ?10, t3_skill_mentions_disabled = ?11, send_phrase_override = ?12, updated_at = datetime('now') WHERE id = ?1",
        params![original.id, name, normalize_optional_trimmed(updated.icon.as_deref()), normalize_optional_trimmed(updated.tone.as_deref()), normalize_optional_trimmed(updated.cleanup_intensity.as_deref()), normalize_optional_trimmed(updated.color.as_deref()), instructions, updated.contextual_formatting_override == Some(true), updated.contextual_formatting_override, updated.paste_in_chunks, updated.t3_skill_mentions_disabled, updated.send_phrase_override],
    )?;
    let result = query_context_conn(&tx, original.id)?;
    tx.commit()?;
    Ok(result)
}

#[cfg(test)]
pub fn update_context_settings(
    db: &Db, context_id: i64, icon: Option<&str>, tone: Option<&str>, cleanup_intensity: Option<&str>,
    custom_instructions: Option<&str>, contextual_formatting_disabled: bool,
) -> Result<()> {
    update_context_settings_with_override_and_delivery(db, context_id, icon, tone, cleanup_intensity, custom_instructions, contextual_formatting_disabled.then_some(true), None)
}

#[allow(clippy::too_many_arguments)]
pub fn update_context_settings_with_override_and_delivery(
    db: &Db, context_id: i64, icon: Option<&str>, tone: Option<&str>, cleanup_intensity: Option<&str>,
    custom_instructions: Option<&str>, contextual_formatting_override: Option<bool>, paste_in_chunks: Option<bool>,
) -> Result<()> {
    let conn = lock_conn(db)?;
    update_context_settings_with_override_and_delivery_conn(&conn, context_id, icon, tone, cleanup_intensity, custom_instructions, contextual_formatting_override, paste_in_chunks)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn update_context_settings_with_override_and_delivery_conn(
    conn: &rusqlite::Connection, context_id: i64, icon: Option<&str>, tone: Option<&str>, cleanup_intensity: Option<&str>,
    custom_instructions: Option<&str>, contextual_formatting_override: Option<bool>, paste_in_chunks: Option<bool>,
) -> Result<()> {
    let normalized_custom_instructions = normalize_custom_instructions(custom_instructions)?;
    let changed = conn.execute(
        "UPDATE contexts SET icon = ?2, tone = ?3, cleanup_intensity = ?4, custom_instructions = ?5, contextual_formatting_disabled = ?6, paste_in_chunks = COALESCE(?7, paste_in_chunks), contextual_formatting_override = ?8, updated_at = datetime('now') WHERE id = ?1",
        params![
            context_id,
            normalize_optional_trimmed(icon),
            normalize_optional_trimmed(tone),
            normalize_optional_trimmed(cleanup_intensity),
            normalized_custom_instructions,
            contextual_formatting_override == Some(true),
            paste_in_chunks,
            contextual_formatting_override,
        ],
    )?;
    require_row_changed(changed, "Context", context_id)
}

// An omitted field is unchanged; an explicit null clears a nullable override.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ContextSettingsPatch {
    #[serde(default, deserialize_with = "present_nullable")]
    pub icon: Option<Option<String>>,
    #[serde(default, deserialize_with = "present_nullable")]
    pub tone: Option<Option<String>>,
    #[serde(default, deserialize_with = "present_nullable")]
    pub cleanup_intensity: Option<Option<String>>,
    #[serde(default, deserialize_with = "present_nullable")]
    pub custom_instructions: Option<Option<String>>,
    #[serde(default, deserialize_with = "present_nullable")]
    pub contextual_formatting_override: Option<Option<bool>>,
    #[serde(default, deserialize_with = "present_nullable")]
    pub send_phrase_override: Option<Option<bool>>,
    #[serde(default, deserialize_with = "present_value")]
    pub paste_in_chunks: Option<bool>,
}

pub(crate) fn present_nullable<'de, D, T>(deserializer: D) -> std::result::Result<Option<Option<T>>, D::Error>
where D: serde::Deserializer<'de>, T: Deserialize<'de> {
    Option::<T>::deserialize(deserializer).map(Some)
}

fn present_value<'de, D, T>(deserializer: D) -> std::result::Result<Option<T>, D::Error>
where D: serde::Deserializer<'de>, T: Deserialize<'de> {
    T::deserialize(deserializer).map(Some)
}

#[cfg(test)]
pub fn patch_context_settings(db: &Db, context_id: i64, patch: ContextSettingsPatch) -> Result<Context> {
    patch_context_settings_inner(db, context_id, patch, None)
}

pub fn patch_context_settings_if_unchanged(db: &Db, context_id: i64, patch: ContextSettingsPatch, expected: Context) -> Result<Context> {
    patch_context_settings_inner(db, context_id, patch, Some(expected))
}

fn patch_context_settings_inner(db: &Db, context_id: i64, patch: ContextSettingsPatch, expected: Option<Context>) -> Result<Context> {
    if patch.icon.is_none() && patch.tone.is_none() && patch.cleanup_intensity.is_none()
        && patch.custom_instructions.is_none() && patch.contextual_formatting_override.is_none()
        && patch.paste_in_chunks.is_none() && patch.send_phrase_override.is_none() {
        anyhow::bail!("Provide at least one Context setting to update");
    }
    let mut conn = lock_conn(db)?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let current = query_context_conn(&tx, context_id)?;
    if let Some(expected) = expected {
        if expected.id != context_id
            || (patch.icon.is_some() && current.icon != expected.icon)
            || (patch.tone.is_some() && current.tone != expected.tone)
            || (patch.cleanup_intensity.is_some() && current.cleanup_intensity != expected.cleanup_intensity)
            || (patch.custom_instructions.is_some() && current.custom_instructions != expected.custom_instructions)
            || (patch.contextual_formatting_override.is_some() && current.contextual_formatting_override != expected.contextual_formatting_override)
            || (patch.paste_in_chunks.is_some() && current.paste_in_chunks != expected.paste_in_chunks)
            || (patch.send_phrase_override.is_some() && current.send_phrase_override != expected.send_phrase_override) {
            anyhow::bail!("This context changed while you were editing. Close and reopen it to see the latest changes.");
        }
    }
    let icon = match patch.icon { Some(value) => normalize_optional_trimmed(value.as_deref()), None => current.icon };
    let tone = match patch.tone { Some(value) => normalize_optional_trimmed(value.as_deref()), None => current.tone };
    let intensity = match patch.cleanup_intensity { Some(value) => normalize_optional_trimmed(value.as_deref()), None => current.cleanup_intensity };
    let instructions = match patch.custom_instructions { Some(value) => normalize_custom_instructions(value.as_deref())?, None => current.custom_instructions };
    let formatting = patch.contextual_formatting_override.unwrap_or(current.contextual_formatting_override);
    let paste = patch.paste_in_chunks.unwrap_or(current.paste_in_chunks);
    let send = patch.send_phrase_override.unwrap_or(current.send_phrase_override);
    tx.execute(
        "UPDATE contexts SET icon = ?2, tone = ?3, cleanup_intensity = ?4, custom_instructions = ?5, contextual_formatting_disabled = ?6, paste_in_chunks = ?7, contextual_formatting_override = ?8, send_phrase_override = ?9, updated_at = datetime('now') WHERE id = ?1",
        params![context_id, icon, tone, intensity, instructions, formatting == Some(true), paste, formatting, send],
    )?;
    let updated = query_context_conn(&tx, context_id)?;
    tx.commit()?;
    Ok(updated)
}

pub fn update_context_t3_skill_mentions(db: &Db, context_id: i64, enabled: bool) -> Result<()> {
    let conn = lock_conn(db)?;
    let changed = conn.execute(
        "UPDATE contexts SET t3_skill_mentions_disabled = ?2, updated_at = datetime('now') WHERE id = ?1",
        params![context_id, !enabled],
    )?;
    require_row_changed(changed, "Context", context_id)
}

#[cfg(test)]
pub fn update_context_paste_in_chunks(db: &Db, context_id: i64, enabled: bool) -> Result<()> {
    let conn = lock_conn(db)?;
    let changed = conn.execute(
        "UPDATE contexts SET paste_in_chunks = ?2, updated_at = datetime('now') WHERE id = ?1",
        params![context_id, enabled],
    )?;
    require_row_changed(changed, "Context", context_id)
}

pub fn update_context_color(db: &Db, context_id: i64, color: Option<&str>) -> Result<()> {
    let conn = lock_conn(db)?;
    let changed = conn.execute(
        "UPDATE contexts SET color = ?2, updated_at = datetime('now') WHERE id = ?1",
        params![context_id, normalize_optional_trimmed(color)],
    )?;
    require_row_changed(changed, "Context", context_id)
}

pub fn set_context_pinned(db: &Db, context_id: i64, pinned: bool) -> Result<()> {
    let conn = lock_conn(db)?;
    let changed = conn.execute(
        "UPDATE contexts SET pinned_at = CASE WHEN ?2 THEN datetime('now') ELSE NULL END WHERE id = ?1",
        params![context_id, pinned],
    )?;
    require_row_changed(changed, "Context", context_id)
}

pub fn set_context_pinned_if_unchanged(db: &Db, context_id: i64, pinned: bool, expected: Option<String>) -> Result<()> {
    let mut conn = lock_conn(db)?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if query_context_conn(&tx, context_id)?.pinned_at != expected {
        anyhow::bail!("This context changed while you were editing. Close and reopen it to see the latest changes.");
    }
    tx.execute("UPDATE contexts SET pinned_at = CASE WHEN ?2 THEN datetime('now') ELSE NULL END WHERE id = ?1", params![context_id, pinned])?;
    tx.commit()?;
    Ok(())
}

pub fn delete_context(db: &Db, context_id: i64) -> Result<()> {
    let conn = lock_conn(db)?;
    let context = query_context_conn(&conn, context_id)?;
    if context.is_everywhere {
        anyhow::bail!("The Everywhere context cannot be deleted");
    }
    delete_context_conn(&conn, context_id)
}

pub fn delete_context_conn(conn: &Connection, context_id: i64) -> Result<()> {
    conn.execute_batch("SAVEPOINT delete_context")?;
    let result = delete_context_contents(conn, context_id);
    conn.execute_batch(if result.is_ok() {
        "RELEASE delete_context"
    } else {
        "ROLLBACK TO delete_context; RELEASE delete_context"
    })?;
    result
}

fn delete_context_contents(tx: &Connection, context_id: i64) -> Result<()> {
    let everywhere_id = ensure_everywhere_context_conn(tx)?;
    move_dictionary_corrections_conn(tx, context_id, everywhere_id)?;
    for sql in [
        "DELETE FROM pending_corrections WHERE context_id = ?1",
        "DELETE FROM auto_learn_candidates WHERE context_id = ?1",
    ] {
        tx.execute(sql, params![context_id])?;
    }
    tx.execute(
        "INSERT OR IGNORE INTO dictionary_contexts (context_id, dictionary_id)
         SELECT ?1, dictionary_id FROM dictionary_contexts WHERE context_id = ?2",
        params![everywhere_id, context_id],
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO snippet_contexts (context_id, snippet_id)
         SELECT ?1, snippet_id FROM snippet_contexts WHERE context_id = ?2",
        params![everywhere_id, context_id],
    )?;
    let uuid = |id: i64| tx.query_row("SELECT uuid FROM contexts WHERE id = ?1", [id], |r| r.get::<_, String>(0));
    let everywhere_uuid = uuid(everywhere_id)?;
    let deleted_uuid = uuid(context_id)?;
    resolve_pending_contexts(tx, &deleted_uuid, context_id, &deleted_uuid)?;
    tx.execute(
        "UPDATE transcriptions SET context_id = ?1 WHERE context_id = ?2",
        params![everywhere_id, context_id],
    )?;
    tx.execute("UPDATE transcription_receipts SET context_uuid = ?1 WHERE context_uuid = ?2", params![everywhere_uuid, deleted_uuid])?;
    tx.execute("UPDATE call_receipts SET context_uuid = ?1 WHERE context_uuid = ?2", params![everywhere_uuid, deleted_uuid])?;
    tx.execute("UPDATE backup_context_event_sources SET local_uuid=?1 WHERE local_uuid=?2", params![everywhere_uuid,deleted_uuid])?;
    tx.execute("UPDATE backup_context_aliases SET local_uuid=?1 WHERE local_uuid=?2", params![everywhere_uuid,deleted_uuid])?;
    tx.execute(
        "INSERT INTO transcription_context_daily_stats
           (day, context_uuid, total_words, total_transcriptions, speaking_ms, wpm_sum, wpm_count, best_wpm)
         SELECT day, ?1, total_words, total_transcriptions, speaking_ms, wpm_sum, wpm_count, best_wpm
           FROM transcription_context_daily_stats
          WHERE context_uuid = ?2
         ON CONFLICT(day, context_uuid) DO UPDATE SET
           total_words = total_words + excluded.total_words,
           total_transcriptions = total_transcriptions + excluded.total_transcriptions,
           speaking_ms = speaking_ms + excluded.speaking_ms,
           wpm_sum = wpm_sum + excluded.wpm_sum,
           wpm_count = wpm_count + excluded.wpm_count,
           best_wpm = MAX(best_wpm, excluded.best_wpm)",
        params![everywhere_uuid, deleted_uuid],
    )?;
    tx.execute(
        "DELETE FROM transcription_context_daily_stats WHERE context_uuid = ?1",
        params![deleted_uuid],
    )?;
    tx.execute(
        "INSERT INTO transcription_hourly_stats (day, hour, context_id, total_words)
         SELECT day, hour, ?1, SUM(total_words)
           FROM transcription_hourly_stats
          WHERE context_id = ?2
          GROUP BY day, hour
         ON CONFLICT(day, hour, context_id) DO UPDATE
           SET total_words = total_words + excluded.total_words",
        params![everywhere_id, context_id],
    )?;
    tx.execute(
        "INSERT INTO provider_daily_stats
           (day, context_id, model, provider, task, calls, audio_ms, input_chars, output_chars)
         SELECT day, ?1, model, provider, task, SUM(calls), SUM(audio_ms), SUM(input_chars), SUM(output_chars)
           FROM provider_daily_stats
          WHERE context_id = ?2
          GROUP BY day, model, provider, task
         ON CONFLICT(day, context_id, model, provider, task) DO UPDATE SET
           calls = calls + excluded.calls,
           audio_ms = audio_ms + excluded.audio_ms,
           input_chars = input_chars + excluded.input_chars,
           output_chars = output_chars + excluded.output_chars",
        params![everywhere_id, context_id],
    )?;
    for sql in [
        "DELETE FROM transcription_hourly_stats WHERE context_id = ?1",
        "DELETE FROM provider_daily_stats WHERE context_id = ?1",
        "DELETE FROM context_targets WHERE context_id = ?1",
        "DELETE FROM context_website_targets WHERE context_id = ?1",
        "DELETE FROM dictionary_contexts WHERE context_id = ?1",
        "DELETE FROM snippet_contexts WHERE context_id = ?1",
    ] {
        tx.execute(sql, params![context_id])?;
    }
    let changed = tx.execute("DELETE FROM contexts WHERE id = ?1", params![context_id])?;
    require_row_changed(changed, "Context", context_id)
}

fn context_target_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ContextTarget> {
    Ok(ContextTarget {
        id: row.get(0)?,
        context_id: row.get(1)?,
        executable: row.get(2)?,
        app_name: row.get(3)?,
        developer: row.get(4)?,
        platform: row.get(5)?,
        created_at: row.get(6)?,
    })
}

pub fn query_context_targets(db: &Db, context_id: Option<i64>) -> Result<Vec<ContextTarget>> {
    let conn = lock_conn(db)?;
    query_all(
        &conn,
        "SELECT id, context_id, executable, app_name, developer, platform, created_at
         FROM context_targets
         WHERE (?1 IS NULL OR context_id = ?1)
           AND (?2 IS NULL OR platform IS NULL OR platform = ?2)
           AND executable NOT LIKE '?::%'
         ORDER BY executable COLLATE NOCASE ASC",
        params![context_id, current_platform_tag()],
        context_target_from_row,
    )
}

#[cfg(test)]
pub fn assign_context_target(db: &Db, context_id: i64, executable: &str) -> Result<ContextTarget> {
    assign_context_target_with_metadata(db, context_id, executable, None, None)
}

pub fn assign_context_target_with_metadata(
    db: &Db,
    context_id: i64,
    executable: &str,
    app_name: Option<&str>,
    developer: Option<&str>,
) -> Result<ContextTarget> {
    let normalized_executable = normalize_executable(executable)?;
    let normalized_app_name = normalize_optional_trimmed(app_name);
    let normalized_developer = normalize_optional_trimmed(developer);
    let mut conn = lock_conn(db)?;
    let context = query_context_conn(&conn, context_id)?;
    if context.is_everywhere {
        anyhow::bail!("The Everywhere context cannot have executable targets");
    }

    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO context_targets (context_id, executable, app_name, developer, platform) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(executable) DO UPDATE SET context_id = excluded.context_id, app_name = excluded.app_name, developer = excluded.developer, platform = excluded.platform",
        params![
            context_id,
            normalized_executable,
            normalized_app_name,
            normalized_developer,
            current_platform_tag()
        ],
    )?;
    let target = tx.query_row(
        "SELECT id, context_id, executable, app_name, developer, platform, created_at
         FROM context_targets WHERE executable = ?1",
        params![normalized_executable],
        context_target_from_row,
    )?;
    tx.commit()?;
    Ok(target)
}

pub fn reconcile_context_targets(
    db: &Db,
    installed_apps: &[crate::system::apps::InstalledApp],
) -> Result<bool> {
    let conn = lock_conn(db)?;
    let current_platform = current_platform_tag();
    let targets = query_all(
        &conn,
        "SELECT id, context_id, executable, app_name, developer, platform, created_at
         FROM context_targets
         WHERE platform IS NULL OR platform = ?1",
        params![current_platform],
        context_target_from_row,
    )?;
    let mut changed = false;

    for ContextTarget { id, executable, app_name, developer, platform, .. } in targets {
        if executable.starts_with("?::") {
            continue;
        }
        let exact = installed_apps
            .iter()
            .find(|app| app.exe.trim().eq_ignore_ascii_case(executable.trim()));
        let candidate = exact.or_else(|| {
            crate::system::apps::closest_installed_app(
                &executable,
                app_name.as_deref(),
                developer.as_deref(),
                installed_apps,
            )
        });
        let Some(candidate) = candidate else { continue };
        if exact.is_none() && candidate.exe.eq_ignore_ascii_case(&executable) {
            continue;
        }
        let next_executable = if exact.is_some() {
            executable.clone()
        } else {
            candidate.exe.trim().to_lowercase()
        };
        if row_exists(
            &conn,
            "SELECT 1 FROM context_targets WHERE executable = ?1 AND id <> ?2",
            params![next_executable, id],
        )? {
            continue;
        }
        let next_app_name = normalize_optional_trimmed(Some(candidate.name.as_str()));
        let next_developer = normalize_optional_trimmed(candidate.developer.as_deref());
        let next_platform = platform.clone().or(current_platform.map(str::to_string));
        if next_executable == executable
            && next_app_name == app_name
            && next_developer == developer
            && next_platform == platform
        {
            continue;
        }
        let updated = conn.execute(
            "UPDATE context_targets
             SET executable = ?1, app_name = ?2, developer = ?3, platform = ?4
             WHERE id = ?5",
            params![
                next_executable,
                next_app_name,
                next_developer,
                next_platform,
                id
            ],
        )?;
        changed |= updated > 0;
    }
    Ok(changed)
}

pub fn remove_context_target(db: &Db, context_id: i64, executable: &str) -> Result<()> {
    let normalized_executable = normalize_executable(executable)?;
    let conn = lock_conn(db)?;
    let changed = conn.execute(
        "DELETE FROM context_targets WHERE context_id = ?1 AND executable = ?2",
        params![context_id, normalized_executable],
    )?;
    require_row_changed(changed, "Context target", context_id)
}

fn context_website_target_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<ContextWebsiteTarget> {
    Ok(ContextWebsiteTarget {
        id: row.get(0)?,
        context_id: row.get(1)?,
        domain: row.get(2)?,
        created_at: row.get(3)?,
    })
}

pub fn query_context_website_targets(
    db: &Db,
    context_id: Option<i64>,
) -> Result<Vec<ContextWebsiteTarget>> {
    let conn = lock_conn(db)?;
    query_all(
        &conn,
        "SELECT id, context_id, domain, created_at
         FROM context_website_targets
         WHERE (?1 IS NULL OR context_id = ?1)
         ORDER BY domain COLLATE NOCASE ASC",
        params![context_id],
        context_website_target_from_row,
    )
}

pub fn assign_context_website(
    db: &Db,
    context_id: i64,
    domain: &str,
) -> Result<ContextWebsiteTarget> {
    let normalized_domain = normalize_domain(domain)?;
    let mut conn = lock_conn(db)?;
    let context = query_context_conn(&conn, context_id)?;
    if context.is_everywhere {
        anyhow::bail!("The Everywhere context cannot have website targets");
    }

    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO context_website_targets (context_id, domain) VALUES (?1, ?2)
         ON CONFLICT(domain) DO UPDATE SET context_id = excluded.context_id",
        params![context_id, normalized_domain],
    )?;
    let target = tx.query_row(
        "SELECT id, context_id, domain, created_at
         FROM context_website_targets WHERE domain = ?1",
        params![normalized_domain],
        context_website_target_from_row,
    )?;
    tx.commit()?;
    Ok(target)
}

pub fn remove_context_website(db: &Db, context_id: i64, domain: &str) -> Result<()> {
    let normalized_domain = normalize_domain(domain)?;
    let conn = lock_conn(db)?;
    let changed = conn.execute(
        "DELETE FROM context_website_targets WHERE context_id = ?1 AND domain = ?2",
        params![context_id, normalized_domain],
    )?;
    require_row_changed(changed, "Context website", context_id)
}

#[cfg(any(feature = "dev-session", test))]
pub fn resolve_context_for_target(
    db: &Db,
    executable: &str,
    domain: Option<&str>,
) -> Result<Context> {
    resolve_context_with_sub_app(db, executable, domain, None).map(|(context, _)| context)
}

pub fn resolve_context_with_sub_app(
    db: &Db,
    executable: &str,
    domain: Option<&str>,
    window_title: Option<&str>,
) -> Result<(Context, Option<ContextSubApp>)> {
    let conn = lock_conn(db)?;
    if let Some(sub_app) = window_title
        .map(|title| resolve_sub_app_conn(&conn, executable, title))
        .transpose()?
        .flatten()
    {
        if let Some(context_id) = sub_app.context_id {
            let context = query_context_conn(&conn, context_id)?;
            return Ok((context, Some(sub_app)));
        }
    }
    resolve_context_without_sub_app_conn(&conn, executable, domain).map(|context| (context, None))
}

fn resolve_context_without_sub_app_conn(
    conn: &rusqlite::Connection,
    executable: &str,
    domain: Option<&str>,
) -> Result<Context> {
    let everywhere_id = ensure_everywhere_context_conn(conn)?;
    let normalized_executable = executable.trim().to_lowercase();
    let normalized_domain = domain
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(str::to_lowercase);

    if let Some(domain) = &normalized_domain {
        let context_id: Option<i64> = conn
            .query_row(
                "SELECT context_id FROM context_website_targets WHERE domain = ?1",
                params![domain],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(context_id) = context_id {
            return query_context_conn(conn, context_id);
        }
    }

    if normalized_executable.is_empty() {
        return query_context_conn(conn, everywhere_id);
    }

    let context_id: Option<i64> = conn
        .query_row(
            "SELECT context_id FROM context_targets WHERE executable = ?1",
            params![normalized_executable],
            |row| row.get(0),
        )
        .optional()?;
    query_context_conn(conn, context_id.unwrap_or(everywhere_id))
}

pub fn set_dictionary_context_assignment(
    db: &Db,
    context_id: i64,
    dictionary_id: i64,
    assigned: bool,
) -> Result<()> {
    let mut conn = lock_conn(db)?;
    let tx = conn.transaction()?;
    set_dictionary_context_assignment_conn(&tx, context_id, dictionary_id, assigned)?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn set_dictionary_context_assignment_conn(
    tx: &rusqlite::Connection,
    context_id: i64,
    dictionary_id: i64,
    assigned: bool,
) -> Result<()> {
    query_context_conn(tx, context_id)?;
    if !row_exists(tx, "SELECT 1 FROM dictionary WHERE id = ?1", [dictionary_id])? {
        anyhow::bail!("Dictionary entry {dictionary_id} was not found");
    }
    if assigned {
        tx.execute(
            "UPDATE dictionary SET mistake = NULL WHERE id = ?1 AND mistake IS NOT NULL",
            params![dictionary_id],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO dictionary_contexts (context_id, dictionary_id)
             VALUES (?1, ?2)",
            params![context_id, dictionary_id],
        )?;
    } else {
        remove_dictionary_corrections_for_context_conn(tx, context_id, dictionary_id)?;
        tx.execute(
            "DELETE FROM dictionary_contexts WHERE context_id = ?1 AND dictionary_id = ?2",
            params![context_id, dictionary_id],
        )?;
        cleanup_orphaned_auto_dictionary_conn(tx, context_id, dictionary_id)?;
    }
    Ok(())
}

pub fn set_snippet_context_assignment(
    db: &Db,
    context_id: i64,
    snippet_id: i64,
    assigned: bool,
) -> Result<()> {
    let conn = lock_conn(db)?;
    set_snippet_context_assignment_conn(&conn, context_id, snippet_id, assigned)?;
    invalidate_snippet_cache();
    Ok(())
}

pub(crate) fn set_snippet_context_assignment_conn(
    conn: &rusqlite::Connection,
    context_id: i64,
    snippet_id: i64,
    assigned: bool,
) -> Result<()> {
    query_context_conn(conn, context_id)?;
    if !row_exists(conn, "SELECT 1 FROM snippets WHERE id = ?1", [snippet_id])? {
        anyhow::bail!("Snippet {snippet_id} was not found");
    }
    if assigned {
        conn.execute(
            "INSERT OR IGNORE INTO snippet_contexts (context_id, snippet_id)
             VALUES (?1, ?2)",
            params![context_id, snippet_id],
        )?;
    } else {
        conn.execute(
            "DELETE FROM snippet_contexts WHERE context_id = ?1 AND snippet_id = ?2",
            params![context_id, snippet_id],
        )?;
    }
    Ok(())
}

pub fn move_snippet_context_assignment(
    db: &Db,
    source_id: i64,
    target_id: i64,
    snippet_id: i64,
) -> Result<()> {
    let mut conn = lock_conn(db)?;
    let tx = conn.transaction()?;
    query_context_conn(&tx, source_id)?;
    query_context_conn(&tx, target_id)?;
    if !row_exists(
        &tx,
        "SELECT 1 FROM snippet_contexts WHERE context_id = ?1 AND snippet_id = ?2",
        [source_id, snippet_id],
    )? {
        anyhow::bail!("Snippet {snippet_id} is no longer assigned to the source context");
    }
    if source_id != target_id {
        tx.execute(
            "INSERT OR IGNORE INTO snippet_contexts (context_id, snippet_id) VALUES (?1, ?2)",
            params![target_id, snippet_id],
        )?;
        tx.execute(
            "DELETE FROM snippet_contexts WHERE context_id = ?1 AND snippet_id = ?2",
            params![source_id, snippet_id],
        )?;
    }
    tx.commit()?;
    invalidate_snippet_cache();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::db::tests::{remove_db, temp_db_path};

    fn group(db: &Db, name: &str) -> Context {
        insert_context_returning(db, name, None, None, None, None, false).unwrap()
    }

    fn learn(db: &Db, context_id: i64, term: &str, mistake: &str) {
        insert_dictionary_entry_auto_learned_for_context(db, context_id, term, Some(mistake), "high").unwrap();
    }

    fn entry_in(db: &Db, context_id: i64, dictionary_id: i64) -> DictionaryEntry {
        query_dictionary_for_context(db, context_id).unwrap().into_iter().find(|entry| entry.id == dictionary_id).unwrap()
    }

    fn add_evidence(db: &Db, context_id: i64, wrong: &str, term: &str) {
        let conn = lock_conn(db).unwrap();
        for sql in [
            "INSERT INTO pending_corrections (context_id, wrong_word, correct_word) VALUES (?1, ?2, ?3)",
            "INSERT INTO auto_learn_candidates (context_id, wrong_word, correct_word, confidence_sum, confidence_avg, seen_count)
             VALUES (?1, ?2, ?3, 0.9, 0.9, 1)",
        ] {
            conn.execute(sql, params![context_id, wrong, term]).unwrap();
        }
    }

    fn evidence(db: &Db, context_id: i64) -> (i64, i64) {
        lock_conn(db)
            .unwrap()
            .query_row(
                "SELECT (SELECT COUNT(*) FROM pending_corrections WHERE context_id = ?1),
                        (SELECT COUNT(*) FROM auto_learn_candidates WHERE context_id = ?1)",
                params![context_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
    }

    #[test]
    fn snippet_move_is_atomic_when_removal_fails() {
        let db = open(":memory:").unwrap();
        let source = group(&db, "Source");
        let target = group(&db, "Target");
        let snippet = insert_snippet_returning(&db, "sig", "Regards", "", Some(source.id)).unwrap();
        lock_conn(&db).unwrap().execute_batch("CREATE TRIGGER fail_snippet_move BEFORE DELETE ON snippet_contexts BEGIN SELECT RAISE(ABORT, 'test failure'); END;").unwrap();
        assert!(move_snippet_context_assignment(&db, source.id, target.id, snippet.id).is_err());
        assert!(query_snippets_for_context(&db, source.id).unwrap().iter().any(|row| row.id == snippet.id));
        assert!(!query_snippets_for_context(&db, target.id).unwrap().iter().any(|row| row.id == snippet.id));
        lock_conn(&db).unwrap().execute_batch("DROP TRIGGER fail_snippet_move").unwrap();
        move_snippet_context_assignment(&db, source.id, target.id, snippet.id).unwrap();
        assert!(!query_snippets_for_context(&db, source.id).unwrap().iter().any(|row| row.id == snippet.id));
        assert!(query_snippets_for_context(&db, target.id).unwrap().iter().any(|row| row.id == snippet.id));
        assert!(move_snippet_context_assignment(&db, source.id, target.id, snippet.id).is_err());
        move_snippet_context_assignment(&db, target.id, target.id, snippet.id).unwrap();
        assert!(query_snippets_for_context(&db, target.id).unwrap().iter().any(|row| row.id == snippet.id));
    }

    #[test]
    fn context_editor_rejects_stale_save_without_overwriting_agent_change() {
        let db = open(":memory:").unwrap();
        let original = insert_context_with_override_and_delivery(&db, "Original", None, None, None, None, None, false).unwrap();
        let mut edited = original.clone();
        edited.name = "User edit".into();
        patch_context_settings(&db, original.id, serde_json::from_value(serde_json::json!({"tone": "formal"})).unwrap()).unwrap();
        assert!(save_context_if_unchanged(&db, original.clone(), edited).unwrap_err().to_string().contains("changed while you were editing"));
        let current = query_context(&db, original.id).unwrap();
        assert_eq!(current.name, "Original");
        assert_eq!(current.tone.as_deref(), Some("formal"));
        let mut retry = current.clone();
        retry.name = "User edit".into();
        let saved = save_context_if_unchanged(&db, current, retry).unwrap();
        assert_eq!(saved.name, "User edit");
        assert_eq!(saved.tone.as_deref(), Some("formal"));
    }

    #[test]
    fn agent_patch_rejects_stale_fields_but_preserves_unrelated_edits() {
        let db = open(":memory:").unwrap();
        let original = insert_context_with_override_and_delivery(&db, "Patch", None, None, None, Some("Original"), None, false).unwrap();
        let change = serde_json::from_value(serde_json::json!({"customInstructions": "User edit"})).unwrap();
        patch_context_settings(&db, original.id, change).unwrap();
        let stale = serde_json::from_value(serde_json::json!({"customInstructions": "Agent edit", "tone": "formal"})).unwrap();
        assert!(patch_context_settings_if_unchanged(&db, original.id, stale, original.clone()).is_err());
        let unrelated = serde_json::from_value(serde_json::json!({"tone": "formal"})).unwrap();
        let saved = patch_context_settings_if_unchanged(&db, original.id, unrelated, original).unwrap();
        assert_eq!(saved.custom_instructions.as_deref(), Some("User edit"));
        assert_eq!(saved.tone.as_deref(), Some("formal"));
    }

    #[test]
    fn agent_patch_preserves_omitted_settings_and_clears_explicit_null() {
        let db = open(":memory:").unwrap();
        let context = insert_context_with_override_and_delivery(&db, "Agent patch", Some("AG"), Some("formal"), Some("light"), Some("Keep this"), Some(false), true).unwrap();
        // Legacy/imported values must remain byte-for-byte intact when omitted.
        lock_conn(&db).unwrap().execute("UPDATE contexts SET icon = ' AG ' WHERE id = ?1", params![context.id]).unwrap();
        let patch = serde_json::from_value(serde_json::json!({"tone": "casual"})).unwrap();
        let changed = patch_context_settings(&db, context.id, patch).unwrap();
        assert_eq!(changed.tone.as_deref(), Some("casual"));
        assert_eq!(changed.icon.as_deref(), Some(" AG "));
        assert_eq!(changed.cleanup_intensity.as_deref(), Some("light"));
        assert_eq!(changed.custom_instructions.as_deref(), Some("Keep this"));
        assert_eq!(changed.contextual_formatting_override, Some(false));
        assert!(changed.paste_in_chunks);
        let patch = serde_json::from_value(serde_json::json!({"icon": null, "contextualFormattingOverride": null, "pasteInChunks": false})).unwrap();
        let cleared = patch_context_settings(&db, context.id, patch).unwrap();
        assert_eq!(cleared.icon, None);
        assert_eq!(cleared.contextual_formatting_override, None);
        assert!(!cleared.paste_in_chunks);
        assert_eq!(cleared.custom_instructions.as_deref(), Some("Keep this"));
        assert!(serde_json::from_value::<ContextSettingsPatch>(serde_json::json!({"pasteInChunks": null})).is_err());
        assert!(serde_json::from_value::<ContextSettingsPatch>(serde_json::json!({"typo": true})).is_err());
        assert!(patch_context_settings(&db, context.id, ContextSettingsPatch::default()).is_err());
        assert!(patch_context_settings(&db, -1, serde_json::from_value(serde_json::json!({"tone": "casual"})).unwrap()).is_err());
        let oversized = "x".repeat(CONTEXT_CUSTOM_INSTRUCTIONS_CHAR_LIMIT + 1);
        let invalid = serde_json::from_value(serde_json::json!({"tone": "formal", "customInstructions": oversized})).unwrap();
        assert!(patch_context_settings(&db, context.id, invalid).is_err());
        assert_eq!(query_context(&db, context.id).unwrap().tone.as_deref(), Some("casual"));
    }

    #[test]
    fn send_phrase_choice_is_patched_duplicated_and_migrated() {
        let path = temp_db_path("send_phrase");
        let id = {
            let db = open(&path).unwrap();
            let group = group(&db, "Chat");
            assert_eq!(group.send_phrase_override, None);
            let patch = |value: serde_json::Value| serde_json::from_value(value).unwrap();
            assert!(!any_context_sends(&db).unwrap());
            let on = patch_context_settings(&db, group.id, patch(serde_json::json!({"sendPhraseOverride": true}))).unwrap();
            assert_eq!(on.send_phrase_override, Some(true));
            assert!(any_context_sends(&db).unwrap());
            let kept = patch_context_settings(&db, group.id, patch(serde_json::json!({"tone": "formal"}))).unwrap();
            assert_eq!(kept.send_phrase_override, Some(true));
            assert_eq!(duplicate_context(&db, group.id).unwrap().send_phrase_override, Some(true));
            let cleared = patch_context_settings(&db, group.id, patch(serde_json::json!({"sendPhraseOverride": null}))).unwrap();
            assert_eq!(cleared.send_phrase_override, None);
            lock_conn(&db).unwrap().execute_batch(
                "DROP TRIGGER sync_context_metadata_update;
                 ALTER TABLE contexts DROP COLUMN send_phrase_override;
                 PRAGMA user_version = 42;",
            ).unwrap();
            group.id
        };
        let migrated = open(&path).unwrap();
        let group = query_context(&migrated, id).unwrap();
        assert_eq!(group.send_phrase_override, None);
        assert_eq!(group.tone.as_deref(), Some("formal"));
        drop(migrated);
        remove_db(&path);
    }

    #[test]
    fn concurrent_agent_patches_preserve_both_changes() {
        let db = open(":memory:").unwrap();
        let context = group(&db, "Concurrent");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let threads: Vec<_> = [serde_json::json!({"tone":"formal"}), serde_json::json!({"icon":"AG"})]
            .into_iter().map(|value| {
                let db = db.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    let patch = serde_json::from_value(value).unwrap();
                    barrier.wait();
                    patch_context_settings(&db, context.id, patch).unwrap();
                })
            }).collect();
        for thread in threads { thread.join().unwrap(); }
        let result = query_context(&db, context.id).unwrap();
        assert_eq!(result.tone.as_deref(), Some("formal"));
        assert_eq!(result.icon.as_deref(), Some("AG"));
    }

    #[test]
    fn suggested_groups_are_added_whole_or_not_at_all() {
        let db = open(":memory:").unwrap();
        let group = |name: &str, apps: &[&str], sites: &[&str]| SuggestedGroup {
            name: name.into(), icon: "pencil".into(), tone: "formal".into(), cleanup_intensity: "medium".into(), custom_instructions: "One.\nTwo.".into(),
            apps: apps.iter().map(|exe| SuggestedApp { executable: exe.to_string(), name: "App".into() }).collect(),
            websites: sites.iter().map(|site| site.to_string()).collect(),
        };
        // The second group wants an app the first one has. Nothing stays, and the offer can be tried again.
        assert!(insert_suggested_groups(&db, &[group("Email", &["mail.exe"], &[]), group("Code", &["mail.exe"], &[])]).is_err());
        assert_eq!(query_contexts(&db).unwrap().len(), 1);

        let ids = insert_suggested_groups(&db, &[group("Email", &[], &["mail.example.test"]), group("Code", &["Code.exe"], &[])]).unwrap().unwrap();
        let email = query_context(&db, ids[0]).unwrap();
        assert_eq!((email.name.as_str(), email.tone.as_deref(), email.custom_instructions.as_deref()), ("Email", Some("formal"), Some("One.\nTwo.")));
        assert_eq!(resolve_context_for_target(&db, "chrome", Some("mail.example.test")).unwrap().id, ids[0]);
        assert_eq!(resolve_context_for_target(&db, "code.exe", None).unwrap().id, ids[1]);

        // A group that is there, or was, keeps what it has.
        assert!(insert_suggested_groups(&db, &[group("Chat", &["code.exe"], &[])]).unwrap().is_none());
        for id in ids { delete_context(&db, id).unwrap(); }
        assert!(insert_suggested_groups(&db, &[group("Chat", &[], &[])]).unwrap().is_none());
    }

    #[test]
    fn version_11_content_is_assigned_during_context_migration() {
        let path = temp_db_path("context_migration");
        {
            let conn = rusqlite::Connection::open(&path).expect("legacy db");
            conn.execute_batch(
                "CREATE TABLE dictionary (
                   id INTEGER PRIMARY KEY AUTOINCREMENT,
                   term TEXT NOT NULL UNIQUE,
                   mistake TEXT,
                   auto_learned INTEGER NOT NULL DEFAULT 0,
                   correction_count INTEGER NOT NULL DEFAULT 0,
                   confidence_tier TEXT NOT NULL DEFAULT 'low',
                   last_seen_at DATETIME,
                   created_at DATETIME NOT NULL DEFAULT (datetime('now'))
                 );
                 CREATE TABLE snippets (
                   id INTEGER PRIMARY KEY AUTOINCREMENT,
                   trigger TEXT NOT NULL UNIQUE,
                   expansion TEXT NOT NULL,
                   instructions TEXT NOT NULL DEFAULT '',
                   use_count INTEGER NOT NULL DEFAULT 0,
                   created_at DATETIME NOT NULL DEFAULT (datetime('now'))
                 );
                 INSERT INTO dictionary (term, mistake) VALUES ('Verenu', 'Varinu');
                 INSERT INTO snippets (trigger, expansion) VALUES ('sig', 'signature');
                 PRAGMA user_version = 11;",
            )
            .expect("seed legacy content");
        }

        let db = open(&path).expect("migrate legacy db");
        assert_eq!(query_dictionary_for_context(&db, EVERYWHERE_CONTEXT_ID).unwrap().len(), 1);
        assert_eq!(query_snippets_for_context(&db, EVERYWHERE_CONTEXT_ID).unwrap().len(), 1);
        drop(db);
        remove_db(&path);
    }

    #[test]
    fn paste_chunks_context_defaults_updates_and_duplicates() {
        let db = open(":memory:").unwrap();
        assert!(!query_context(&db, EVERYWHERE_CONTEXT_ID).unwrap().paste_in_chunks);
        let context = insert_context_with_delivery(&db, "Terminal chunks", None, None, None, None, false, true).unwrap();
        assert!(context.paste_in_chunks);
        update_context_settings_with_override_and_delivery(&db, context.id, None, None, None, None, None, None).unwrap();
        assert!(query_context(&db, context.id).unwrap().paste_in_chunks);
        assert!(duplicate_context(&db, context.id).unwrap().paste_in_chunks);
        update_context_settings_with_override_and_delivery(&db, context.id, None, None, None, None, None, Some(false)).unwrap();
        assert!(!query_context(&db, context.id).unwrap().paste_in_chunks);
    }

    #[test]
    fn version_32_migration_preserves_context_data_and_translates_formatting_overrides() {
        let path = temp_db_path("context_v33_migration");
        let (enabled_id, disabled_id) = {
            let db = open(&path).expect("create current db");
            let enabled = insert_context_returning(
                &db,
                "Legacy follow",
                None,
                Some("formal"),
                Some("high"),
                Some("Global rule"),
                false,
            )
            .expect("context following global formatting");
            let disabled = insert_context_returning(
                &db,
                "Legacy disabled",
                None,
                Some("casual"),
                Some("low"),
                Some("Local rule"),
                true,
            )
            .expect("context with formatting disabled");
            update_context_paste_in_chunks(&db, disabled.id, true).unwrap();
            update_context_t3_skill_mentions(&db, disabled.id, false).unwrap();
            insert_dictionary_entry(&db, "Verenu", Some("Varinu")).expect("dictionary row");
            insert_snippet(&db, "sig", "signature", "").expect("snippet row");

            let conn = lock_conn(&db).expect("lock current db");
            // Recreate the v32 state: the nullable column did not exist, and
            // the legacy boolean carried only an explicit disable.
            conn.execute_batch(
                "DROP TRIGGER sync_context_metadata_update;
                 ALTER TABLE contexts DROP COLUMN contextual_formatting_override;
                 PRAGMA user_version = 32;",
            )
            .expect("prepare v32 state");
            (enabled.id, disabled.id)
        };

        let migrated = open(&path).expect("run v33 migration");
        assert_eq!(lock_conn(&migrated).unwrap().query_row("SELECT COUNT(*) FROM sqlite_master WHERE type='trigger' AND name='sync_context_metadata_update'", [], |r| r.get::<_,i64>(0)).unwrap(), 1);
        let follows_global = query_context(&migrated, enabled_id).expect("follow context");
        let disabled = query_context(&migrated, disabled_id).expect("disabled context");
        assert_eq!(follows_global.contextual_formatting_override, None);
        assert_eq!(disabled.contextual_formatting_override, Some(true));
        assert!(disabled.paste_in_chunks);
        assert!(disabled.t3_skill_mentions_disabled);
        assert_eq!(follows_global.tone.as_deref(), Some("formal"));
        assert_eq!(follows_global.cleanup_intensity.as_deref(), Some("high"));
        assert_eq!(
            follows_global.custom_instructions.as_deref(),
            Some("Global rule")
        );
        assert_eq!(disabled.tone.as_deref(), Some("casual"));
        assert_eq!(disabled.cleanup_intensity.as_deref(), Some("low"));
        assert_eq!(disabled.custom_instructions.as_deref(), Some("Local rule"));
        assert_eq!(
            query_dictionary(&migrated)
                .expect("dictionary preserved")
                .len(),
            1
        );
        assert_eq!(
            query_snippets(&migrated).expect("snippets preserved").len(),
            1
        );

        drop(migrated);
        remove_db(&path);
    }

    #[test]
    fn custom_instructions_and_formatting_round_trip_and_enforce_char_limit() {
        let db = open(":memory:").unwrap();
        let context = insert_context_returning(&db, "Support", None, None, None, Some("  Reply in a friendly tone.  "), false).unwrap();
        assert_eq!(context.custom_instructions.as_deref(), Some("Reply in a friendly tone."));
        assert!(!context.contextual_formatting_disabled);
        let update = |instructions: Option<&str>, formatting| {
            update_context_settings_with_override_and_delivery(&db, context.id, None, None, None, instructions, formatting, None)
        };

        update(Some("Keep it brief."), Some(true)).unwrap();
        let updated = query_context(&db, context.id).unwrap();
        assert_eq!(updated.custom_instructions.as_deref(), Some("Keep it brief."));
        assert!(updated.contextual_formatting_disabled);

        update(None, None).unwrap();
        assert_eq!(query_context(&db, context.id).unwrap().custom_instructions, None);
        assert!(update(Some(&"x".repeat(CONTEXT_CUSTOM_INSTRUCTIONS_CHAR_LIMIT + 1)), None).is_err());
    }

    #[test]
    fn content_assignment_is_scoped_and_reversible() {
        let db = open(":memory:").expect("db");
        let context = group(&db, "Writing");
        insert_dictionary_entry(&db, "Verenu", Some("Varinu")).expect("dictionary");
        insert_snippet(&db, "sig", "signature", "").expect("snippet");
        let dictionary_id = query_dictionary(&db).unwrap()[0].id;
        let snippet_id = query_snippets(&db).unwrap()[0].id;

        assert!(query_dictionary_for_context(&db, context.id).unwrap().is_empty());
        assert!(query_snippets_for_context(&db, context.id).unwrap().is_empty());

        set_dictionary_context_assignment(&db, context.id, dictionary_id, true).unwrap();
        set_snippet_context_assignment(&db, context.id, snippet_id, true).unwrap();
        assert_eq!(query_dictionary_for_context(&db, context.id).unwrap().len(), 1);
        let context_entry = query_dictionary_for_context(&db, context.id)
            .expect("context dictionary")
            .into_iter()
            .next()
            .expect("shared canonical entry");
        assert!(
            context_entry.corrections.is_empty(),
            "sharing a canonical term must not copy another Context's correction mapping"
        );
        assert!(context_entry.mistake.is_none());
        assert_eq!(query_snippets_for_context(&db, context.id).unwrap().len(), 1);

        set_dictionary_context_assignment(&db, context.id, dictionary_id, false).unwrap();
        set_snippet_context_assignment(&db, context.id, snippet_id, false).unwrap();
        assert!(query_dictionary_for_context(&db, context.id).unwrap().is_empty());
        assert!(query_snippets_for_context(&db, context.id).unwrap().is_empty());
        assert_eq!(query_dictionary_for_context(&db, EVERYWHERE_CONTEXT_ID).unwrap().len(), 1);
        assert_eq!(query_snippets_for_context(&db, EVERYWHERE_CONTEXT_ID).unwrap().len(), 1);
    }

    #[test]
    fn effective_content_inherits_everywhere_and_clears_local_assignments() {
        let db = open(":memory:").expect("db");
        let context = group(&db, "Writing");
        insert_dictionary_entry(&db, "Verenu", Some("Varinu")).expect("global vocabulary");
        let dictionary_id = query_dictionary(&db).unwrap()[0].id;

        let inherited =
            query_effective_dictionary_for_context(&db, context.id).expect("effective dictionary");
        assert_eq!(inherited.len(), 1);
        assert!(inherited[0].inherited_from_everywhere);
        assert!(!inherited[0].assigned_to_context);
        assert_eq!(inherited[0].mistake.as_deref(), Some("Varinu"));

        assert!(update_dictionary_entry_for_context(
            &db,
            context.id,
            dictionary_id,
            "Renamed globally",
            Some("Vreenu"),
        )
        .is_err());
        assert!(
            !query_effective_dictionary_for_context(&db, context.id).unwrap()[0]
                .assigned_to_context
        );
        assert_eq!(query_dictionary(&db).unwrap()[0].term, "Verenu");

        update_dictionary_entry_for_context(
            &db,
            context.id,
            dictionary_id,
            "Verenu",
            Some("VARINU, Vreenu"),
        )
        .expect("customize inherited correction locally");
        let customized = query_effective_dictionary_for_context(&db, context.id)
            .expect("effective customized dictionary");
        let corrections = &customized[0].corrections;
        assert!(customized[0].inherited_from_everywhere);
        assert!(customized[0].assigned_to_context);
        assert_eq!(corrections.len(), 2);
        assert!(corrections
            .iter()
            .any(|item| item.mistake == "VARINU" && item.context_id == context.id));
        assert!(corrections
            .iter()
            .any(|item| item.mistake == "Vreenu" && item.context_id == context.id));
        assert_eq!(
            query_dictionary_for_context(&db, EVERYWHERE_CONTEXT_ID).unwrap()[0]
                .mistake
                .as_deref(),
            Some("Varinu")
        );

        set_dictionary_context_assignment(&db, context.id, dictionary_id, false)
            .expect("clear local vocabulary override");
        let cleared = query_effective_dictionary_for_context(&db, context.id)
            .expect("effective dictionary after clearing local override");
        assert_eq!(cleared.len(), 1);
        assert!(cleared[0].inherited_from_everywhere);
        assert!(!cleared[0].assigned_to_context);
        assert_eq!(cleared[0].mistake.as_deref(), Some("Varinu"));

        insert_snippet(&db, "thanks", "Thank you.", "Use global style.").expect("global snippet");
        let global_snippet = query_snippets(&db).unwrap()[0].clone();
        let local_snippet = insert_snippet_returning(
            &db,
            "status",
            "In progress.",
            "Use local style.",
            Some(context.id),
        )
        .expect("local snippet");
        let effective =
            query_effective_snippets_for_context(&db, context.id).expect("effective snippets");
        assert_eq!(effective.len(), 2);
        assert_eq!(
            crate::data::snippets::collect_snippet_instructions_from("thanks status", &effective),
            "Use global style.\nUse local style."
        );
        let inherited = effective
            .iter()
            .find(|item| item.id == global_snippet.id)
            .unwrap();
        assert!(inherited.inherited_from_everywhere);
        assert!(!inherited.assigned_to_context);
        let local = effective
            .iter()
            .find(|item| item.id == local_snippet.id)
            .unwrap();
        assert!(!local.inherited_from_everywhere);
        assert!(local.assigned_to_context);

        set_snippet_context_assignment(&db, context.id, global_snippet.id, true).unwrap();
        let assigned = query_effective_snippets_for_context(&db, context.id)
            .expect("explicitly assigned inherited snippet");
        let global_in_context = assigned
            .iter()
            .find(|item| item.id == global_snippet.id)
            .unwrap();
        assert!(global_in_context.inherited_from_everywhere);
        assert!(global_in_context.assigned_to_context);
        set_snippet_context_assignment(&db, context.id, global_snippet.id, false).unwrap();
        let cleared = query_effective_snippets_for_context(&db, context.id)
            .expect("inherited snippet after clearing local assignment");
        let global_in_context = cleared
            .iter()
            .find(|item| item.id == global_snippet.id)
            .unwrap();
        assert!(global_in_context.inherited_from_everywhere);
        assert!(!global_in_context.assigned_to_context);
    }

    #[test]
    fn local_spoken_variant_overrides_a_different_global_term_until_cleared() {
        let db = open(":memory:").expect("db");
        let group = group(&db, "Development");
        insert_dictionary_entry(&db, "GlobalTool", Some("tool-x")).unwrap();
        insert_dictionary_entry_returning(&db, "LocalTool", Some("TOOL-X"), Some(group.id))
            .unwrap();
        let effective = query_effective_dictionary_for_context(&db, group.id).unwrap();
        let global = effective
            .iter()
            .find(|entry| entry.term == "GlobalTool")
            .unwrap();
        assert!(global.corrections.is_empty());
        assert!(
            global.mistake.is_none(),
            "shadowed mappings must not survive through the legacy fallback"
        );
        let (text, _) = crate::data::dictionary::apply_substitutions_from("Use tool-x", &effective);
        assert_eq!(text, "Use LocalTool");
        let local_id = effective
            .iter()
            .find(|entry| entry.term == "LocalTool")
            .unwrap()
            .id;
        set_dictionary_context_assignment(&db, group.id, local_id, false).unwrap();
        let inherited = query_effective_dictionary_for_context(&db, group.id).unwrap();
        let (text, _) = crate::data::dictionary::apply_substitutions_from("Use tool-x", &inherited);
        assert_eq!(text, "Use GlobalTool");
        let everywhere =
            query_effective_dictionary_for_context(&db, EVERYWHERE_CONTEXT_ID).unwrap();
        assert_eq!(everywhere[0].mistake.as_deref(), Some("tool-x"));
    }

    #[test]
    fn context_instructions_run_global_then_local_and_can_be_cleared() {
        let db = open(":memory:").unwrap();
        let context = insert_context_returning(&db, "Support", None, None, None, Some("Use the team's style."), false).unwrap();
        let set = |id, instructions: Option<&str>| {
            update_context_settings_with_override_and_delivery(&db, id, None, None, None, instructions, None, None).unwrap()
        };
        let effective = || query_effective_context_instructions(&db, context.id).unwrap();
        set(EVERYWHERE_CONTEXT_ID, Some("Be concise."));
        assert_eq!(effective().as_deref(), Some("Be concise.\n\nUse the team's style."));
        set(context.id, None);
        assert_eq!(effective().as_deref(), Some("Be concise."));
    }

    #[test]
    fn removing_a_dictionary_assignment_purges_only_that_context_mapping_and_evidence() {
        let db = open(":memory:").unwrap();
        let first = group(&db, "Development");
        let second = group(&db, "Writing");
        for context in [&first, &second] {
            learn(&db, context.id, "Kubernetes", "kubernetez");
            add_evidence(&db, context.id, "kubernetez", "Kubernetes");
        }
        let dictionary_id = query_dictionary(&db).unwrap()[0].id;

        set_dictionary_context_assignment(&db, first.id, dictionary_id, false).unwrap();

        assert!(query_dictionary_for_context(&db, first.id).unwrap().is_empty());
        assert_eq!(entry_in(&db, second.id, dictionary_id).corrections.len(), 1);
        assert_eq!(evidence(&db, first.id), (0, 0));
        assert_eq!(evidence(&db, second.id), (1, 1));
    }

    #[test]
    fn rejecting_a_mapping_is_scoped_to_its_context_and_mapping_id() {
        let db = open(":memory:").unwrap();
        let first = group(&db, "Development");
        let second = group(&db, "Writing");
        for (context, mistake) in [(&first, "grockx"), (&second, "rockz")] {
            learn(&db, context.id, "Groq", mistake);
            add_evidence(&db, context.id, mistake, "Groq");
        }
        let dictionary_id = query_dictionary(&db).unwrap()[0].id;
        let mapping_id = |context_id| entry_in(&db, context_id, dictionary_id).corrections[0].id;
        let (first_mapping_id, second_mapping_id) = (mapping_id(first.id), mapping_id(second.id));

        assert_eq!(delete_auto_learned_corrections_by_ids(&db, first.id, &[first_mapping_id]).unwrap(), 1);
        assert_eq!(
            delete_auto_learned_corrections_by_ids(&db, first.id, &[second_mapping_id]).unwrap(),
            0,
            "a rejection from another context is ignored"
        );

        let first_entry = entry_in(&db, first.id, dictionary_id);
        assert!(first_entry.corrections.is_empty());
        assert!(first_entry.mistake.is_none());
        let second_entry = entry_in(&db, second.id, dictionary_id);
        assert_eq!(second_entry.corrections.len(), 1);
        assert_eq!(second_entry.corrections[0].id, second_mapping_id);
        assert_eq!(second_entry.corrections[0].mistake, "rockz");
        assert_eq!(evidence(&db, first.id), (0, 0));
        assert_eq!(evidence(&db, second.id), (1, 1));
    }

    #[test]
    fn rejecting_the_last_auto_mapping_removes_only_its_orphaned_canonical() {
        let db = open(":memory:").unwrap();
        let context = group(&db, "Development");
        learn(&db, context.id, "Kubernetes", "kubernetez");
        add_evidence(&db, context.id, "kubernetez", "Kubernetes");
        let correction_id = query_dictionary_for_context(&db, context.id).unwrap()[0].corrections[0].id;

        assert_eq!(delete_auto_learned_corrections_by_ids(&db, context.id, &[correction_id]).unwrap(), 1);
        assert!(query_dictionary(&db).unwrap().iter().all(|entry| entry.term != "Kubernetes"));
        assert_eq!(evidence(&db, context.id), (0, 0));
    }

    #[test]
    fn manual_mapping_is_context_local_and_protected_from_auto_learn() {
        let db = open(":memory:").unwrap();
        let manual_context = group(&db, "Writing");
        let auto_context = group(&db, "Development");
        add_evidence(&db, manual_context.id, "user typo", "Kubernetes");

        let manual = insert_dictionary_entry_returning(&db, "Kubernetes", Some("user typo"), Some(manual_context.id)).unwrap();
        assert_eq!(evidence(&db, manual_context.id), (0, 0));
        assert!(!insert_dictionary_entry_auto_learned_for_context(
            &db, manual_context.id, "Kubernetes", Some("user typo"), "high",
        ).unwrap());
        learn(&db, auto_context.id, "Kubernetes", "koobernetes");

        let manual_entry = entry_in(&db, manual_context.id, manual.id);
        assert_eq!(manual_entry.corrections.len(), 1);
        assert!(!manual_entry.corrections[0].auto_learned);
        assert_eq!(manual_entry.corrections[0].mistake, "user typo");
        assert_eq!(
            delete_auto_learned_corrections_by_ids(&db, manual_context.id, &[manual_entry.corrections[0].id]).unwrap(),
            0,
            "a manual mapping cannot be rejected"
        );

        let auto_entry = entry_in(&db, auto_context.id, manual.id);
        assert_eq!(auto_entry.corrections.len(), 1);
        assert!(auto_entry.corrections[0].auto_learned);
        assert_eq!(auto_entry.corrections[0].mistake, "koobernetes");
    }

    #[test]
    fn duplicate_comma_variants_materialize_as_one_mapping() {
        let db = open(":memory:").expect("db");
        let context = group(&db, "Development");
        let entry = insert_dictionary_entry_returning(
            &db,
            "Kubernetes",
            Some("Kubernetez, kubernetez,  Kubernetez "),
            Some(context.id),
        )
        .expect("dictionary");

        let materialized = query_dictionary_for_context(&db, context.id)
            .expect("context dictionary")
            .into_iter()
            .find(|row| row.id == entry.id)
            .expect("entry");
        assert_eq!(materialized.corrections.len(), 1);
        assert_eq!(materialized.corrections[0].mistake, "Kubernetez");
    }

    #[test]
    fn stale_target_rebinds_only_to_a_close_replacement_from_the_same_developer() {
        for (developer, rebinds) in [("T3 Tools", true), ("Unrelated Tools", false)] {
            let db = open(":memory:").unwrap();
            let context = group(&db, "Coding");
            assign_context_target_with_metadata(
                &db,
                context.id,
                "t3-code-nightly-20260830.exe",
                Some("T3 Code (nightly) 0.0.37-nightly.20260830"),
                Some("T3 Tools"),
            )
            .unwrap();
            let apps = [crate::system::apps::InstalledApp {
                name: "T3 Code (nightly) 0.0.38-nightly.20260901".to_string(),
                exe: "t3-code-nightly-20260901.exe".to_string(),
                developer: Some(developer.to_string()),
            }];
            assert_eq!(reconcile_context_targets(&db, &apps).unwrap(), rebinds, "{developer}");
            let target = &query_context_targets(&db, Some(context.id)).unwrap()[0];
            let expected = if rebinds { "t3-code-nightly-20260901.exe" } else { "t3-code-nightly-20260830.exe" };
            assert_eq!(target.executable, expected, "{developer}");
            assert_eq!(target.developer.as_deref(), Some("T3 Tools"), "{developer}");
        }
    }

    #[test]
    fn sub_app_then_website_then_app_then_everywhere_selects_one_group() {
        let db = open(":memory:").expect("db");
        let app = group(&db, "Browser");
        let site = group(&db, "Mail");
        let sub_app_context = group(&db, "Project");
        assign_context_target(&db, app.id, "chrome.exe").unwrap();
        assign_context_website(&db, site.id, "mail.example").unwrap();
        let sub_app = create_sub_app(
            &db,
            NewSubApp {
                executable: "chrome.exe",
                app_name: Some("Chrome"),
                label: "Project",
                icon: None,
                title_pattern: "#engineering",
                match_mode: TitleMatchMode::Contains,
            },
        )
        .unwrap();
        assign_sub_app(&db, sub_app.id, Some(sub_app_context.id)).unwrap();

        let resolve = |executable, domain, title| {
            resolve_context_with_sub_app(&db, executable, domain, title).unwrap().0.id
        };
        assert_eq!(resolve("chrome.exe", Some("mail.example"), Some("#engineering | Mail")), sub_app_context.id);
        assert_eq!(resolve("chrome.exe", Some("mail.example"), Some("#general | Mail")), site.id);
        assert_eq!(resolve("Chrome.EXE", Some("docs.example"), None), app.id);
        assert_eq!(resolve("unknown.exe", None, None), EVERYWHERE_CONTEXT_ID);

        assign_sub_app(&db, sub_app.id, None).unwrap();
        assert_eq!(resolve("chrome.exe", Some("mail.example"), Some("#engineering | Mail")), site.id);
    }

    #[test]
    fn website_domain_normalizes_pasted_urls() {
        let db = open(":memory:").expect("db");
        let context = group(&db, "Work Email");
        let target =
            assign_context_website(&db, context.id, "https://Mail.Google.com/mail/u/0?tab=rm")
                .expect("assign");
        assert_eq!(target.domain, "mail.google.com");
    }

    #[test]
    fn assigning_a_target_replaces_its_previous_context() {
        let db = open(":memory:").expect("db");
        let first = group(&db, "First");
        let second = group(&db, "Second");
        assign_context_target(&db, first.id, "editor.exe").expect("first target");
        assign_context_target(&db, second.id, "EDITOR.EXE").expect("replacement target");

        let targets = query_context_targets(&db, None).expect("targets");
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].context_id, second.id);
    }

    #[test]
    fn query_context_targets_hides_unresolved_sync_rows() {
        let db = open(":memory:").expect("db");
        let context = group(&db, "Cross Platform");
        assign_context_target(&db, context.id, "editor.exe").expect("resolved target");
        {
            let conn = lock_conn(&db).expect("lock");
            conn.execute(
                "INSERT INTO context_targets (context_id, executable, platform) VALUES (?1, ?2, NULL)",
                params![context.id, "?::some mac only app.app"],
            )
            .expect("insert unresolved row");
        }

        let targets = query_context_targets(&db, Some(context.id)).expect("targets");
        assert_eq!(
            targets.len(),
            1,
            "only the resolved target should be visible"
        );
        assert_eq!(targets[0].executable, "editor.exe");
    }

    #[test]
    fn deleting_a_context_returns_items_to_everywhere() {
        let db = open(":memory:").expect("db");
        let context = group(&db, "Temporary");
        let dictionary_id = insert_dictionary_entry_returning(&db, "Tauri", Some("Tari"), Some(context.id)).unwrap().id;
        insert_snippet(&db, "sig", "signature", "").expect("snippet");
        let snippet_id = query_snippets(&db).unwrap()[0].id;

        set_snippet_context_assignment(&db, context.id, snippet_id, true).unwrap();
        assign_context_website(&db, context.id, "mail.google.com").unwrap();
        set_snippet_context_assignment(&db, EVERYWHERE_CONTEXT_ID, snippet_id, false).unwrap();

        delete_context(&db, context.id).expect("delete context");

        assert!(query_context_website_targets(&db, None).unwrap().is_empty());

        let moved = entry_in(&db, EVERYWHERE_CONTEXT_ID, dictionary_id);
        assert_eq!(moved.mistake.as_deref(), Some("Tari"));
        assert_eq!(moved.corrections.len(), 1);
        assert_eq!(moved.corrections[0].context_id, EVERYWHERE_CONTEXT_ID);
        assert_eq!(query_snippets_for_context(&db, EVERYWHERE_CONTEXT_ID).unwrap().len(), 1);
    }

    #[test]
    fn deleting_context_absorbs_pruned_daily_analytics() {
        let db = open(":memory:").expect("db");
        let context = group(&db, "Temporary");
        {
            let conn = lock_conn(&db).expect("lock");
            conn.execute(
                "INSERT INTO transcriptions
                   (uuid, raw_text, clean_text, words, spoken_words, duration_ms, api_used, app_name, context_id, created_at)
                 VALUES ('old-context-row', 'old', 'old', 8, 8, 1000, 0, 'test', ?1, datetime('now', '-40 days'))",
                params![context.id],
            )
            .expect("old transcription");
        }
        prune_transcriptions_older_than(&db, 7).expect("prune");
        let deleted_uuid: String = {
            let conn = lock_conn(&db).expect("lock");
            conn.query_row(
                "SELECT uuid FROM contexts WHERE id = ?1",
                params![context.id],
                |r| r.get(0),
            )
            .expect("context uuid")
        };

        delete_context(&db, context.id).expect("delete context");

        let conn = lock_conn(&db).expect("lock");
        let everywhere_words: i64 = conn
            .query_row(
                "SELECT COALESCE(SUM(total_words), 0)
                   FROM transcription_context_daily_stats
                  WHERE context_uuid = (SELECT uuid FROM contexts WHERE id = ?1)",
                params![EVERYWHERE_CONTEXT_ID],
                |r| r.get(0),
            )
            .expect("Everywhere daily analytics");
        assert_eq!(everywhere_words, 8);
        let stranded: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM transcription_context_daily_stats WHERE context_uuid = ?1",
                params![deleted_uuid],
                |r| r.get(0),
            )
            .expect("stranded analytics count");
        assert_eq!(stranded, 0);
    }

    #[test]
    fn deleting_last_context_transcription_removes_zero_daily_bucket() {
        let db = open(":memory:").expect("db");
        let context = group(&db, "Temporary");
        let transcription = insert_transcription_returning(
            &db,
            "temporary",
            "temporary",
            1,
            1_000,
            "test",
            None,
            Some(context.id),
        )
        .expect("transcription");
        {
            let conn = lock_conn(&db).expect("lock");
            conn.execute(
                "DELETE FROM transcriptions WHERE id = ?1",
                params![transcription.id],
            )
            .expect("delete transcription");
            let buckets: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM transcription_context_daily_stats
                      WHERE context_uuid = (SELECT uuid FROM contexts WHERE id = ?1)
                        AND total_transcriptions <= 0",
                    params![context.id],
                    |r| r.get(0),
                )
                .expect("context daily buckets");
            assert_eq!(buckets, 0);
        }
    }

    #[test]
    fn conflicting_content_reports_and_moves_from_everywhere() {
        let db = open(":memory:").expect("db");
        let context = group(&db, "Work");
        let dictionary = insert_dictionary_entry_returning(&db, "Grok", Some("Glock"), None)
            .expect("dictionary");
        let snippet =
            insert_snippet_returning(&db, "sig", "Best regards", "", None).expect("snippet");

        let dictionary_locations = query_dictionary_entry_contexts(&db, "Grok").expect("locations");
        assert_eq!(dictionary_locations.len(), 1);
        assert_eq!(dictionary_locations[0].id, EVERYWHERE_CONTEXT_ID);
        assert!(dictionary_locations[0].is_everywhere);

        let snippet_locations = query_snippet_entry_contexts(&db, "sig").expect("locations");
        assert_eq!(snippet_locations.len(), 1);
        assert_eq!(snippet_locations[0].id, EVERYWHERE_CONTEXT_ID);
        assert!(snippet_locations[0].is_everywhere);

        let moved_dictionary = move_dictionary_entry_by_term_to_context(&db, "Grok", context.id)
            .expect("move dictionary");
        assert_eq!(moved_dictionary.id, dictionary.id);
        assert_eq!(moved_dictionary.mistake.as_deref(), Some("Glock"));
        assert!(query_dictionary_for_context(&db, EVERYWHERE_CONTEXT_ID)
            .unwrap()
            .iter()
            .all(|entry| entry.id != dictionary.id));
        assert!(query_dictionary_for_context(&db, context.id)
            .unwrap()
            .iter()
            .any(|entry| entry.id == dictionary.id));

        let moved_snippet =
            move_snippet_entry_to_context(&db, "sig", context.id, None).expect("move snippet");
        assert_eq!(moved_snippet.id, snippet.id);
        assert_eq!(moved_snippet.expansion, "Best regards");
        assert!(query_snippets_for_context(&db, EVERYWHERE_CONTEXT_ID)
            .unwrap()
            .iter()
            .all(|entry| entry.id != snippet.id));
        assert!(query_snippets_for_context(&db, context.id)
            .unwrap()
            .iter()
            .any(|entry| entry.id == snippet.id));
    }

    #[test]
    fn duplicating_context_copies_settings_and_content_without_targets() {
        let db = open(":memory:").expect("db");
        let source = insert_context_returning(
            &db,
            "Development",
            Some("code"),
            Some("casual"),
            Some("high"),
            Some("Use concise technical language."),
            true,
        )
        .expect("source context");
        update_context_color(&db, source.id, Some("oklch(0.65 0.09 250)")).expect("source color");
        let dictionary = insert_dictionary_entry_returning(&db, "Tauri", Some("Tory"), None)
            .expect("dictionary");
        let snippet =
            insert_snippet_returning(&db, "sig", "Best regards", "", None).expect("snippet");
        set_dictionary_context_assignment(&db, source.id, dictionary.id, true)
            .expect("dictionary assignment");
        set_snippet_context_assignment(&db, source.id, snippet.id, true)
            .expect("snippet assignment");
        assign_context_target(&db, source.id, "code.exe").expect("app target");
        assign_context_website(&db, source.id, "docs.example.com").expect("website target");

        let duplicate = duplicate_context(&db, source.id).expect("duplicate context");

        assert_eq!(duplicate.name, "Development copy");
        assert_eq!(duplicate.icon.as_deref(), Some("code"));
        assert_eq!(duplicate.tone.as_deref(), Some("casual"));
        assert_eq!(duplicate.cleanup_intensity.as_deref(), Some("high"));
        assert_eq!(
            duplicate.custom_instructions.as_deref(),
            Some("Use concise technical language.")
        );
        assert_eq!(duplicate.color.as_deref(), Some("oklch(0.65 0.09 250)"));
        assert!(query_dictionary_for_context(&db, duplicate.id)
            .unwrap()
            .iter()
            .any(|entry| entry.id == dictionary.id));
        assert!(query_snippets_for_context(&db, duplicate.id)
            .unwrap()
            .iter()
            .any(|entry| entry.id == snippet.id));
        assert!(query_context_targets(&db, Some(duplicate.id))
            .unwrap()
            .is_empty());
        assert!(query_context_website_targets(&db, Some(duplicate.id))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn duplicated_context_names_are_unique() {
        let db = open(":memory:").expect("db");
        let source = group(&db, "Writing");
        group(&db, "Writing copy");

        let duplicate = duplicate_context(&db, source.id).expect("numbered copy");
        assert_eq!(duplicate.name, "Writing copy 2");
        assert!(duplicate_context(&db, EVERYWHERE_CONTEXT_ID).is_err());
    }

    #[test]
    fn adding_existing_content_to_a_context_does_not_overwrite_everywhere() {
        let db = open(":memory:").expect("db");
        let context = group(&db, "Writing");
        insert_dictionary_entry_returning(&db, "Verenu", Some("Vernu"), None).expect("dictionary");
        insert_snippet_returning(&db, "sig", "signature", "", None).expect("snippet");

        insert_dictionary_entry_returning(&db, "Verenu", Some("Verano"), Some(context.id))
            .expect("assign existing canonical with a Context-specific correction");
        assert!(insert_snippet_returning(&db, "sig", "different", "", Some(context.id)).is_err());

        let dictionary = query_dictionary(&db).expect("dictionary");
        assert_eq!(dictionary[0].mistake.as_deref(), Some("Vernu, Verano"));
        let snippets = query_snippets(&db).expect("snippets");
        assert_eq!(snippets[0].expansion, "signature");
        let context_dictionary =
            query_dictionary_for_context(&db, context.id).expect("context dictionary");
        assert_eq!(context_dictionary.len(), 1);
        assert_eq!(context_dictionary[0].mistake.as_deref(), Some("Verano"));
        assert!(query_snippets_for_context(&db, context.id).unwrap().is_empty());

        assert!(
            insert_dictionary_entry_returning(&db, "Verenu", Some("Verano"), Some(context.id))
                .is_err(),
            "the same Context cannot add a duplicate canonical mapping"
        );
        insert_snippet_returning(&db, "sig", "signature", "", Some(context.id))
            .expect("assign existing snippet");
        assert_eq!(query_dictionary_for_context(&db, context.id).unwrap().len(), 1);
        assert_eq!(query_snippets_for_context(&db, context.id).unwrap().len(), 1);
    }

    #[test]
    fn legacy_insert_reports_duplicate_canonical_term() {
        let db = open(":memory:").expect("db");
        insert_dictionary_entry_returning(&db, "Verenu", None, None).expect("dictionary");

        let error = insert_dictionary_entry_returning(&db, "Verenu", None, None)
            .expect_err("duplicate legacy term should fail cleanly");

        assert_eq!(error.to_string(), "\"Verenu\" is already in the dictionary");
        assert_eq!(query_dictionary(&db).expect("dictionary").len(), 1);
    }

    #[test]
    fn context_rejects_duplicate_mistranscription_variants() {
        let db = open(":memory:").expect("db");
        let context = group(&db, "AI tools");

        insert_dictionary_entry_returning(&db, "@bot", Some("grok bot"), Some(context.id))
            .expect("first dictionary entry");
        let error =
            insert_dictionary_entry_returning(&db, "Boot", Some("Grok Bot, bot"), Some(context.id))
                .expect_err("duplicate variant should be rejected");

        let message = error.to_string();
        assert!(message.contains("Often mistranscribed as"));
        assert!(message.contains("@bot"));
        assert_eq!(query_dictionary_for_context(&db, context.id).unwrap().len(), 1);
    }

    #[test]
    fn editing_an_entry_checks_all_contexts_for_duplicate_variants() {
        let db = open(":memory:").expect("db");
        let context = group(&db, "AI tools");
        let first =
            insert_dictionary_entry_returning(&db, "@bot", Some("grok bot"), Some(context.id))
                .expect("first dictionary entry");
        let second =
            insert_dictionary_entry_returning(&db, "Boot", Some("boot bot"), Some(context.id))
                .expect("second dictionary entry");

        let error = update_dictionary_entry(&db, second.id, "Boot", Some("GROK BOT"))
            .expect_err("edit should reject duplicate variant");
        assert!(error.to_string().contains("@bot"));
        assert_eq!(
            query_dictionary(&db)
                .unwrap()
                .into_iter()
                .find(|entry| entry.id == first.id)
                .and_then(|entry| entry.mistake),
            Some("grok bot".to_string())
        );
    }

    #[test]
    fn legacy_edit_reports_missing_dictionary_entry() {
        let db = open(":memory:").expect("db");

        let error = update_dictionary_entry(&db, 999, "Missing", None)
            .expect_err("editing a missing entry should fail");

        assert_eq!(error.to_string(), "Dictionary entry 999 was not found");
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, Default)]
pub struct ContextStats {
    pub dictations: i64,
    pub words: i64,
    pub last_used_at: Option<String>,
}

pub fn query_context_stats(db: &Db, context_id: i64) -> Result<ContextStats> {
    let conn = lock_conn(db)?;
    conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(words), 0), MAX(created_at)
         FROM transcriptions WHERE context_id = ?1",
        params![context_id],
        |row| {
            Ok(ContextStats {
                dictations: row.get(0)?,
                words: row.get(1)?,
                last_used_at: row.get(2)?,
            })
        },
    )
    .map_err(Into::into)
}
