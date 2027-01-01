use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use chrono::Local;
use log::{LevelFilter, Log, Metadata, Record};
use tauri::{AppHandle, Emitter, Manager};

const MAX_LOG_LINES: usize = 1000;
const LOG_EVENT: &str = "verenu:log";
const REDACTED_TEXT_FIELD_TOKENS: &[&str] = &[
    "raw_full=",
    "input_full=",
    "prompt_full=",
    "output_full=",
    "final_text_full=",
    "app_context_full=",
    "before_full=",
    "after_full=",
    "raw_text=",
    "clean_text=",
    "dictation=",
    "clipboard=",
    "raw=",
    "raw_preview=",
    "final_preview=",
];

static LOG_BUFFER: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();
static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
static LOGGER: SessionLogger = SessionLogger;
static VERBOSE_MODE: AtomicBool = AtomicBool::new(false);
static DEBUG_WITHHELD: AtomicUsize = AtomicUsize::new(0);
static LOG_SUBSCRIBERS: AtomicUsize = AtomicUsize::new(0);
static PARSER_WARNINGS_SUPPRESSED: AtomicUsize = AtomicUsize::new(0);
static PARSER_WARNING_SEEN: AtomicBool = AtomicBool::new(false);
static DEPENDENCY_INFO_FILTERED: AtomicUsize = AtomicUsize::new(0);

pub fn suppressed_parser_warnings() -> usize {
    PARSER_WARNINGS_SUPPRESSED.load(Ordering::Relaxed)
}

pub fn filtered_dependency_info() -> usize {
    DEPENDENCY_INFO_FILTERED.load(Ordering::Relaxed)
}

fn suppress_repeated_parser_warning(target: &str, level: log::Level, message: &str) -> bool {
    if target == "html5ever::tree_builder"
        && level == log::Level::Warn
        && message == "foster parenting not implemented"
        && PARSER_WARNING_SEEN.swap(true, Ordering::Relaxed)
    {
        PARSER_WARNINGS_SUPPRESSED.fetch_add(1, Ordering::Relaxed);
        return true;
    }
    false
}

pub fn init_early() {
    crate::system::diagnostics::init();
    #[cfg(not(target_os = "android"))]
    super::log_files::init(crate::app_data_dir().join("logs"));
    let _ = LOG_BUFFER.set(Mutex::new(VecDeque::with_capacity(MAX_LOG_LINES)));
    if log::set_logger(&LOGGER).is_ok() {
        log::set_max_level(LevelFilter::Debug);
    }
}

pub fn attach_app(app: &AppHandle) {
    #[cfg(target_os = "android")]
    super::log_files::init(crate::app_data_dir().join("logs"));
    let _ = APP_HANDLE.set(app.clone());
    log::info!("session logger initialized");
}

#[allow(dead_code)]
pub(crate) fn stop_for_deletion() -> Result<(), String> {
    super::log_files::stop()?;
    if let Some(buffer) = LOG_BUFFER.get() {
        buffer.lock().map_err(|_| "log buffer lock failed".to_string())?.clear();
    }
    Ok(())
}

pub fn recent(limit: Option<usize>) -> Vec<String> {
    let Some(buffer) = LOG_BUFFER.get() else {
        return vec![];
    };
    let Ok(guard) = buffer.lock() else {
        return vec![];
    };

    let requested = limit.unwrap_or(200).max(1);
    let count = requested.min(guard.len());
    guard
        .iter()
        .skip(guard.len().saturating_sub(count))
        .cloned()
        .collect()
}

pub fn snapshot() -> Vec<String> {
    recent(Some(MAX_LOG_LINES))
}

pub fn set_verbose(enabled: bool) {
    VERBOSE_MODE.store(enabled, Ordering::Relaxed);
    log::info!(
        "dev verbose logging {}",
        if enabled { "enabled" } else { "disabled" }
    );
}

