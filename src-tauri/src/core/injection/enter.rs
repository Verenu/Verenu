//! Presses Enter after a paste, for a dictation that ended with the send phrase.
//!
//! A sent message cannot be taken back, so Enter needs proof: the field the user started to talk
//! in still has the focus, and it now holds what it held before plus the pasted text. An app that
//! does not show its text, such as a terminal, gives no proof and gets no Enter.

#![cfg_attr(not(any(desktop, test)), allow(dead_code))]

use super::Quiet;
use crate::core::context_probe::{ContextProbeSource, InjectionContextProbe};
use crate::core::window_geometry::WindowTarget;
use std::future::Future;
use std::time::Duration;

/// Slow apps show a paste after a few hundred milliseconds.
const LANDING_DEADLINE: Duration = Duration::from_millis(if cfg!(test) { 60 } else { 1500 });
const POLL: Duration = Duration::from_millis(if cfg!(test) { 2 } else { 25 });
/// The probes read a limited stretch of text. This many matching characters are proof when the
/// rest is out of sight.
const PROOF_CHARS: usize = 80;
/// Apps that build their accessibility tree on demand need a moment to name the field.
const START_ATTEMPTS: usize = 12;
const START_RETRY: Duration = Duration::from_millis(if cfg!(test) { 2 } else { 150 });

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enter {
    NotAsked,
    Pressed,
    /// The text was pasted, but Enter was not pressed.
    Withheld(Withheld),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Withheld {
    /// The app does not show which field has the focus or what is in it.
    Unreadable,
    FocusMoved,
    NotLanded,
    /// The next dictation started, or a modifier key was held down.
    KeysInUse,
    KeyFailed,
}

impl Enter {
    pub fn as_str(self) -> &'static str {
        match self {
            Enter::NotAsked => "not_asked",
            Enter::Pressed => "pressed",
            Enter::Withheld(Withheld::Unreadable) => "withheld_unreadable",
            Enter::Withheld(Withheld::FocusMoved) => "withheld_focus_moved",
            Enter::Withheld(Withheld::NotLanded) => "withheld_not_landed",
            Enter::Withheld(Withheld::KeysInUse) => "withheld_keys_in_use",
            Enter::Withheld(Withheld::KeyFailed) => "withheld_key_failed",
        }
    }
}

pub(super) trait Screen: Sync {
    fn is_focused(&self) -> bool;
    fn probe(&self) -> impl Future<Output = InjectionContextProbe> + Send;
    fn press_enter(&self) -> impl Future<Output = Result<(), Withheld>> + Send;
}

fn is_readable(probe: &InjectionContextProbe) -> bool {
    matches!(probe.source, ContextProbeSource::CaretLocal | ContextProbeSource::EmptyField) && probe.left_reliable
}

/// Remembers which field has the focus now, for a dictation that starts here.
#[cfg(desktop)]
pub fn remember_field(target: &WindowTarget) {
    let target = target.clone();
    tauri::async_runtime::spawn(async move { remember_field_of(&target, &target).await });
}

async fn remember_field_of(screen: &impl Screen, target: &WindowTarget) {
    for _ in 0..START_ATTEMPTS {
        if !screen.is_focused() {
            return;
        }
        let probe = screen.probe().await;
        if is_readable(&probe) {
            if screen.is_focused() {
                let _ = target.field.set(probe.control_identity_hash);
            }
            return;
        }
        tokio::time::sleep(START_RETRY).await;
    }
}

/// Call right after the paste keys were sent. `before` is the field just before the paste, and
/// `was_focused` says whether the window still had the focus when Verenu came back to paste.
pub(super) async fn press_when_landed(
    screen: &impl Screen,
    target: &WindowTarget,
    was_focused: bool,
    before: &InjectionContextProbe,
    pasted: &str,
    quiet: &Quiet<'_>,
) -> Enter {
    match try_press(screen, target, was_focused, before, pasted, quiet).await {
        Ok(()) => Enter::Pressed,
        Err(why) => Enter::Withheld(why),
    }
}

