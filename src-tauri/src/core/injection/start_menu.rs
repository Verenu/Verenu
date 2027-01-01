//! Writes a dictation into the search of the Windows Start menu.
//!
//! Start is no ordinary window. It belongs to a shell process, its text box is not a classic control, a first
//! character can move the focus to a second process that shows the results, and it closes as soon as another window
//! is activated. So Verenu never activates it and never pastes: it types the text, in small pieces, and checks before
//! each one that Start is still in front. The clipboard stays untouched.
//!
//! The steps are here and do not touch Windows, so they are tested everywhere. `windows.rs` has the real keyboard.
#![cfg_attr(not(any(windows, test)), allow(dead_code))]

use super::Quiet;
use std::{future::Future, time::Duration};
use unicode_segmentation::UnicodeSegmentation;

/// Start, and the search that takes over when somebody types in it: Windows 11, Windows 10, and older Windows 10.
const PROCESSES: &[&str] = &["startmenuexperiencehost.exe", "searchhost.exe", "searchapp.exe", "searchui.exe"];

pub fn is_start(process_name: &str) -> bool {
    PROCESSES.iter().any(|process| process.eq_ignore_ascii_case(process_name))
}

/// Start needs a moment to open, above all when it was not used for a while. Somebody who presses the shortcut before
/// it is there still means Start, and not the window behind it, which has no focus anymore.
pub const OPENS_WITHIN: Duration = Duration::from_secs(3);

#[derive(Debug, PartialEq, Eq)]
pub enum Turn {
    ToStart,
    /// Start was closed again while the user still spoke.
    Back,
}

/// Watches what is in front while a dictation is recorded that began in another window.
#[derive(Default)]
pub struct LateStart {
    in_start: bool,
}

impl LateStart {
    /// What changes now. `began` is how long ago the recording started.
    pub fn look(&mut self, start_is_in_front: bool, began: Duration) -> Option<Turn> {
        if start_is_in_front == self.in_start || start_is_in_front && began > OPENS_WITHIN {
            return None;
        }
        self.in_start = start_is_in_front;
        Some(if start_is_in_front { Turn::ToStart } else { Turn::Back })
    }

    pub fn is_over(&self, began: Duration) -> bool {
        !self.in_start && began > OPENS_WITHIN
    }
}

const POLL: Duration = Duration::from_millis(30);
/// A shortcut with Ctrl or the Windows key turns typed letters into commands.
const KEYS_UP: Duration = Duration::from_millis(1000);
/// How long the search may take to appear after the first character, and how long it has to hold still then.
const HANDOFF: Duration = Duration::from_millis(1500);
const HANDOFF_LEAST: Duration = Duration::from_millis(300);
const HANDOFF_STILL: u32 = 4;
const PIECE: usize = 8;
const PIECE_GAP: Duration = Duration::from_millis(12);
const LANDING_TRIES: u32 = 8;
const LANDING_RETRY: Duration = Duration::from_millis(100);

/// Does the box show `text`? It may have a completion behind it, and its own idea of spaces.
pub(super) fn shows(box_text: &str, text: &str) -> bool {
    let plain = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    plain(box_text).contains(&plain(text))
}

pub(super) trait Start {
    /// The window in front, when it is Start or its search.
    fn front(&self) -> Option<usize>;
    /// Ctrl, Alt, Shift or the Windows key.
    fn keys_held(&self) -> bool;
    fn release_keys(&mut self);
    fn type_text(&mut self, text: &str) -> anyhow::Result<()>;
    /// Whether the box holds `text` now. `None` when it does not say.
    fn holds(&self, text: &str) -> impl Future<Output = Option<bool>> + Send;
}

