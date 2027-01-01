use std::sync::OnceLock;

static INJECTION_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
pub(super) fn injection_lock() -> &'static tokio::sync::Mutex<()> {
    INJECTION_LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

/// Knows whether the user is talking. The shortcut keys can be held down then, and the keys
/// that paste a text could end the recording.
#[cfg_attr(not(any(desktop, test)), allow(dead_code))]
pub(super) struct Quiet<'a>(&'a (dyn Fn() -> bool + Send + Sync));

/// The user started to talk before anything was inserted.
#[derive(Debug)]
pub(super) struct TalkingAgain;

impl std::fmt::Display for TalkingAgain {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The next dictation started before the text was inserted")
    }
}
impl std::error::Error for TalkingAgain {}

#[cfg_attr(not(any(desktop, test)), allow(dead_code))]
impl Quiet<'_> {
    async fn wait(&self) {
        while (self.0)() {
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        }
    }

    fn check(&self) -> anyhow::Result<()> {
        anyhow::ensure!(!(self.0)(), TalkingAgain);
        Ok(())
    }

    /// Inserts a text while the user is not talking, and starts over if that changes too early.
    async fn insert<T, F: std::future::Future<Output = anyhow::Result<T>>>(&self, mut insert: impl FnMut() -> F) -> anyhow::Result<T> {
        loop {
            self.wait().await;
            match insert().await {
                Err(error) if error.is::<TalkingAgain>() => log::info!("injection: waiting for the next dictation to be spoken"),
                result => return result,
            }
        }
    }
}

use crate::core::context_probe::{ContextProbeSource, InjectionContextProbe};
use crate::core::insertion::{self, Options, Place, Plan};
#[cfg(any(desktop, test))]
mod chunks;
mod enter;
pub mod start_menu;
#[cfg(desktop)]
pub use enter::remember_field;
pub use enter::Enter;
#[cfg(any(desktop, test))]
pub(crate) use chunks::ChunkedPasteError;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(all(test, target_os = "windows"))]
mod windows_live;
#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "windows")]
const CLIPBOARD_OPEN_RETRY_MS: u64 = 50;
#[cfg(target_os = "windows")]
const CLIPBOARD_RESTORE_RETRY_MS: u64 = 60;
#[cfg(target_os = "windows")]
const CLIPBOARD_RESTORE_ATTEMPTS: usize = 3;

#[cfg(target_os = "windows")]
const REFOCUS_SETTLE_MS: u64 = 150;

#[cfg(target_os = "windows")]
const CLIPBOARD_WRITE_SETTLE_MS: u64 = 50;

#[cfg(target_os = "windows")]
const CLIPBOARD_WRITE_RETRY_MS: u64 = 50;

#[cfg(target_os = "windows")]
const MODIFIER_GAP_MS: u64 = 30;

#[cfg(target_os = "windows")]
const WIN_KEY_GRACE_POLL_MS: u64 = 30;
#[cfg(target_os = "windows")]
const WIN_KEY_GRACE_POLL_ATTEMPTS: u32 = 5;

#[cfg(target_os = "windows")]
const WIN_KEY_RELEASE_SETTLE_MS: u64 = 80;

#[cfg(target_os = "windows")]
const PASTE_SETTLE_MS: u64 = 250;

#[cfg_attr(not(windows), allow(dead_code))]
const PASTE_VERIFY_SUFFIX_CHARS: usize = 20;

#[cfg_attr(not(windows), allow(dead_code))]
const PASTE_VERIFY_CONTAINS_MIN_CHARS: usize = 12;

#[cfg_attr(not(windows), allow(dead_code))]
fn injected_suffix(injected: &str) -> String {
    let mut chars: Vec<char> = injected
        .trim_end()
        .chars()
        .rev()
        .take(PASTE_VERIFY_SUFFIX_CHARS)
        .collect();
    chars.reverse();
    chars.into_iter().collect()
}

#[cfg_attr(not(windows), allow(dead_code))]
fn paste_tail_matches(injected: &str, probe_tail: &str) -> bool {
    if injected.trim_end().is_empty() {
        return true;
    }
    probe_tail.trim_end().ends_with(&injected_suffix(injected))
}

