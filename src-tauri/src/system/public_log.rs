//! What the `diagnostics` permission may show of a log message.
//!
//! A formatted message can hold anything its arguments held: an error that quotes a
//! provider's answer, a window title, dictated text. So nothing is searched for and
//! removed. The message is rebuilt from the format string in Verenu's own source, and
//! an argument is shown only if its name and its shape are both listed here.

use super::diagnostics::{LogLevel, Origin, StructuredLogEntry};
use serde::Serialize;

const HIDDEN: &str = "…";

/// Arguments that name a fixed state, or a provider or model the user selected.
const NAMES: &[&str] = &[
    "provider", "model", "result", "kind", "language", "case_decision", "context_state",
    "probe_source", "selection_state", "finish_reason", "stop_reason", "source",
];

/// Arguments that count or measure something.
const MEASURES: &[&str] = &[
    "gen", "generation", "id", "index", "attempt", "status", "words", "chars", "lines", "count",
    "samples", "clips", "entries", "level", "progress", "duration", "rms", "words_per_sec",
];
const MEASURE_SUFFIXES: &[&str] = &[
    "_ms", "_secs", "_seconds", "_chars", "_bytes", "_len", "_lines", "_words", "_count", "_tokens",
    "_rms", "_gain", "_level", "_entries", "_samples", "_before", "_after",
];

pub struct PublicMessage {
    /// The format string with every argument hidden. Stable across occurrences.
    pub template: String,
    pub text: String,
}

/// `None` when no log call in `file` could have produced `message`, which includes
/// every message from a dependency.
pub fn message(file: Option<&str>, message: &str) -> Option<PublicMessage> {
    verenu_log_templates::in_file(file?)
        .iter()
        .filter_map(|template| render(template, message))
        .max_by_key(|(literal, _)| *literal)
        .map(|(_, message)| message)
}

#[derive(Serialize)]
pub struct PublicLog {
    timestamp_ms: u64,
    level: LogLevel,
    subsystem: String,
    /// Source file and line of the log call.
    source: Option<String>,
    message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<&'static str>,
}

pub fn log_entry(entry: &StructuredLogEntry) -> PublicLog {
    let warning = matches!(entry.level, LogLevel::Warn | LogLevel::Error);
    PublicLog {
        timestamp_ms: entry.timestamp_ms,
        level: entry.level,
        subsystem: entry.subsystem.clone(),
        source: source(entry.origin),
        message: message(entry.origin.map(|(file, _)| file), &entry.message).map(|message| message.text),
        category: warning.then(|| super::diagnostic_journal::failure_category(&entry.message)),
    }
}

/// A file in this repository. A dependency's path can include the build machine's folders.
fn source(origin: Origin) -> Option<String> {
    origin.filter(|(file, _)| file.starts_with("src")).map(|(file, line)| format!("{}:{line}", file.replace('\\', "/")))
}

pub struct PublicFailure {
    pub category: &'static str,
    pub source: Option<String>,
    pub cause: Option<String>,
    /// Built from fixed text only: a hash of the real cause would let a reader confirm a guess.
    pub fingerprint: String,
}

pub fn failure(origin: Origin, subsystem: &str, operation: Option<&str>, cause: &str) -> PublicFailure {
    let category = super::diagnostic_journal::failure_category(cause);
    let message = message(origin.map(|(file, _)| file), cause);
    let template = message.as_ref().map_or("", |message| &message.template);
    PublicFailure {
        category,
        source: source(origin),
        fingerprint: super::diagnostics::failure_fingerprint(subsystem, operation, None, Some(category), template),
        cause: message.map(|message| message.text),
    }
}

/// Splits a format string into its literal parts; an argument sits between two parts.
fn literal_parts(template: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut chars = template.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' if chars.peek() == Some(&c) => {
                chars.next();
                parts.last_mut().unwrap().push(c);
            }
            '{' => {
                chars.by_ref().find(|c| *c == '}');
                parts.push(String::new());
            }
            _ => parts.last_mut().unwrap().push(c),
        }
    }
    parts
}

