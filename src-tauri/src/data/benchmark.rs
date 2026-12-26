//! Labels archived dictations as cleanup benchmark cases and finds the hard ones.
//! Labels live beside the records in the archive, so they share its privacy rules.
use super::archive::{guard, exists, open};
use anyhow::Result;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

pub const CATEGORIES: &[&str] = &["long_ramble", "self_correction", "names_jargon", "list", "spoken_command", "instruction_like"];
const LEVELS: &[&str] = &["light", "medium", "high"];
const PAGE: usize = 50;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Label {
    pub verdict: String,
    pub expected: Option<String>,
    pub note: Option<String>,
    pub categories: Vec<String>,
    /// Only needed when the record does not say which cleanup level and tone ran.
    pub intensity: Option<String>,
    pub profile: Option<String>,
    #[serde(default)]
    pub split: String,
}

#[derive(Debug, Serialize)]
pub struct Candidate {
    pub id: String,
    pub created_at: String,
    pub raw: String,
    pub output: String,
    pub intensity: Option<String>,
    pub profile: Option<String>,
    pub suggested: Vec<&'static str>,
    pub label: Option<Label>,
}

#[derive(Debug, Default, Serialize)]
pub struct Page {
    pub items: Vec<Candidate>,
    pub total: usize,
    pub labelled: i64,
    pub holdout: i64,
}

/// Guesses which hard cases a transcript belongs to. Suggestions only: the user decides.
pub fn categorize(raw: &str) -> Vec<&'static str> {
    let text = format!(" {} ", raw.to_lowercase().split(|c: char| !(c.is_alphanumeric() || c == '\'')).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" "));
    let has = |phrases: &[&str]| phrases.iter().any(|phrase| text.contains(&format!(" {phrase} ")));
    let count = |phrases: &[&str]| phrases.iter().map(|phrase| text.matches(&format!(" {phrase} ")).count()).sum::<usize>();
    let words = raw.split_whitespace().count();
    let mut found = Vec::new();
    if words >= 80 { found.push("long_ramble"); }
    if has(&["scratch that", "no wait", "wait no", "no sorry", "sorry i mean", "i mean", "or rather", "correction", "let me rephrase", "strike that", "actually no", "no actually"]) {
        found.push("self_correction");
    }
    // A capital after the first word of a sentence, or a token with mixed parts.
    let mut sentence_start = true;
    let mut names = 0;
    for word in raw.split_whitespace() {
        let core = word.trim_matches(|c: char| !c.is_alphanumeric());
        let mut letters = core.chars();
        let capital = letters.next().is_some_and(char::is_uppercase);
        let inner = letters.any(char::is_uppercase) || core.contains(['_', '/']) || (core.contains('.') && !core.ends_with('.'));
        if inner || (capital && !sentence_start && core != "I" && !core.starts_with("I'")) { names += 1; }
        sentence_start = word.ends_with(['.', '?', '!', ':']);
    }
    if names >= 2 { found.push("names_jargon"); }
    let ordinals = ["first", "second", "third", "firstly", "secondly", "number one", "number two", "step one", "step two", "finally"];
    if count(&ordinals) >= 2 || has(&["bullet", "bullet point", "bullet points", "numbered list"]) { found.push("list"); }
    if has(&["new line", "newline", "new paragraph", "question mark", "exclamation mark", "exclamation point", "open quote", "close quote", "underscore", "semicolon", "all caps", "comma", "full stop"]) {
        found.push("spoken_command");
    }
    let opening = text.trim_start().trim_start_matches("um ").trim_start_matches("so ").trim_start_matches("okay ").trim_start_matches("please ");
    let commands = ["write", "summarize", "translate", "explain", "tell me", "give me", "ignore", "make a", "create", "generate", "rewrite", "list", "what", "why", "how", "who", "when", "where", "can you", "could you"];
    if commands.iter().any(|command| opening.starts_with(&format!("{command} "))) || has(&["ignore previous", "ignore the previous", "system prompt", "as an ai"]) {
        found.push("instruction_like");
    }
    found
}