#[cfg_attr(not(windows), allow(dead_code))]
fn full_text_confirms_paste(injected: &str, full_text: &str) -> bool {
    let injected_trim = injected.trim_end();
    if injected_trim.is_empty() {
        return true;
    }
    let suffix = injected_suffix(injected);
    if full_text.trim_end().ends_with(&suffix) {
        return true;
    }
    suffix.chars().count() >= PASTE_VERIFY_CONTAINS_MIN_CHARS && full_text.contains(&suffix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_text_starts_over_when_the_user_talks_before_it_is_inserted() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let polls = AtomicU32::new(0);
        // Quiet at first, talking for a while, then quiet again.
        let talks = || (2..5).contains(&polls.fetch_add(1, Ordering::SeqCst));
        let quiet = Quiet(&talks);
        let attempts = AtomicU32::new(0);
        let inserted = quiet
            .insert(|| async {
                attempts.fetch_add(1, Ordering::SeqCst);
                quiet.check()?;
                quiet.check()?;
                Ok("text")
            })
            .await;
        assert_eq!(inserted.unwrap(), "text");
        assert_eq!(attempts.load(Ordering::SeqCst), 2);
        let failed: anyhow::Result<()> = Quiet(&|| false).insert(|| async { anyhow::bail!("No window") }).await;
        assert_eq!(failed.unwrap_err().to_string(), "No window", "other failures are not repeated");
    }

    #[test]
    fn paste_tail_matches_matches_our_suffix() {
        assert!(paste_tail_matches("hello world", "some prefix hello world"));
        assert!(paste_tail_matches("hello world", "hello world"));
        assert!(paste_tail_matches("hello world ", "prefix hello world\n"));
        let long = "the quick brown fox jumps over the lazy dog near the river";
        assert!(paste_tail_matches(
            long,
            "stale pre-paste text the quick brown fox jumps over the lazy dog near the river"
        ));
        assert!(paste_tail_matches("", "anything at all"));
        assert!(!paste_tail_matches("hello world", "some other text"));
    }

    #[test]
    fn full_text_confirms_paste_checks_whole_document() {
        assert!(full_text_confirms_paste(
            "dictated text here",
            "existing prompt dictated text here"
        ));
        assert!(full_text_confirms_paste(
            "dictated text here",
            "start dictated text here rest of document"
        ));
        assert!(full_text_confirms_paste("short", "abc short"));
        assert!(!full_text_confirms_paste("short", "abc shortx"));
        assert!(full_text_confirms_paste("", "anything at all"));
        assert!(!full_text_confirms_paste(
            "didn't paste",
            "totally unrelated text"
        ));
    }
}

pub struct InjectionOutcome {
    pub text: String,
    pub context_state: &'static str,
    pub case_decision: &'static str,
    pub probe_source: &'static str,
    pub selection_state: &'static str,
    pub enter: Enter,
}

impl InjectionOutcome {
    #[cfg(desktop)]
    fn new(plan: Plan, probe: &InjectionContextProbe) -> Self {
        Self {
            text: plan.text,
            context_state: plan.context_state,
            case_decision: plan.case_decision,
            probe_source: probe.source.as_str(),
            selection_state: probe.selection_state.as_str(),
            enter: Enter::NotAsked,
        }
    }
}

/// After Enter the caret is no longer behind the pasted text.
#[cfg(desktop)]
fn forget_sent(enter: Enter, place: &Place) {
    if enter == Enter::Pressed {
        insertion::paste_uncertain(place);
    }
}

/// What to write: `text`, or the words alone in a search box. `search_text` is only asked when it is needed.
#[cfg(desktop)]
fn plan_for(
    text: &str,
    search_text: SearchText<'_>,
    options: &Options<'_>,
    place: &Place,
    probe: &InjectionContextProbe,
) -> Plan {
    if place.is_search(probe) {
        insertion::plan_search(&search_text(), options, place, probe)
    } else {
        insertion::plan(text, options, place, probe)
    }
}