fn render(template: &str, message: &str) -> Option<(usize, PublicMessage)> {
    let parts = literal_parts(template.trim());
    let length: usize = parts.iter().map(|part| part.trim().len()).sum();
    if length == 0 {
        return None;
    }
    // Stored messages are trimmed, and cut at a fixed length.
    let cut = message.chars().count() >= super::diagnostics::MAX_MESSAGE_CHARS;
    let mut rest = message.strip_prefix(parts[0].trim_end())?.trim_start();
    let mut text = parts[0].clone();
    // Once an argument holds free text, the text itself could contain the next literal
    // part, so nothing after it can be matched to an argument with certainty.
    let mut aligned = true;
    for (index, pair) in parts.windows(2).enumerate() {
        let (before, after) = (pair[0].as_str(), pair[1].as_str());
        let end = if index + 2 == parts.len() {
            rest.strip_suffix(after).map(str::len)
        } else if after.trim().is_empty() {
            rest.find(char::is_whitespace)
        } else {
            rest.find(after.trim_end())
        };
        let end = end.or(cut.then_some(rest.len()))?;
        let value = &rest[..end];
        aligned &= !value.contains(|c: char| c.is_whitespace() || c == '"');
        text.push_str(if aligned && may_show(before, value) { value } else { HIDDEN });
        text.push_str(after);
        rest = &rest[end..];
        rest = rest.strip_prefix(after.trim_end()).unwrap_or_default().trim_start();
    }
    rest.is_empty()
        .then(|| (length, PublicMessage { template: parts.join(HIDDEN), text }))
}

fn may_show(before: &str, value: &str) -> bool {
    let Some(named) = before.strip_suffix('=') else { return false };
    let start = named.rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_').map_or(0, |index| index + 1);
    let name = &named[start..];
    if NAMES.contains(&name) {
        return is_identifier(value);
    }
    matches!(value, "true" | "false")
        || ((MEASURES.contains(&name) || MEASURE_SUFFIXES.iter().any(|suffix| name.ends_with(suffix)))
            && value.len() <= 20
            && value.starts_with(|c: char| c.is_ascii_digit() || c == '-')
            && value.parse::<f64>().is_ok())
}

/// The shape of a provider id, a model id or a fixed state name.
pub fn is_identifier(value: &str) -> bool {
    (1..=96).contains(&value.len())
        && value.bytes().all(|c| c.is_ascii_alphanumeric() || b"-_.:/@+".contains(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CANARY: &str = "velvet otter parade";

    fn shown(template: &str, message: &str) -> Option<String> {
        render(template, message).map(|(_, message)| message.text)
    }

    #[test]
    fn listed_arguments_are_shown_and_all_others_are_hidden() {
        assert_eq!(
            shown(
                "pipeline: provider failed gen={} provider={} model={} retryable={} error={}",
                &format!("pipeline: provider failed gen=3 provider=groq model=openai/gpt-oss-20b retryable=true error={CANARY}"),
            )
            .unwrap(),
            "pipeline: provider failed gen=3 provider=groq model=openai/gpt-oss-20b retryable=true error=…"
        );
        assert_eq!(shown("window {title:?} width={w}", "window \"private\" width=3").unwrap(), "window … width=…");
        assert_eq!(shown("ready", "ready").unwrap(), "ready");
        assert_eq!(shown("literal {{braces}} count={n}", "literal {braces} count=2").unwrap(), "literal {braces} count=2");
        assert!(shown("ready", "not ready").is_none());
        assert!(shown("ready", &format!("ready {CANARY}")).is_none());
        assert!(shown("{}", CANARY).is_none());
        assert!(shown("{error} {detail}", CANARY).is_none());
    }

    #[test]
    fn dictated_text_cannot_pose_as_a_later_argument() {
        let text = "secret words=4821 provider=velvet";
        assert_eq!(
            shown("raw=\"{}\" words={} provider={}", &format!("raw=\"{text}\" words=3 provider=groq")).unwrap(),
            "raw=\"…\" words=… provider=…"
        );
    }

    #[test]
    fn a_name_alone_does_not_open_an_argument() {
        assert_eq!(shown("gen={} provider={}", "gen=velvet provider=groq").unwrap(), "gen=… provider=groq");
        assert_eq!(shown("text={}", "text=4821").unwrap(), "text=…");
        assert_eq!(shown("model={}", "model=two words").unwrap(), "model=…");
    }

    #[test]
    fn the_format_strings_of_this_source_tree_are_known() {
        let templates = verenu_log_templates::in_file("src/pipeline/mod.rs");
        assert!(templates.iter().any(|template| template.starts_with("pipeline: completed gen=")));
        assert_eq!(templates, verenu_log_templates::in_file("src\\pipeline\\mod.rs"));
        assert!(message(None, CANARY).is_none());
        assert!(message(Some("/registry/dependency/src/lib.rs"), CANARY).is_none());
        assert!(message(Some("src/pipeline/mod.rs"), CANARY).is_none());
    }
}