async fn try_press(
    screen: &impl Screen,
    target: &WindowTarget,
    was_focused: bool,
    before: &InjectionContextProbe,
    pasted: &str,
    quiet: &Quiet<'_>,
) -> Result<(), Withheld> {
    if !was_focused {
        return Err(Withheld::FocusMoved);
    }
    if !is_readable(before) {
        return Err(Withheld::Unreadable);
    }
    let field = target.field.get().ok_or(Withheld::Unreadable)?;
    if *field != before.control_identity_hash {
        return Err(Withheld::FocusMoved);
    }
    let started = tokio::time::Instant::now();
    loop {
        let now = screen.probe().await;
        if !screen.is_focused() {
            return Err(Withheld::FocusMoved);
        }
        // An app that is busy with the paste may not answer for a moment.
        if is_readable(&now) {
            if now.control_identity_hash != *field {
                return Err(Withheld::FocusMoved);
            }
            if has_landed(before, &now, pasted) {
                break;
            }
        }
        if started.elapsed() >= LANDING_DEADLINE {
            return Err(Withheld::NotLanded);
        }
        tokio::time::sleep(POLL).await;
    }
    quiet.check().map_err(|_| Withheld::KeysInUse)?;
    if !screen.is_focused() {
        return Err(Withheld::FocusMoved);
    }
    screen.press_enter().await
}

/// Editors turn line breaks into paragraphs and add their own, so only visible characters count.
fn visible(text: &str) -> Vec<char> {
    text.chars()
        .filter(|ch| !ch.is_whitespace() && !matches!(ch, '\u{200b}' | '\u{feff}'))
        .collect()
}

fn has_landed(before: &InjectionContextProbe, now: &InjectionContextProbe, pasted: &str) -> bool {
    let pasted = visible(pasted);
    let (old, new) = (visible(&before.context_tail), visible(&now.context_tail));
    if pasted.is_empty() || old == new {
        return false;
    }
    if before.right_reliable && now.right_reliable && visible(&before.context_head) != visible(&now.context_head) {
        return false;
    }
    let wanted = [old, pasted].concat();
    if wanted == new {
        return true;
    }
    let seen = wanted.len().min(new.len());
    seen >= PROOF_CHARS && wanted[wanted.len() - seen..] == new[new.len() - seen..]
}

#[cfg(target_os = "linux")]
impl Screen for WindowTarget {
    fn is_focused(&self) -> bool {
        self.linux.as_ref().is_some_and(|target| {
            crate::core::hyprland::active_window().is_some_and(|window| window.address == target.address)
        })
    }

    async fn probe(&self) -> InjectionContextProbe {
        let pid = self.linux.as_ref().map_or(0, |target| target.pid);
        crate::core::context_probe::read_linux_injection_context_probe_async(pid).await
    }

    async fn press_enter(&self) -> Result<(), Withheld> {
        let target = self.linux.as_ref().ok_or(Withheld::KeyFailed)?;
        crate::core::hyprland::dispatch_enter(&target.address).map_err(|error| {
            log::warn!("injection: {error}");
            Withheld::KeyFailed
        })
    }
}

#[cfg(target_os = "windows")]
impl Screen for WindowTarget {
    fn is_focused(&self) -> bool {
        crate::core::window_context::get_foreground_hwnd() == self.id
    }

    async fn probe(&self) -> InjectionContextProbe {
        crate::core::context_probe::read_injection_context_probe().await
    }

    async fn press_enter(&self) -> Result<(), Withheld> {
        super::windows::press_enter()
    }
}

#[cfg(target_os = "macos")]
impl Screen for WindowTarget {
    fn is_focused(&self) -> bool {
        crate::system::mac_app::frontmost_pid() == Some((self.id & 0xFFFF_FFFF) as i32)
    }

