use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

use super::*;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct Snippet {
    pub id: i64,
    pub trigger: String,
    pub expansion: String,
    pub instructions: String,
    pub use_count: i64,
    pub created_at: String,
    /// True when this row is also available through Everywhere inheritance.
    #[serde(default)]
    pub inherited_from_everywhere: bool,
    /// True when the active group has its own assignment for this row.
    #[serde(default)]
    pub assigned_to_context: bool,
}

fn snippet_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Snippet> {
    Ok(Snippet {
        id: row.get(0)?,
        trigger: row.get(1)?,
        expansion: row.get(2)?,
        instructions: row.get(3)?,
        use_count: row.get(4)?,
        created_at: row.get(5)?,
        inherited_from_everywhere: false,
        assigned_to_context: false,
    })
}

fn normalize_snippet(
    trigger: &str,
    expansion: &str,
    instructions: &str,
) -> Result<(String, String, String)> {
    let trigger = require_nonempty_trimmed("Trigger", trigger)?;
    validate_char_limit("Trigger", &trigger, SNIPPET_TRIGGER_CHAR_LIMIT)?;
    let expansion = normalize_multiline(expansion);
    if expansion.is_empty() {
        anyhow::bail!("Expansion cannot be empty");
    }
    validate_char_limit("Expansion", &expansion, SNIPPET_EXPANSION_CHAR_LIMIT)?;
    let instructions = normalize_multiline(instructions);
    validate_char_limit(
        "Cleanup instructions",
        &instructions,
        SNIPPET_INSTRUCTIONS_CHAR_LIMIT,
    )?;
    Ok((trigger, expansion, instructions))
}

#[cfg(test)]
pub fn insert_snippet(db: &Db, trigger: &str, expansion: &str, instructions: &str) -> Result<()> {
    insert_snippet_returning(db, trigger, expansion, instructions, None)?;
    Ok(())
}

pub fn insert_snippet_returning(
    db: &Db,
    trigger: &str,
    expansion: &str,
    instructions: &str,
    context_id: Option<i64>,
) -> Result<CreatedRecordMeta> {
    let mut conn = lock_conn(db)?;
    let tx = conn.transaction()?;
    let created = insert_snippet_returning_conn(&tx, trigger, expansion, instructions, context_id)?;
    tx.commit()?;
    Ok(created)
}

fn assign_snippet_conn(conn: &rusqlite::Connection, context_id: i64, snippet_id: i64) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO snippet_contexts (context_id, snippet_id) VALUES (?1, ?2)",
        params![context_id, snippet_id],
    )?;
    Ok(())
}