#[cfg(desktop)]
fn unavailable_injection_probe() -> InjectionContextProbe {
    InjectionContextProbe::unavailable(ContextProbeSource::Unavailable, "unavailable")
}

pub async fn copy_to_clipboard(text: &str) -> anyhow::Result<()> {
    let _guard = injection_lock().lock().await;
    #[cfg(windows)]
    {
        return windows::copy_to_clipboard(text).await;
    }
    #[cfg(target_os = "macos")]
    {
        return macos::copy_to_clipboard(text).await;
    }
    #[cfg(target_os = "linux")]
    {
        return linux::copy_to_clipboard(text).await;
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = text;
        anyhow::bail!("copy_to_clipboard: unsupported platform")
    }
}

pub async fn read_current_clipboard_text() -> Option<String> {
    #[cfg(windows)]
    {
        // An earlier dictation may have its text on the clipboard for its paste.
        let _guard = injection_lock().lock().await;
        windows::read_clipboard_text().await
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// The text as it should look in a search box.
pub type SearchText<'a> = &'a (dyn Fn() -> String + Send + Sync);

#[allow(unused_variables)]
#[allow(clippy::too_many_arguments)]
pub async fn inject_text(
    text: &str,
    search_text: SearchText<'_>,
    target: &crate::core::window_geometry::WindowTarget,
    contextual_caps: bool,
    auto_spacing: bool,
    profile: &str,
    language: &str,
    protected_initial_case: bool,
    paste_in_chunks: bool,
    press_enter: bool,
    is_talking: &(dyn Fn() -> bool + Send + Sync),
) -> anyhow::Result<InjectionOutcome> {
    #[cfg(any(test, debug_assertions))]
    if crate::testing::injection_capture_enabled() {
        crate::testing::record_injection(crate::testing::InjectionRecord {
            text: text.to_string(),
            target_hwnd: target.id,
            contextual_caps,
            auto_spacing,
            profile: profile.to_string(),
            paste_in_chunks: cfg!(desktop) && paste_in_chunks,
            press_enter,
        });
        return Ok(InjectionOutcome {
            text: text.to_string(),
            context_state: "test_mode",
            case_decision: "test_mode_passthrough",
            probe_source: "test_harness",
            selection_state: "unknown",
            enter: Enter::NotAsked,
        });
    }

    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    let options = Options {
        contextual_caps,
        auto_spacing,
        very_casual: profile == "very_casual",
        language,
        protected_initial_case,
    };
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    let quiet = Quiet(is_talking);
    #[cfg(target_os = "windows")]
    return quiet.insert(|| windows::inject_text(text, search_text, target, &options, paste_in_chunks, press_enter, &quiet)).await;
    #[cfg(target_os = "macos")]
    return quiet.insert(|| macos::inject_text(text, search_text, target, &options, paste_in_chunks, press_enter, &quiet)).await;
    #[cfg(target_os = "linux")]
    return quiet.insert(|| linux::inject_text(text, search_text, target, &options, paste_in_chunks, press_enter, &quiet)).await;

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        #[cfg(target_os = "android")]
        {
            let seq = crate::android::bridge::publish_android_insertion_with(
                text,
                Some(crate::android::bridge::InsertionFormat {
                    search_text: search_text(),
                    contextual_caps,
                    auto_spacing,
                    profile: profile.to_string(),
                    language: language.to_string(),
                    protected_initial_case,
                }),
            );
            log::info!(
                "inject_text(android): handoff seq={seq} target={} chars={}", target.id,
                text.chars().count()
            );
            return Ok(InjectionOutcome {
                text: text.to_string(),
                context_state: "android",
                case_decision: "android_accessibility_handoff",
                probe_source: "android_accessibility",
                selection_state: "unknown",
                enter: Enter::NotAsked,
            });
        }
        #[cfg(not(target_os = "android"))]
        {
            log::warn!("inject_text: unsupported target={}", target.id);

            Ok(InjectionOutcome {
                text: text.to_string(),
                context_state: "unknown",
                case_decision: "contextual_caps_disabled",
                probe_source: "unavailable",
                selection_state: "unknown",
                enter: Enter::NotAsked,
            })
        }
    }
}