    async fn probe(&self) -> InjectionContextProbe {
        crate::core::context_probe::read_injection_context_probe().await
    }

    async fn press_enter(&self) -> Result<(), Withheld> {
        super::macos::press_enter().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::context_probe::SelectionState;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Mutex;

    fn field(id: &str, tail: &str, head: &str) -> InjectionContextProbe {
        InjectionContextProbe {
            source: ContextProbeSource::CaretLocal,
            context_tail: tail.into(),
            context_head: head.into(),
            left_reliable: true,
            right_reliable: true,
            selected: None,
            selection_state: SelectionState::CollapsedCaret,
            control_identity_hash: id.into(),
            control_type: "entry".into(),
            target_id: 1,
            search: Default::default(),
        }
    }

    fn hidden() -> InjectionContextProbe {
        InjectionContextProbe::unavailable(ContextProbeSource::Unavailable, "not_on_bus")
    }

    /// Answers with each reading in turn and stays at the last one.
    struct Fake {
        readings: Vec<InjectionContextProbe>,
        reads: AtomicUsize,
        /// The window loses the focus once this many readings were taken.
        focused_until: usize,
        pressed: AtomicUsize,
        key_works: AtomicBool,
        target: Mutex<Option<String>>,
    }

    impl Fake {
        fn new(readings: Vec<InjectionContextProbe>) -> Self {
            Self {
                readings,
                reads: AtomicUsize::new(0),
                focused_until: usize::MAX,
                pressed: AtomicUsize::new(0),
                key_works: AtomicBool::new(true),
                target: Mutex::new(Some("chat".into())),
            }
        }

        async fn send(&self, was_focused: bool, before: &InjectionContextProbe, talking: bool) -> (Enter, usize) {
            let target = WindowTarget::default();
            if let Some(id) = self.target.lock().unwrap().clone() {
                target.field.set(id).unwrap();
            }
            let talks = move || talking;
            let enter = press_when_landed(self, &target, was_focused, before, "See you at five.", &Quiet(&talks)).await;
            (enter, self.pressed.load(Ordering::SeqCst))
        }
    }

    impl Screen for Fake {
        fn is_focused(&self) -> bool {
            self.reads.load(Ordering::SeqCst) < self.focused_until
        }
        async fn probe(&self) -> InjectionContextProbe {
            let at = self.reads.fetch_add(1, Ordering::SeqCst);
            self.readings[at.min(self.readings.len() - 1)].clone()
        }
        async fn press_enter(&self) -> Result<(), Withheld> {
            if !self.key_works.load(Ordering::SeqCst) {
                return Err(Withheld::KeyFailed);
            }
            self.pressed.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    const PRESSED: (Enter, usize) = (Enter::Pressed, 1);
    const fn withheld(why: Withheld) -> (Enter, usize) {
        (Enter::Withheld(why), 0)
    }

    #[tokio::test]
    async fn enter_is_pressed_once_as_soon_as_the_text_is_there() {
        let before = field("chat", "Hi. ", "");
        let after = field("chat", "Hi. See you at five.", "");
        let screen = Fake::new(vec![before.clone(), hidden(), after.clone(), after]);
        assert_eq!(screen.send(true, &before, false).await, PRESSED);
        assert_eq!(screen.reads.load(Ordering::SeqCst), 3, "it does not wait longer than needed");
    }

    #[tokio::test]
    async fn no_enter_after_a_paste_that_did_not_arrive() {
        let before = field("chat", "Hi. ", "");
        for reading in [
            before.clone(),
            hidden(),
            field("chat", "Hi. See you at", ""),
            field("chat", "Hi. See you at five. x", ""),
            field("chat", "", ""),
            field("chat", "Hi. See you at five.", "typed since"),
        ] {
            assert_eq!(Fake::new(vec![reading]).send(true, &before, false).await, withheld(Withheld::NotLanded));
        }
        // The same words were already there, and nothing was added.
        let twice = field("chat", "See you at five.", "");
        assert_eq!(Fake::new(vec![twice.clone()]).send(true, &twice, false).await, withheld(Withheld::NotLanded));
    }

    #[tokio::test]
    async fn no_enter_after_the_focus_moved() {
        let before = field("chat", "", "");
        let after = field("chat", "See you at five.", "");
        let moved = withheld(Withheld::FocusMoved);
        // Verenu had to bring the window back.
        assert_eq!(Fake::new(vec![after.clone()]).send(false, &before, false).await, moved);
        // Another field had the focus when the dictation started.
        let screen = Fake::new(vec![after.clone()]);
        *screen.target.lock().unwrap() = Some("search".into());
        assert_eq!(screen.send(true, &before, false).await, moved);
        // Another field took the focus after the paste, even with the same text in it.
        let other = field("search", "See you at five.", "");
        assert_eq!(Fake::new(vec![other]).send(true, &before, false).await, moved);
        // Another window took the focus while the text was arriving, or right before the key.
        for focused_until in [0, 1, 2] {
            let mut screen = Fake::new(vec![before.clone(), after.clone()]);
            screen.focused_until = focused_until;
            assert_eq!(screen.send(true, &before, false).await, moved, "{focused_until}");
        }
    }

    #[tokio::test]
    async fn no_enter_where_the_text_cannot_be_read() {
        let after = field("chat", "See you at five.", "");
        let unreadable = withheld(Withheld::Unreadable);
        let password = InjectionContextProbe::unavailable(ContextProbeSource::PasswordField, "password");
        for before in [hidden(), password, InjectionContextProbe { left_reliable: false, ..field("chat", "", "") }] {
            assert_eq!(Fake::new(vec![after.clone()]).send(true, &before, false).await, unreadable);
        }
        let screen = Fake::new(vec![after]);
        *screen.target.lock().unwrap() = None;
        assert_eq!(screen.send(true, &field("chat", "", ""), false).await, unreadable);
    }

    #[tokio::test]
    async fn no_enter_while_the_next_dictation_is_spoken_or_when_the_key_fails() {
        let before = field("chat", "", "");
        let after = field("chat", "See you at five.", "");
        assert_eq!(Fake::new(vec![after.clone()]).send(true, &before, true).await, withheld(Withheld::KeysInUse));
        let screen = Fake::new(vec![after]);
        screen.key_works.store(false, Ordering::SeqCst);
        assert_eq!(screen.send(true, &before, false).await, withheld(Withheld::KeyFailed));
    }

    #[test]
    fn landing_survives_reflowed_lines_and_a_limited_view() {
        let before = field("chat", "One\n", "");
        assert!(has_landed(&before, &field("chat", "One\n\nTwo\nThree\n", ""), "Two\n\nThree"));
        assert!(!has_landed(&before, &field("chat", "One\n\nTwo", ""), "Two\n\nThree"));
        let long: String = ('a'..='z').cycle().take(400).collect();
        let cut = |text: &str| text[text.len() - 160..].to_owned();
        let whole = format!("{long}Short end");
        assert!(has_landed(&field("chat", &cut(&long), ""), &field("chat", &cut(&whole), ""), "Short end"));
        assert!(has_landed(&before, &field("chat", &cut(&whole), ""), &whole));
        assert!(!has_landed(&before, &field("chat", "Other words. Short end", ""), "Short end"));
    }

    #[tokio::test]
    async fn the_field_is_remembered_once_the_app_shows_it() {
        let target = WindowTarget::default();
        remember_field_of(&Fake::new(vec![hidden(), hidden(), field("chat", "", "")]), &target).await;
        assert_eq!(target.field.get().map(String::as_str), Some("chat"));
        let target = WindowTarget::default();
        let mut screen = Fake::new(vec![field("chat", "", "")]);
        screen.focused_until = 1;
        remember_field_of(&screen, &target).await;
        assert_eq!(target.field.get(), None, "the window lost the focus while it was read");
    }
}