pub fn insert_snippet_returning_conn(
    conn: &rusqlite::Connection,
    trigger: &str,
    expansion: &str,
    instructions: &str,
    context_id: Option<i64>,
) -> Result<CreatedRecordMeta> {
    let (normalized_trigger, normalized_expansion, normalized_instructions) =
        normalize_snippet(trigger, expansion, instructions)?;

    let everywhere_id = ensure_everywhere_context_conn(conn)?;
    let target_context = context_id.filter(|id| *id != everywhere_id);

    if let Some(target_context) = target_context {
        let existing: Option<(i64, String, String, String)> = conn
            .query_row(
                "SELECT id, expansion, instructions, created_at FROM snippets WHERE trigger = ?1",
                params![normalized_trigger],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        if let Some((id, expansion, instructions, created_at)) = existing {
            if row_exists(
                conn,
                "SELECT 1 FROM snippet_contexts WHERE context_id = ?1 AND snippet_id = ?2",
                params![target_context, id],
            )? {
                anyhow::bail!("\"{normalized_trigger}\" is already in this context");
            }
            if expansion != normalized_expansion || instructions != normalized_instructions {
                anyhow::bail!("\"{normalized_trigger}\" already exists with different content");
            }
            assign_snippet_conn(conn, target_context, id)?;
            return Ok(CreatedRecordMeta { id, created_at });
        }
    }

    conn.execute(
        "INSERT INTO snippets (trigger, expansion, instructions) VALUES (?1, ?2, ?3)",
        params![
            normalized_trigger,
            normalized_expansion,
            normalized_instructions
        ],
    )?;
    let id = conn.last_insert_rowid();
    assign_snippet_conn(conn, target_context.unwrap_or(everywhere_id), id)?;
    let created_at = conn.query_row(
        "SELECT created_at FROM snippets WHERE id=?1",
        params![id],
        |r| r.get(0),
    )?;
    invalidate_snippet_cache();
    Ok(CreatedRecordMeta { id, created_at })
}

#[cfg(test)]
pub fn update_snippet(
    db: &Db,
    id: i64,
    trigger: &str,
    expansion: &str,
    instructions: &str,
) -> Result<()> {
    update_snippet_if_unchanged(db, id, trigger, expansion, instructions, None)
}

#[derive(serde::Deserialize)]
pub struct ExpectedSnippet {
    pub trigger: String,
    pub expansion: String,
    pub instructions: String,
}

#[derive(serde::Deserialize)]
pub struct SnippetMoveEdit {
    pub id: i64,
    pub expected: ExpectedSnippet,
    pub expansion: String,
    pub instructions: String,
}

const SNIPPET_CHANGED: &str =
    "This snippet changed while you were editing. Close and reopen it before saving.";

fn require_snippet_unchanged(
    conn: &rusqlite::Connection,
    id: i64,
    expected: &ExpectedSnippet,
) -> Result<()> {
    if !row_exists(
        conn,
        "SELECT 1 FROM snippets WHERE id = ?1 AND trigger = ?2 COLLATE BINARY
            AND expansion = ?3 COLLATE BINARY AND instructions = ?4 COLLATE BINARY",
        params![id, expected.trigger, expected.expansion, expected.instructions],
    )? {
        anyhow::bail!(SNIPPET_CHANGED);
    }
    Ok(())
}

pub fn update_snippet_if_unchanged(
    db: &Db, id: i64, trigger: &str, expansion: &str, instructions: &str,
    expected: Option<&ExpectedSnippet>,
) -> Result<()> {
    let mut conn = lock_conn(db)?;
    let conn = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if let Some(expected) = expected {
        require_snippet_unchanged(&conn, id, expected)?;
    }
    update_snippet_conn(&conn, id, trigger, expansion, instructions)?;
    conn.commit()?;
    invalidate_snippet_cache();
    Ok(())
}

pub(crate) fn update_snippet_conn(conn: &rusqlite::Connection, id: i64, trigger: &str, expansion: &str, instructions: &str) -> Result<()> {
    let (normalized_trigger, normalized_expansion, normalized_instructions) = normalize_snippet(trigger, expansion, instructions)?;
    let changed = conn.execute(
        "UPDATE snippets SET trigger=?2, expansion=?3, instructions=?4 WHERE id=?1",
        params![
            id,
            normalized_trigger,
            normalized_expansion,
            normalized_instructions
        ],
    )?;
    require_row_changed(changed, "Snippet", id)?;
    Ok(())
}

pub fn delete_snippet(db: &Db, id: i64) -> Result<()> {
    let mut conn = lock_conn(db)?;
    let tx = conn.transaction()?;
    delete_snippet_conn(&tx, id)?;
    tx.commit()?;
    invalidate_snippet_cache();
    Ok(())
}

pub(crate) fn delete_snippet_conn(tx: &rusqlite::Connection, id: i64) -> Result<()> {
    let changed = tx.execute("DELETE FROM snippets WHERE id=?1", params![id])?;
    require_row_changed(changed, "Snippet", id)?;
    tx.execute(
        "DELETE FROM snippet_contexts WHERE snippet_id = ?1",
        params![id],
    )?;
    Ok(())
}

pub fn query_snippets(db: &Db) -> Result<Vec<Snippet>> {
    query_all(
        &*lock_conn(db)?,
        "SELECT id, trigger, expansion, instructions, use_count, created_at \
         FROM snippets ORDER BY created_at DESC",
        [],
        snippet_from_row,
    )
}

#[cfg(test)]
pub fn query_snippets_for_context(db: &Db, context_id: i64) -> Result<Vec<Snippet>> {
    let conn = lock_conn(db)?;
    query_snippets_for_context_conn(&conn, context_id)
}

fn query_snippets_for_context_conn(
    conn: &rusqlite::Connection,
    context_id: i64,
) -> Result<Vec<Snippet>> {
    query_all(
        conn,
        "SELECT s.id, s.trigger, s.expansion, s.instructions, s.use_count, s.created_at
         FROM snippets s
         INNER JOIN snippet_contexts sc ON sc.snippet_id = s.id
         WHERE sc.context_id = ?1
         ORDER BY s.created_at DESC",
        params![context_id],
        |row| Ok(Snippet { assigned_to_context: true, ..snippet_from_row(row)? }),
    )
}

/// The effective snippet library is additive: Everywhere snippets are
/// available in every targeted group, followed by that group's own rows.
/// Triggers are globally unique, so a context cannot redefine an inherited
/// trigger with a different expansion.
pub fn query_effective_snippets_for_context(db: &Db, context_id: i64) -> Result<Vec<Snippet>> {
    let conn = lock_conn(db)?;
    let context = query_context_conn(&conn, context_id)?;
    let everywhere_id = ensure_everywhere_context_conn(&conn)?;
    let mut local = query_snippets_for_context_conn(&conn, context_id)?;
    if context.is_everywhere || context_id == everywhere_id {
        return Ok(local);
    }

    let mut effective = query_snippets_for_context_conn(&conn, everywhere_id)?;
    for snippet in &mut effective {
        snippet.inherited_from_everywhere = true;
        snippet.assigned_to_context = local.iter().any(|own| own.id == snippet.id);
    }
    local.retain(|own| !effective.iter().any(|snippet| snippet.id == own.id));
    effective.append(&mut local);
    Ok(effective)
}

/// Removes a snippet from Everywhere and assigns the existing row to a
/// specific context. The expansion, instructions, and use count remain on
/// the same global row.
pub fn move_snippet_entry_to_context(
    db: &Db,
    trigger: &str,
    target_context_id: i64,
    edit: Option<&SnippetMoveEdit>,
) -> Result<Snippet> {
    let normalized_trigger = require_nonempty_trimmed("Trigger", trigger)?;
    validate_char_limit("Trigger", &normalized_trigger, SNIPPET_TRIGGER_CHAR_LIMIT)?;

    let mut conn = lock_conn(db)?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let everywhere_id = ensure_everywhere_context_conn(&tx)?;
    if target_context_id == everywhere_id {
        anyhow::bail!("The Everywhere context cannot be the move destination");
    }
    require_context_conn(&tx, target_context_id)?;

    let snippet_id: i64 = tx
        .query_row(
            "SELECT id FROM snippets WHERE trigger = ?1",
            params![normalized_trigger],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| anyhow::anyhow!("\"{normalized_trigger}\" was not found"))?;
    if let Some(edit) = edit {
        if snippet_id != edit.id {
            anyhow::bail!(SNIPPET_CHANGED);
        }
        require_snippet_unchanged(&tx, snippet_id, &edit.expected)?;
        let (_, expansion, instructions) = normalize_snippet(&normalized_trigger, &edit.expansion, &edit.instructions)?;
        tx.execute("UPDATE snippets SET expansion=?2, instructions=?3 WHERE id=?1", params![snippet_id, expansion, instructions])?;
    }
    let removed = tx.execute(
        "DELETE FROM snippet_contexts WHERE context_id = ?1 AND snippet_id = ?2",
        params![everywhere_id, snippet_id],
    )?;
    if removed == 0 {
        anyhow::bail!("\"{normalized_trigger}\" is not assigned to Everywhere");
    }
    assign_snippet_conn(&tx, target_context_id, snippet_id)?;
    let snippet = tx.query_row(
        "SELECT id, trigger, expansion, instructions, use_count, created_at
         FROM snippets WHERE id = ?1",
        params![snippet_id],
        snippet_from_row,
    )?;
    tx.commit()?;
    invalidate_snippet_cache();
    Ok(snippet)
}

pub fn increment_snippet_use_counts(db: &Db, counts: &[(i64, i64)]) -> Result<()> {
    if counts.is_empty() {
        return Ok(());
    }
    let mut conn = lock_conn(db)?;
    let tx = conn.transaction()?;
    {
        let mut stmt = tx.prepare("UPDATE snippets SET use_count = use_count + ?2 WHERE id=?1")?;
        for (id, count) in counts.iter().copied() {
            if count <= 0 {
                continue;
            }
            stmt.execute(params![id, count])?;
            super::library_usage::record_library_usage_conn(&tx, "snippet", id, count)?;
        }
    }
    tx.commit()?;
    Ok(())
}