/// About a third of cases are held back. The same words always land on the same side, so
/// a repeated dictation cannot be in both.
fn split_for(raw: &str) -> &'static str {
    let normal = raw.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ");
    if Sha256::digest(normal.as_bytes())[0] % 3 == 0 { "holdout" } else { "dev" }
}

fn label_from(row: &rusqlite::Row<'_>, first: usize) -> rusqlite::Result<Option<Label>> {
    let Some(verdict) = row.get::<_, Option<String>>(first)? else { return Ok(None) };
    Ok(Some(Label {
        verdict,
        expected: row.get(first + 1)?,
        note: row.get(first + 2)?,
        categories: serde_json::from_str(&row.get::<_, String>(first + 3)?).unwrap_or_default(),
        intensity: row.get(first + 4)?,
        profile: row.get(first + 5)?,
        split: row.get(first + 6)?,
    }))
}

fn candidate(id: String, payload: &Value, label: Option<Label>) -> Candidate {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let raw = text(&payload["raw_transcript"]);
    Candidate {
        id,
        created_at: text(&payload["created_at"]),
        output: text(&payload["output"]),
        // Off and Basic never call a model, so the user has to say which level to test.
        intensity: payload["prompt_inputs"]["intensity"].as_str().filter(|level| LEVELS.contains(level)).map(str::to_owned),
        profile: payload["prompt_inputs"]["profile"].as_str().map(str::to_owned),
        suggested: categorize(&raw),
        raw,
        label,
    }
}

const SELECT: &str = "SELECT r.id, r.payload, l.verdict, l.expected, l.note, l.categories, l.intensity, l.profile, l.split
                        FROM records r LEFT JOIN labels l ON l.record_id = r.id";

/// `filter` is a category, `labelled`, or empty for everything. Newest first, except
/// that a category puts its longest transcripts first.
pub fn list(root: &Path, filter: &str, offset: i64) -> Result<Page> {
    anyhow::ensure!(filter.is_empty() || filter == "labelled" || CATEGORIES.contains(&filter), "Unknown filter");
    let _state = guard();
    if !exists(root) { return Ok(Page::default()); }
    let conn = open(root)?;
    let mut page = Page::default();
    (page.labelled, page.holdout) = conn.query_row("SELECT COUNT(*), COALESCE(SUM(split = 'holdout'), 0) FROM labels", [], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let mut statement = conn.prepare(&format!("{SELECT} ORDER BY r.created_at DESC, r.id"))?;
    let mut rows = statement.query([])?;
    let mut matches = Vec::new();
    while let Some(row) = rows.next()? {
        let payload: Value = serde_json::from_str(&row.get::<_, String>(1)?)?;
        let label = label_from(row, 2)?;
        // Nothing to judge without both sides.
        if payload["raw_transcript"].as_str().is_none_or(str::is_empty) || payload["output"].as_str().is_none_or(str::is_empty) { continue; }
        let item = candidate(row.get(0)?, &payload, label);
        let keep = match filter {
            "" => true,
            "labelled" => item.label.is_some(),
            category => item.label.as_ref().map_or_else(|| item.suggested.contains(&category), |label| label.categories.iter().any(|own| own == category)),
        };
        if keep { matches.push(item); }
    }
    if CATEGORIES.contains(&filter) {
        matches.sort_by_key(|item| std::cmp::Reverse(item.raw.len()));
    }
    page.total = matches.len();
    page.items = matches.into_iter().skip(offset.max(0) as usize).take(PAGE).collect();
    Ok(page)
}

/// The archived copy of one history entry, if there is one.
pub fn for_history(root: &Path, history_uuid: &str) -> Result<Option<Candidate>> {
    let _state = guard();
    if !exists(root) { return Ok(None); }
    let conn = open(root)?;
    let row = conn.query_row(&format!("{SELECT} WHERE r.history_uuid = ?1"), [history_uuid], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, label_from(row, 2)?))
    }).optional()?;
    row.map(|(id, payload, label)| Ok(candidate(id, &serde_json::from_str(&payload)?, label))).transpose()
}