pub fn is_verbose() -> bool {
    VERBOSE_MODE.load(Ordering::Relaxed)
}

/// Keeps verbose detail out of the log until dropped, for text that belongs to another app.
pub(crate) struct WithheldDebug(());

pub(crate) fn withhold_debug() -> WithheldDebug {
    DEBUG_WITHHELD.fetch_add(1, Ordering::SeqCst);
    WithheldDebug(())
}

impl Drop for WithheldDebug {
    fn drop(&mut self) {
        DEBUG_WITHHELD.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn subscribe_log_stream() {
    LOG_SUBSCRIBERS.fetch_add(1, Ordering::Relaxed);
}

pub fn unsubscribe_log_stream() {
    let _ = LOG_SUBSCRIBERS.try_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
        Some(count.saturating_sub(1))
    });
}

/// Nobody listens any more, whether they said so or not.
pub(crate) fn end_log_streams() {
    LOG_SUBSCRIBERS.store(0, Ordering::Relaxed);
}

/// Panic-path logging. It writes straight to the session-log channel, which is a
/// non-blocking send. It takes neither the buffer lock nor the diagnostics store, so a
/// panic raised while either is held cannot deadlock the panic hook.
pub(crate) fn record_panic_line(line: &str) {
    let timestamp = Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
    super::log_files::append(&format!("[{timestamp}] ERROR [verenu::panic] {line}"));
}