/// A line break would open the first result.
fn one_line(text: &str) -> String {
    text.split(|c: char| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn pieces(text: &str) -> Vec<String> {
    let graphemes: Vec<&str> = text.graphemes(true).collect();
    let (first, rest) = graphemes.split_at(graphemes.len().min(1));
    std::iter::once(first).filter(|first| !first.is_empty()).chain(rest.chunks(PIECE)).map(|piece| piece.concat()).collect()
}

async fn wait_for_keys(start: &mut impl Start) -> anyhow::Result<()> {
    let deadline = tokio::time::Instant::now() + KEYS_UP;
    while start.keys_held() && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(POLL).await;
    }
    if start.keys_held() {
        start.release_keys();
        tokio::time::sleep(POLL).await;
    }
    anyhow::ensure!(!start.keys_held(), "A shortcut key is still held down");
    Ok(())
}

fn ensure_open(start: &impl Start) -> anyhow::Result<()> {
    anyhow::ensure!(start.front().is_some(), "Start closed before the text was written");
    Ok(())
}

/// The first character can bring up another window. Text that is typed while neither has the focus is lost.
async fn wait_for_handoff(start: &impl Start) -> anyhow::Result<()> {
    let began = tokio::time::Instant::now();
    let (mut last, mut still) = (None, 0);
    while began.elapsed() < HANDOFF {
        tokio::time::sleep(POLL).await;
        let front = start.front();
        still = if front.is_some() && front == last { still + 1 } else { 0 };
        last = front;
        if still >= HANDOFF_STILL && began.elapsed() >= HANDOFF_LEAST {
            return Ok(());
        }
    }
    ensure_open(start)
}

/// Types `text`. Returns whether it was seen in the box. An error means that the text is not there, because Start
/// forgets what was typed when it closes.
pub(super) async fn write(start: &mut impl Start, text: &str, quiet: &Quiet<'_>) -> anyhow::Result<bool> {
    let text = one_line(text);
    quiet.check()?;
    ensure_open(start)?;
    wait_for_keys(start).await?;
    for (number, piece) in pieces(&text).iter().enumerate() {
        if number == 0 {
            quiet.check()?;
        } else {
            quiet.wait().await;
        }
        if start.keys_held() {
            wait_for_keys(start).await?;
        }
        ensure_open(start)?;
        start.type_text(piece)?;
        if number == 0 {
            wait_for_handoff(start).await?;
        } else {
            tokio::time::sleep(PIECE_GAP).await;
        }
    }
    let mut seen = None;
    for _ in 0..LANDING_TRIES {
        tokio::time::sleep(LANDING_RETRY).await;
        ensure_open(start)?;
        match start.holds(&text).await {
            Some(true) => return Ok(true),
            answer => seen = answer,
        }
        if seen.is_none() {
            break;
        }
    }
    anyhow::ensure!(seen != Some(false), "The text did not arrive in Start");
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn start_is_recognised_by_its_processes() {
        for process in ["StartMenuExperienceHost.exe", "SearchHost.exe", "SearchApp.exe", "SearchUI.exe"] {
            assert!(is_start(process), "{process}");
        }
        // The same shell, but not Start, and apps with a search of their own.
        for process in ["ShellExperienceHost.exe", "explorer.exe", "Everything.exe", "chrome.exe", ""] {
            assert!(!is_start(process), "{process}");
        }
    }

    #[test]
    fn a_dictation_that_began_before_start_was_open_goes_there() {
        let at = Duration::from_millis;
        let mut late = LateStart::default();
        assert_eq!(late.look(false, at(0)), None);
        assert_eq!(late.look(true, at(1_700)), Some(Turn::ToStart));
        assert_eq!(late.look(true, at(9_000)), None);
        assert!(!late.is_over(at(9_000)), "it can still be closed");
        assert_eq!(late.look(false, at(9_100)), Some(Turn::Back));
        assert!(late.is_over(at(9_100)));
        // Somebody who opens Start in the middle of a long dictation does not move it there.
        assert_eq!(late.look(true, at(9_200)), None);
    }

    #[test]
    fn a_line_break_never_becomes_enter() {
        assert_eq!(one_line("weather\r\nin Paris\n"), "weather in Paris");
        assert_eq!(one_line("a\tb\u{2028}c"), "a b c");
    }

    #[test]
    fn pieces_keep_characters_whole() {
        let text = "👩🏽‍💻e\u{301} weather in Paris";
        let pieces = pieces(text);
        assert_eq!(pieces[0], "👩🏽‍💻");
        assert_eq!(pieces.concat(), text);
    }

    #[test]
    fn a_completion_behind_the_text_is_no_mismatch() {
        assert!(shows("weather in paris tomorrow\r", " weather in Paris"));
        assert!(!shows("weather", "weather in Paris"));
    }

    struct Fake {
        text: String,
        /// The window in front before the n-th piece. The last one stays.
        fronts: Vec<Option<usize>>,
        typed: usize,
        /// Polls for which a key is held, and whether releasing it helps.
        held: AtomicU32,
        release_works: bool,
        readable: bool,
        loses_text: bool,
    }

    impl Fake {
        fn new() -> Self {
            Self {
                text: String::new(),
                fronts: vec![Some(1)],
                typed: 0,
                held: AtomicU32::new(0),
                release_works: true,
                readable: true,
                loses_text: false,
            }
        }
    }

    impl Start for Fake {
        fn front(&self) -> Option<usize> {
            self.fronts[self.typed.min(self.fronts.len() - 1)]
        }
        fn keys_held(&self) -> bool {
            self.held.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| left.checked_sub(1)).is_ok()
        }
        fn release_keys(&mut self) {
            if self.release_works {
                self.held.store(0, Ordering::SeqCst);
            }
        }
        fn type_text(&mut self, text: &str) -> anyhow::Result<()> {
            assert!(self.front().is_some(), "typed into another window");
            self.typed += 1;
            if !self.loses_text {
                self.text.push_str(text);
            }
            Ok(())
        }
        async fn holds(&self, text: &str) -> Option<bool> {
            self.readable.then(|| self.text.contains(text))
        }
    }

    async fn run(start: &mut Fake) -> anyhow::Result<bool> {
        write(start, "weather in Paris tomorrow", &Quiet(&|| false)).await
    }

    #[tokio::test(start_paused = true)]
    async fn the_text_arrives_and_is_seen() {
        let mut start = Fake::new();
        assert!(run(&mut start).await.unwrap());
        assert_eq!(start.text, "weather in Paris tomorrow");
    }

    #[tokio::test(start_paused = true)]
    async fn the_search_may_take_over_after_the_first_character() {
        let mut start = Fake { fronts: vec![Some(1), Some(2)], ..Fake::new() };
        assert!(run(&mut start).await.unwrap());
        assert_eq!(start.text, "weather in Paris tomorrow");
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_typed_when_start_is_closed() {
        let mut start = Fake { fronts: vec![None], ..Fake::new() };
        assert!(run(&mut start).await.is_err());
        assert_eq!(start.typed, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn typing_stops_when_start_closes_halfway() {
        for closes_after in 1..=3 {
            let mut fronts = vec![Some(1); closes_after];
            fronts.push(None);
            let mut start = Fake { fronts, ..Fake::new() };
            // The caller then offers the whole text, as after any failed paste.
            assert!(run(&mut start).await.is_err());
            assert_eq!(start.typed, closes_after);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn held_keys_are_waited_for_then_released() {
        let mut start = Fake { held: AtomicU32::new(5), release_works: false, ..Fake::new() };
        assert!(run(&mut start).await.unwrap());
        let mut start = Fake { held: AtomicU32::new(u32::MAX), ..Fake::new() };
        assert!(run(&mut start).await.unwrap());
        let mut start = Fake { held: AtomicU32::new(u32::MAX), release_works: false, ..Fake::new() };
        assert!(run(&mut start).await.is_err());
        assert_eq!(start.typed, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn a_box_that_shows_something_else_is_a_failure_and_a_silent_one_is_not() {
        let mut start = Fake { loses_text: true, ..Fake::new() };
        assert!(run(&mut start).await.is_err());
        let mut start = Fake { loses_text: true, readable: false, ..Fake::new() };
        assert!(!run(&mut start).await.unwrap(), "not seen, so no Enter either");
    }

    #[tokio::test(start_paused = true)]
    async fn the_next_dictation_goes_first() {
        let error = write(&mut Fake::new(), "text", &Quiet(&|| true)).await.unwrap_err();
        assert!(error.is::<super::super::TalkingAgain>());
    }
}