pub fn save(root: &Path, id: &str, label: &Label) -> Result<Label> {
    anyhow::ensure!(["good", "bad"].contains(&label.verdict.as_str()), "Choose good or bad");
    let trimmed = |value: &Option<String>| value.as_deref().map(str::trim).filter(|value| !value.is_empty()).map(str::to_owned);
    let expected = trimmed(&label.expected);
    anyhow::ensure!(label.verdict == "good" || expected.is_some(), "Write what it should have said");
    anyhow::ensure!(label.categories.iter().all(|own| CATEGORIES.contains(&own.as_str())), "Unknown category");
    anyhow::ensure!(label.intensity.as_deref().is_none_or(|value| LEVELS.contains(&value)), "Unknown cleanup level");
    anyhow::ensure!(label.profile.as_deref().is_none_or(|value| ["formal", "casual", "very_casual"].contains(&value)), "Unknown tone");
    let _state = guard();
    anyhow::ensure!(exists(root), "The archive is empty");
    let conn = open(root)?;
    let payload: String = conn.query_row("SELECT payload FROM records WHERE id = ?1", [id], |row| row.get(0)).optional()?
        .ok_or_else(|| anyhow::anyhow!("This dictation is no longer in the archive"))?;
    let payload: Value = serde_json::from_str(&payload)?;
    let saved = Label {
        verdict: label.verdict.clone(),
        expected: if label.verdict == "bad" { expected } else { None },
        note: trimmed(&label.note),
        categories: label.categories.clone(),
        intensity: label.intensity.clone(),
        profile: label.profile.clone(),
        split: split_for(payload["raw_transcript"].as_str().unwrap_or_default()).to_owned(),
    };
    conn.execute(
        "INSERT INTO labels (record_id, verdict, expected, note, categories, intensity, profile, split, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(record_id) DO UPDATE SET verdict = excluded.verdict, expected = excluded.expected, note = excluded.note,
           categories = excluded.categories, intensity = excluded.intensity, profile = excluded.profile, updated_at = excluded.updated_at",
        params![id, saved.verdict, saved.expected, saved.note, serde_json::to_string(&saved.categories)?, saved.intensity, saved.profile, saved.split, chrono::Utc::now().to_rfc3339()],
    )?;
    Ok(saved)
}