/// One startup line naming the setup that triage needs: session type, desktop, and the
/// selected providers and models. Callers pass names and ids only, never keys.
pub fn environment_summary(fields: &[(&str, Option<String>)]) -> String {
    fields
        .iter()
        .map(|(name, value)| {
            let value = value
                .as_deref()
                .map(|v| v.chars().filter(|c| !c.is_control() && !c.is_whitespace()).take(80).collect::<String>())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "unset".to_owned());
            format!("{name}={value}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn export_header() -> String {
    let now = Local::now().format("%Y-%m-%d %H:%M:%S");
    let verbose = if is_verbose() { "on" } else { "off" };
    format!(
        "Verenu diagnostics v{} ({}/{}) — exported {} — verbose logging {verbose}\n----------------------------------------------------------------",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        now
    )
}

pub fn export_to_downloads(app: &AppHandle) -> Result<String, String> {
    let downloads = app
        .path()
        .download_dir()
        .map_err(|e| format!("Failed to resolve Downloads directory: {e}"))?;
    std::fs::create_dir_all(&downloads)
        .map_err(|e| format!("Failed to create Downloads path: {e}"))?;

    let ts = Local::now().format("%Y%m%d-%H%M%S");
    let file_name = format!("verenu-logs-{ts}.txt");
    let path: PathBuf = downloads.join(file_name);
    let mut payload = export_header();
    payload.push('\n');
    payload.push_str(&snapshot().join("\n"));
    payload.push('\n');
    std::fs::write(&path, payload).map_err(|e| format!("Failed to write logs file: {e}"))?;
    Ok(path.display().to_string())
}

pub(crate) fn redact_message(input: &str) -> String {
    const MARKERS: &[&str] = &[
        "authorization:",
        "bearer ",
        "api_key=",
        "x-api-key:",
        "x-goog-api-key:",
        "?key=",
        "&key=",
        "\"api_key\":",
        "\"authorization\":",
    ];
    if !MARKERS
        .iter()
        .chain(REDACTED_TEXT_FIELD_TOKENS.iter())
        .any(|marker| find_ascii_case_insensitive_from(input, marker, 0).is_some())
    {
        return input.to_owned();
    }

    let mut out = input.to_string();
    out = redact_after_token_ci(&out, "authorization:");
    out = redact_after_token_ci(&out, "bearer ");
    out = redact_after_token_ci(&out, "api_key=");
    out = redact_after_token_ci(&out, "x-api-key:");
    out = redact_after_token_ci(&out, "x-goog-api-key:");
    out = redact_after_token_ci(&out, "?key=");
    out = redact_after_token_ci(&out, "&key=");
    out = redact_json_key_ci(&out, "api_key");
    out = redact_json_key_ci(&out, "authorization");
    for token in REDACTED_TEXT_FIELD_TOKENS {
        out = redact_quoted_field_value_ci(&out, token);
    }
    out
}

fn redact_after_token_ci(input: &str, token: &str) -> String {
    let mut cursor = 0usize;
    let mut remaining = input.to_string();

    while let Some(found_idx) = find_ascii_case_insensitive_from(&remaining, token, cursor) {
        let mut value_start = found_idx + token.len();
        while value_start < remaining.len()
            && remaining.as_bytes()[value_start].is_ascii_whitespace()
        {
            value_start += 1;
        }
        if value_start >= remaining.len() {
            break;
        }
        let end_rel = remaining[value_start..]
            .find(|ch: char| ch.is_whitespace() || ch == ',' || ch == ';' || ch == '"')
            .unwrap_or(remaining.len() - value_start);
        let end = value_start + end_rel;
        remaining.replace_range(value_start..end, "[REDACTED]");
        cursor = value_start + "[REDACTED]".len();
    }
    remaining
}

fn redact_json_key_ci(input: &str, key: &str) -> String {
    let pattern = format!("\"{}\":", key);
    let mut cursor = 0usize;
    let mut remaining = input.to_string();

    while let Some(found_idx) = find_ascii_case_insensitive_from(&remaining, &pattern, cursor) {
        let start = found_idx + pattern.len();
        let mut value_start = start;
        while value_start < remaining.len()
            && remaining.as_bytes()[value_start].is_ascii_whitespace()
        {
            value_start += 1;
        }
        if value_start < remaining.len() && remaining.as_bytes()[value_start] == b'"' {
            let content_start = value_start + 1;
            if let Some(content_end) = find_json_string_end(&remaining, content_start) {
                remaining.replace_range(content_start..content_end, "[REDACTED]");
                cursor = content_start + "[REDACTED]".len();
                continue;
            }
            // Unterminated value (for example a truncated message): treat the rest as secret.
            remaining.replace_range(content_start.., "[REDACTED]");
            break;
        }
        cursor = value_start;
    }
    remaining
}

fn redact_quoted_field_value_ci(input: &str, token: &str) -> String {
    let mut cursor = 0usize;
    let mut remaining = input.to_string();

    while let Some(found_idx) = find_ascii_case_insensitive_from(&remaining, token, cursor) {
        let mut value_start = found_idx + token.len();
        while value_start < remaining.len()
            && remaining.as_bytes()[value_start].is_ascii_whitespace()
        {
            value_start += 1;
        }

        if value_start < remaining.len() && remaining.as_bytes()[value_start] == b'"' {
            let content_start = value_start + 1;
            if let Some(content_end) = find_json_string_end(&remaining, content_start) {
                remaining.replace_range(content_start..content_end, "[REDACTED]");
                cursor = content_start + "[REDACTED]".len();
                continue;
            }
            // Unterminated value (for example a truncated message): treat the rest as secret.
            remaining.replace_range(content_start.., "[REDACTED]");
            break;
        }

        cursor = remaining[value_start..]
            .char_indices()
            .nth(1)
            .map(|(idx, _)| value_start + idx)
            .unwrap_or(remaining.len());
    }

    remaining
}

fn find_ascii_case_insensitive_from(haystack: &str, needle: &str, start: usize) -> Option<usize> {
    if needle.is_empty() || start >= haystack.len() {
        return None;
    }
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.len() > h.len().saturating_sub(start) {
        return None;
    }

    for i in start..=h.len() - n.len() {
        if !haystack.is_char_boundary(i) {
            continue;
        }
        let mut matches = true;
        for j in 0..n.len() {
            if !h[i + j].eq_ignore_ascii_case(&n[j]) {
                matches = false;
                break;
            }
        }
        if matches {
            return Some(i);
        }
    }
    None
}

fn find_json_string_end(input: &str, content_start: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    let mut i = content_start;
    let mut escaped = false;
    while i < bytes.len() {
        let b = bytes[i];
        if escaped {
            escaped = false;
            i += 1;
            continue;
        }
        if b == b'\\' {
            escaped = true;
            i += 1;
            continue;
        }
        if b == b'"' {
            return Some(i);
        }
        i += 1;
    }
    None
}

struct SessionLogger;

impl Log for SessionLogger {
    fn enabled(&self, _metadata: &Metadata) -> bool {
        true
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let verbose = is_verbose() && DEBUG_WITHHELD.load(Ordering::SeqCst) == 0;
        if !verbose && record.level() >= log::Level::Debug {
            return;
        }
        if !verbose && record.level() == log::Level::Info
            && record.target() != "verenu" && !record.target().starts_with("verenu::")
        {
            DEPENDENCY_INFO_FILTERED.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let msg = record.args().to_string();
        if suppress_repeated_parser_warning(record.target(), record.level(), &msg) {
            return;
        }
        let timestamp = Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
        let redacted = redact_message(&msg);
        let line = format!(
            "[{}] {:<5} [{}] {}", timestamp, record.level(), record.target(), redacted
        );
        super::log_files::append(&line);
        #[cfg(test)]
        if let Some(heard) = HEARD.lock().unwrap_or_else(|error| error.into_inner()).as_mut() { heard.push(line.clone()); }
        let origin = record.file_static().zip(record.line());
        let structured = crate::system::diagnostics::record_log(
            record.level().as_str(),
            record.target(),
            &redacted,
            origin,
        );
        if structured.is_some() && record.level() == log::Level::Error {
            let _ = crate::system::diagnostics::record_failure(
                crate::system::diagnostics::FailureInput {
                    origin,
                    subsystem: record.target().to_owned(),
                    cause: redacted.clone(),
                    error_category: Some("log.error".to_owned()),
                    ..Default::default()
                },
            );
        }

        if LOG_SUBSCRIBERS.load(Ordering::Relaxed) > 0 {
            if let Some(buffer) = LOG_BUFFER.get() {
                if let Ok(mut guard) = buffer.lock() {
                    guard.push_back(line.clone());
                    if guard.len() > MAX_LOG_LINES {
                        let _ = guard.pop_front();
                    }
                }
            }
            if let Some(app) = APP_HANDLE.get() {
                let _ = app.emit(LOG_EVENT, line);
                if let Some(entry) = structured {
                    let _ = app.emit("verenu:diagnostics", entry);
                }
            }
        } else if let Some(buffer) = LOG_BUFFER.get() {
            if let Ok(mut guard) = buffer.lock() {
                guard.push_back(line);
                if guard.len() > MAX_LOG_LINES {
                    let _ = guard.pop_front();
                }
            }
        }
    }

    fn flush(&self) {
        super::log_files::flush();
    }
}

/// Every line that is written while a test listens, which is from `Some` until it is taken.
#[cfg(test)]
pub(crate) static HEARD: Mutex<Option<Vec<String>>> = Mutex::new(None);

#[cfg(test)]
pub(crate) fn register_for_test() {
    let _ = log::set_logger(&LOGGER);
    log::set_max_level(LevelFilter::Debug);
}

#[cfg(test)]
mod tests {
    use super::{find_json_string_end, recent, redact_json_key_ci, LOG_BUFFER};
    use log::Log;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    // Diagnostics tests also switch verbose logging on.
    use crate::system::diagnostics::TEST_LOCK as LOGGER_TEST_LOCK;

    fn reset_buffer() {
        let _ = LOG_BUFFER.set(Mutex::new(VecDeque::new()));
        let buf = LOG_BUFFER.get().expect("buffer");
        let mut guard = buf.lock().expect("lock");
        guard.clear();
    }

    fn log_record(level: log::Level, target: &str, message: &str) {
        let args = format_args!("{message}");
        let record = log::Record::builder()
            .args(args)
            .level(level)
            .target(target)
            .build();
        super::SessionLogger.log(&record);
    }

    use super::register_for_test as ensure_logger_registered;

    fn buffer_lines() -> Vec<String> {
        recent(Some(50))
    }

    #[test]
    fn verbose_off_drops_debug_from_app_targets_too() {
        let _guard = LOGGER_TEST_LOCK.lock().expect("lock");
        reset_buffer();
        super::set_verbose(false);
        log_record(
            log::Level::Debug,
            "verenu::pipeline",
            "pipeline: stage detail",
        );
        log_record(
            log::Level::Debug,
            "hyper",
            "starting new connection: 127.0.0.1",
        );
        log_record(log::Level::Info, "verenu::pipeline", "pipeline: start");
        let lines = buffer_lines();
        assert!(
            lines.iter().all(|l| !l.contains("stage detail")),
            "app debug must not reach the buffer in non-verbose mode: {lines:?}"
        );
        assert!(
            lines.iter().all(|l| !l.contains("starting new connection")),
            "third-party debug must not reach the buffer in non-verbose mode: {lines:?}"
        );
        assert!(
            lines.iter().any(|l| l.contains("pipeline: start")),
            "info must always reach the buffer: {lines:?}"
        );
    }

    #[test]
    fn parser_warning_flood_keeps_one_and_preserves_other_warnings() {
        let _guard = LOGGER_TEST_LOCK.lock().expect("lock");
        reset_buffer();
        super::PARSER_WARNING_SEEN.store(false, std::sync::atomic::Ordering::Relaxed);
        let before = super::suppressed_parser_warnings();
        for _ in 0..1005 {
            log_record(
                log::Level::Warn, "html5ever::tree_builder", "foster parenting not implemented"
            );
        }
        log_record(log::Level::Warn, "html5ever::tree_builder", "another parser warning");
        log_record(log::Level::Info, "verenu::pipeline", "pipeline: complete");
        let lines = buffer_lines();
        assert_eq!(lines.iter().filter(|line| line.contains("foster parenting not implemented")).count(), 1);
        assert!(lines.iter().any(|line| line.contains("another parser warning")));
        assert!(lines.iter().any(|line| line.contains("[verenu::pipeline] pipeline: complete")));
        assert_eq!(super::suppressed_parser_warnings() - before, 1004);
    }

    #[test]
    fn verbose_detail_is_withheld_while_an_app_dictates() {
        let _guard = LOGGER_TEST_LOCK.lock().expect("lock");
        reset_buffer();
        super::set_verbose(true);
        let withheld = super::withhold_debug();
        log_record(log::Level::Debug, "verenu::pipeline", "private detail");
        log_record(log::Level::Info, "dependency", "private detail");
        drop(withheld);
        log_record(log::Level::Debug, "verenu::pipeline", "normal detail");
        super::set_verbose(false);
        let lines = buffer_lines();
        assert!(lines.iter().all(|l| !l.contains("private detail")));
        assert!(lines.iter().any(|l| l.contains("normal detail")));
    }

    #[test]
    fn verbose_on_keeps_app_debug() {
        let _guard = LOGGER_TEST_LOCK.lock().expect("lock");
        reset_buffer();
        super::set_verbose(true);
        log_record(
            log::Level::Debug,
            "verenu::pipeline",
            "pipeline: stage detail",
        );
        super::set_verbose(false);
        assert!(
            buffer_lines().iter().any(|l| l.contains("stage detail")),
            "app debug must reach the buffer in verbose mode"
        );
    }

    #[test]
    fn dependency_info_is_filtered_by_default_but_warnings_and_verbose_info_remain() {
        let _guard = LOGGER_TEST_LOCK.lock().expect("lock");
        reset_buffer();
        super::set_verbose(false);
        let before = super::filtered_dependency_info();
        for _ in 0..1005 {
            log_record(log::Level::Info, "ort::logging", "runtime detail");
        }
        log_record(log::Level::Warn, "ort::logging", "runtime warning");
        log_record(log::Level::Info, "verenu::pipeline", "pipeline result");
        super::set_verbose(true);
        log_record(log::Level::Info, "ort::logging", "verbose runtime detail");
        super::set_verbose(false);
        let lines = buffer_lines();
        assert_eq!(super::filtered_dependency_info() - before, 1005);
        assert!(lines.iter().any(|line| line.contains("runtime warning")));
        assert!(lines.iter().any(|line| line.contains("pipeline result")));
        assert!(lines.iter().any(|line| line.contains("verbose runtime detail")));
    }

    #[test]
    fn verbose_toggle_writes_a_marker() {
        let _guard = LOGGER_TEST_LOCK.lock().expect("lock");
        reset_buffer();
        ensure_logger_registered();
        super::set_verbose(true);
        super::set_verbose(false);
        let lines = buffer_lines();
        assert!(lines.iter().any(|l| l.contains("verbose logging enabled")));
        assert!(lines.iter().any(|l| l.contains("verbose logging disabled")));
    }

    #[test]
    fn environment_summary_names_each_field_and_drops_whitespace() {
        let line = super::environment_summary(&[
            ("session", Some("wayland".to_owned())),
            ("desktop", None),
            ("transcription_provider", Some("groq\nextra".to_owned())),
            ("cleanup_model", Some(" ".to_owned())),
        ]);
        assert_eq!(
            line,
            "session=wayland desktop=unset transcription_provider=groqextra cleanup_model=unset"
        );
        let long = super::environment_summary(&[("model", Some("m".repeat(200)))]);
        assert_eq!(long, format!("model={}", "m".repeat(80)));
    }

    #[test]
    fn export_header_carries_metadata_only() {
        let _guard = LOGGER_TEST_LOCK.lock().expect("lock");
        super::set_verbose(false);
        let header = super::export_header();
        assert!(header.contains(env!("CARGO_PKG_VERSION")));
        assert!(header.contains(std::env::consts::OS));
        assert!(header.contains("verbose logging off"));
        assert!(!header.contains("api_key"));
        assert!(!header.contains("C:\\"));
        assert!(!header.contains("/Users/"));
    }

    #[test]
    fn redacts_json_value_with_escaped_quote() {
        let input = r#"{"api_key":"abc\"def","other":"ok"}"#;
        let out = redact_json_key_ci(input, "api_key");
        assert!(out.contains(r#""api_key":"[REDACTED]""#));
        assert!(!out.contains(r#"abc\"def"#));
    }

    #[test]
    fn json_string_end_handles_escape_sequences() {
        let s = r#""abc\"def""#;
        let end = find_json_string_end(s, 1).expect("expected end quote");
        assert_eq!(&s[end..=end], "\"");
    }

    #[test]
    fn redacts_unterminated_sensitive_values() {
        for input in [
            r#"failed {"api_key": "sk-SECRET123"#,
            r#"failed {"authorization": "Bearer SECRET123"#,
        ] {
            let out = super::redact_message(input);
            assert!(!out.contains("SECRET"), "leaked: {out}");
            assert!(out.contains("[REDACTED]"));
        }
        let out = super::redact_message(r#"{"api_key": "abc", "model": "x"}"#);
        assert_eq!(out, r#"{"api_key": "[REDACTED]", "model": "x"}"#);
    }

    #[test]
    fn redacts_google_url_key_query_param() {
        let input = "POST https://generativelanguage.googleapis.com/v1beta/models/gemini:generateContent?key=AIzaSECRET status=200";
        let out = super::redact_message(input);
        assert!(!out.contains("AIzaSECRET"));
        assert!(out.contains("key=[REDACTED]"));
    }

    #[test]
    fn does_not_redact_unrelated_key_param() {
        let input = "cleanup cache key=mysession123 stored";
        let out = super::redact_message(input);
        assert!(out.contains("mysession123"));
    }

    #[test]
    fn redacts_verbose_dictation_fields() {
        let input = r#"pipeline: transcription raw_full="my private dictated text""#;
        let out = super::redact_message(input);
        assert!(!out.contains("my private dictated text"));
        assert!(out.contains(r#"raw_full="[REDACTED]""#));
    }

    #[test]
    fn redacts_dictation_preview_fields() {
        let input = r#"pipeline: transcription ok raw_preview="hello world" final_preview="hello world!" before_full="raw dictation" after_full="cleaned text" raw="dropped hallucination""#;
        let out = super::redact_message(input);
        assert!(!out.contains("hello world"));
        assert!(!out.contains("cleaned text"));
        assert!(!out.contains("dropped hallucination"));
        assert!(out.contains(r#"raw_preview="[REDACTED]""#));
        assert!(out.contains(r#"final_preview="[REDACTED]""#));
        assert!(out.contains(r#"before_full="[REDACTED]""#));
        assert!(out.contains(r#"after_full="[REDACTED]""#));
    }

    #[test]
    fn redact_leaves_unquoted_raw_metrics_alone() {
        let input = "pipeline: raw=7 rms=0.0042 raw_rms=0.0012";
        let out = super::redact_message(input);
        assert!(out.contains("raw=7"));
        assert!(out.contains("raw_rms=0.0012"));
    }

    #[test]
    fn provider_body_previews_keep_diagnostics_but_redact_secrets() {
        let input = r#"transcription: unauthorized body_preview="{\"error\":\"model not found\"}""#;
        let out = super::redact_message(input);
        assert!(
            out.contains("model not found"),
            "diagnostics preserved: {out}"
        );
        assert!(out.contains("unauthorized"));
    }

    #[test]
    fn redacts_auth_urls_within_body_previews() {
        let input = r#"cleanup: error body_preview="{\"detail\":\"invalid ?key=AIzaSECRET\"}""#;
        let out = super::redact_message(input);
        assert!(!out.contains("AIzaSECRET"));
    }

    #[test]
    fn recent_returns_tail_in_order() {
        let _guard = LOGGER_TEST_LOCK.lock().expect("lock");
        let _ = LOG_BUFFER.set(Mutex::new(VecDeque::new()));
        let buf = LOG_BUFFER.get().expect("buffer");
        let mut guard = buf.lock().expect("lock");
        guard.clear();
        guard.push_back("a".into());
        guard.push_back("b".into());
        guard.push_back("c".into());
        drop(guard);

        assert_eq!(recent(Some(2)), vec!["b".to_string(), "c".to_string()]);
    }

    #[test]
    fn log_stream_subscriptions_are_reference_counted() {
        let _guard = LOGGER_TEST_LOCK.lock().expect("lock");
        while super::LOG_SUBSCRIBERS.load(std::sync::atomic::Ordering::Relaxed) > 0 {
            super::unsubscribe_log_stream();
        }
        super::subscribe_log_stream();
        super::subscribe_log_stream();
        assert_eq!(
            super::LOG_SUBSCRIBERS.load(std::sync::atomic::Ordering::Relaxed),
            2
        );
        super::unsubscribe_log_stream();
        assert_eq!(
            super::LOG_SUBSCRIBERS.load(std::sync::atomic::Ordering::Relaxed),
            1
        );
        super::unsubscribe_log_stream();
        super::unsubscribe_log_stream();
        assert_eq!(
            super::LOG_SUBSCRIBERS.load(std::sync::atomic::Ordering::Relaxed),
            0
        );
    }
}