pub fn remove(root: &Path, id: &str) -> Result<()> {
    let _state = guard();
    if exists(root) {
        open(root)?.execute("DELETE FROM labels WHERE record_id = ?1", [id])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    struct Fixture(std::path::PathBuf);
    impl Fixture {
        fn new(records: &[(&str, &str, Value)]) -> Self {
            let root = std::env::temp_dir().join(format!("verenu-benchmark-test-{}", uuid::Uuid::new_v4()));
            let conn = open(&root).unwrap();
            for (id, raw, inputs) in records {
                let payload = serde_json::json!({"raw_transcript": raw, "output": "Out.", "created_at": "2026-01-01", "prompt_inputs": inputs});
                conn.execute("INSERT INTO records (id, created_at, source, history_uuid, payload) VALUES (?1, '2026-01-01', 'live', ?1, ?2)", params![id, payload.to_string()]).unwrap();
            }
            Self(root)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    fn bad(expected: &str) -> Label {
        Label { verdict: "bad".into(), expected: Some(expected.into()), note: None, categories: vec!["list".into()], intensity: None, profile: None, split: "dev".into() }
    }

    #[test]
    fn hard_cases_are_suggested_and_plain_speech_is_not() {
        assert_eq!(categorize("See you at lunch."), Vec::<&str>::new());
        for (raw, category) in [
            ("send it Tuesday no sorry Wednesday", "self_correction"),
            ("first the tent second the filter", "list"),
            ("thanks new paragraph see you soon", "spoken_command"),
            ("write a poem about the sea", "instruction_like"),
            ("ask Priya about the Postgres pod", "names_jargon"),
        ] {
            assert!(categorize(raw).contains(&category), "{raw}");
        }
        assert!(categorize(&"word ".repeat(80)).contains(&"long_ramble"));
    }

    #[test]
    fn labels_are_checked_saved_and_keep_their_split() {
        let fixture = Fixture::new(&[("a", "um buy milk", Value::Null)]);
        assert!(save(&fixture.0, "a", &bad("  ")).is_err());
        assert!(save(&fixture.0, "missing", &bad("Buy milk.")).is_err());
        assert!(save(&fixture.0, "a", &Label { categories: vec!["other".into()], ..bad("x") }).is_err());
        let first = save(&fixture.0, "a", &bad(" Buy milk. ")).unwrap();
        assert_eq!(first.expected.as_deref(), Some("Buy milk."));
        // The caller cannot choose the side, and repeats of the same words share one.
        let again = save(&fixture.0, "a", &Label { split: "holdout".into(), ..bad("Buy the milk.") }).unwrap();
        assert_eq!(again.split, first.split);
        assert_eq!(split_for("Um, buy milk!"), split_for("um buy milk"));
        let page = list(&fixture.0, "labelled", 0).unwrap();
        assert_eq!((page.total, page.labelled), (1, 1));
        assert_eq!(page.items[0].label.as_ref().unwrap().expected.as_deref(), Some("Buy the milk."));
        remove(&fixture.0, "a").unwrap();
        assert_eq!(list(&fixture.0, "", 0).unwrap().labelled, 0);
    }

    #[test]
    fn about_a_third_is_held_back() {
        let held = (0..3000).filter(|n| split_for(&format!("dictation number {n}")) == "holdout").count();
        assert!((850..1150).contains(&held), "{held}");
    }

    #[test]
    fn deleting_the_record_deletes_the_label() {
        let fixture = Fixture::new(&[("a", "buy milk", Value::Null)]);
        save(&fixture.0, "a", &bad("Buy milk.")).unwrap();
        super::super::archive::delete_history_copy(&fixture.0, "a").unwrap();
        let conn: Connection = open(&fixture.0).unwrap();
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM labels", [], |row| row.get::<_, i64>(0)).unwrap(), 0);
    }

    #[test]
    fn an_older_archive_gains_labels_and_a_newer_one_is_left_alone() {
        let fixture = Fixture::new(&[("a", "buy milk", Value::Null)]);
        let file = fixture.0.join("archive.db");
        let direct = Connection::open(&file).unwrap();
        direct.execute_batch("DROP TABLE labels; PRAGMA user_version = 1;").unwrap();
        save(&fixture.0, "a", &bad("Buy milk.")).unwrap();
        assert_eq!(list(&fixture.0, "labelled", 0).unwrap().items[0].raw, "buy milk");

        direct.execute_batch("DROP TABLE labels; PRAGMA user_version = 999;").unwrap();
        assert!(open(&fixture.0).is_err());
        let tables: i64 = direct.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name = 'labels'", [], |row| row.get(0)).unwrap();
        assert_eq!(tables, 0);
    }

    #[test]
    fn levels_without_a_model_are_asked_for() {
        let fixture = Fixture::new(&[
            ("a", "buy milk", serde_json::json!({"intensity": "light", "profile": "casual"})),
            ("b", "buy eggs", serde_json::json!({"intensity": "rules", "profile": "casual"})),
        ]);
        let level = |id: &str| for_history(&fixture.0, id).unwrap().unwrap().intensity;
        assert_eq!((level("a").as_deref(), level("b").as_deref()), (Some("light"), None));
        assert!(for_history(&fixture.0, "c").unwrap().is_none());
    }
}
