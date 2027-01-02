//! Knows when the pointer is on the pill, and gives the capsule clicks without
//! taking any from the window underneath.
//!
//! Windows, macOS, and Hyprland can only switch the pointer on or off for a
//! whole window, and the pill's transparent canvas is larger than its capsule.
//! While the pill is on screen, this follows the pointer. It tells the page when
//! the pointer arrives and leaves, and opens the window only while the pointer
//! is over a capsule that has buttons.
use super::pill::{capsule_rect, clickable_rect, departures, is_on_screen};
use super::pill_window::PillWindow;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

const POLL: Duration = Duration::from_millis(16);
const FAR_POLL: Duration = Duration::from_millis(48);
const NEAR: f64 = 160.0;
const REACH: f64 = 4.0;
const LEAVE: f64 = 12.0;

const PATIENCE: u32 = 12;

static WATCHING: AtomicBool = AtomicBool::new(false);
static OPEN: Mutex<bool> = Mutex::new(false);
static PASTING: AtomicBool = AtomicBool::new(false);

fn distance(rect: [i32; 4], x: f64, y: f64) -> f64 {
    let [left, top, width, height] = rect.map(f64::from);
    let dx = (left - x).max(x - left - width).max(0.0);
    let dy = (top - y).max(y - top - height).max(0.0);
    dx.max(dy)
}

#[derive(Default)]
struct Hover {
    on: bool,
    last: Option<(f64, f64)>,
    lost: u32,
}

impl Hover {
    fn update(&mut self, rect: Option<[i32; 4]>, pointer: Option<(f64, f64)>) -> bool {
        self.lost = if pointer.is_some() { 0 } else { self.lost + 1 };
        if self.lost > 0 && self.lost < PATIENCE && rect.is_some() {
            return self.on;
        }
        let moved = match (self.last, pointer) {
            (Some(before), Some(now)) => before != now,
            _ => false,
        };
        self.last = pointer;
        self.on = match (rect, pointer) {
            (Some(rect), Some((x, y))) => {
                let away = distance(rect, x, y);
                if self.on { away <= LEAVE } else { moved && away < 1.0 }
            }
            _ => false,
        };
        self.on
    }
}

pub(super) fn watch(mut pill: PillWindow) {
    if !platform::can_follow() || WATCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    tauri::async_runtime::spawn_blocking(move || loop {
        let mut hover = Hover::default();
        let mut told = false;
        let mut seen = departures();
        pill.hover(false);
        while is_on_screen() {
            if let Some(now) = PillWindow::find(pill.app()) {
                if now.page().is_some() != pill.page().is_some() {
                    hover = Hover::default();
                    told = false;
                    close(&pill);
                }
                pill = now;
            }
            let pointer = platform::pointer_on_canvas(&pill);
            let rect = capsule_rect();
            if departures() != seen {
                seen = departures();
                hover.on = false;
                told = false;
            }
            if hover.update(rect, pointer) != told {
                told = hover.on;
                pill.hover(told);
            }
            let away = rect.zip(pointer).map_or(f64::MAX, |(rect, (x, y))| distance(rect, x, y));
            if switch(&pill, away < REACH) {
                platform::keep_focus();
            }
            std::thread::sleep(if away < NEAR { POLL } else { FAR_POLL });
        }
        close(&pill);
        WATCHING.store(false, Ordering::SeqCst);
        if !is_on_screen() || WATCHING.swap(true, Ordering::SeqCst) {
            break;
        }
    });
}

fn switch(pill: &PillWindow, over: bool) -> bool {
    let Ok(mut open) = OPEN.lock() else { return false };
    let wanted = over && clickable_rect().is_some() && !PASTING.load(Ordering::SeqCst);
    if *open != wanted {
        *open = wanted;
        platform::set_open(pill, wanted, wanted || !over);
    }
    wanted
}

pub(super) fn close(pill: &PillWindow) {
    let Ok(mut open) = OPEN.lock() else { return };
    if std::mem::take(&mut *open) {
        platform::set_open(pill, false, false);
    }
}

pub(super) fn close_for_paste(pill: Option<PillWindow>) {
    PASTING.store(true, Ordering::SeqCst);
    if let Some(pill) = pill {
        close(&pill);
    }
}

pub(super) fn paste_is_over() {
    PASTING.store(false, Ordering::SeqCst);
}

#[cfg(target_os = "linux")]
pub(super) use platform::{forget_window, move_note, note_window, window};

#[cfg(target_os = "linux")]
mod platform {
    use crate::core::hyprland;
    use crate::pipeline::{placement_backend, PlacementBackend};
    use std::sync::Mutex;
    use super::PillWindow;

    static WINDOW: Mutex<Option<(String, [i32; 2])>> = Mutex::new(None);
    static TYPING_IN: Mutex<Option<String>> = Mutex::new(None);
    static POINTER_BEFORE: Mutex<Option<(f64, f64)>> = Mutex::new(None);

    fn on_hyprland() -> bool {
        placement_backend() == PlacementBackend::Hyprland
    }

    fn remember_typing(pill: Option<&str>) {
        let typing_in = hyprland::active_window().map(|window| window.address);
        if typing_in.is_some() && typing_in.as_deref() == pill {
            return;
        }
        if let Ok(mut slot) = TYPING_IN.lock() {
            *slot = typing_in;
        }
    }

    fn return_keyboard() {
        let typing_in = TYPING_IN.lock().ok().and_then(|slot| slot.clone());
        if let Some(Err(error)) = typing_in.map(|window| hyprland::return_focus(&window)) {
            log::warn!("{error}");
        }
    }

    pub(in crate::pipeline) fn forget_window() {
        if on_hyprland() {
            remember_typing(None);
            if let Ok(mut pointer) = POINTER_BEFORE.lock() {
                *pointer = hyprland::cursor_position();
            }
        }
        if let Ok(mut window) = WINDOW.lock() {
            *window = None;
        }
    }

    pub(in crate::pipeline) fn note_window(address: &str, position: [i32; 2]) {
        let known = WINDOW.lock().is_ok_and(|mut window| {
            let previous = window.replace((address.to_string(), position));
            previous.is_some_and(|(known, _)| known == address)
        });
        if !known {
            set_pointer(address, false, false);
            if let Err(error) = hyprland::ignore_pointer_focus(address) {
                log::warn!("{error}");
            }
            // A new window makes Hyprland look at the pointer again, which can pass
            // the keyboard to a window the pointer only rests on. If the pointer moved
            // too, the user went to another window in the meantime.
            let typing_in = TYPING_IN.lock().ok().and_then(|slot| slot.clone());
            let rests = POINTER_BEFORE.lock().is_ok_and(|before| before.is_some() && *before == hyprland::cursor_position());
            if rests && typing_in.is_some() && hyprland::active_window().map(|window| window.address) != typing_in {
                return_keyboard();
            }
        }
    }

    pub(in crate::pipeline) fn move_note(position: [i32; 2]) {
        if let Some((_, at)) = WINDOW.lock().ok().as_deref_mut().and_then(Option::as_mut) {
            *at = position;
        }
    }

    pub(in crate::pipeline) fn window() -> Option<(String, [i32; 2])> {
        WINDOW.lock().ok()?.clone()
    }

    fn set_pointer(address: &str, open: bool, look_again: bool) {
        if let Err(error) = hyprland::set_pointer_input(address, open, look_again) {
            log::warn!("{error}");
        }
    }

    /// Other Wayland compositors keep the pointer to themselves. There the page
    /// only hears about it over the capsule, through the window's input region.
    pub(super) fn can_follow() -> bool {
        placement_backend() != PlacementBackend::CompositorDecides
    }

    pub(super) fn pointer_on_canvas(pill: &PillWindow) -> Option<(f64, f64)> {
        if !on_hyprland() {
            return super::native_pointer(pill);
        }
        let (x, y) = hyprland::cursor_position()?;
        let (_, [left, top]) = window()?;
        Some((x - f64::from(left), y - f64::from(top)))
    }

    pub(super) fn set_open(_pill: &PillWindow, open: bool, look_again: bool) {
        let Some((address, _)) = window().filter(|_| on_hyprland()) else { return };
        if open {
            remember_typing(Some(&address));
        } else {
            keep_focus();
        }
        set_pointer(&address, open, look_again);
    }

    /// Hyprland gives a clicked window the keyboard and has no setting against
    /// it, so the window the user was typing in gets it straight back.
    pub(super) fn keep_focus() {
        let Some((address, _)) = window().filter(|_| on_hyprland()) else { return };
        if hyprland::active_window().is_none_or(|active| active.address != address) {
            return;
        }
        return_keyboard();
    }
}

fn native_pointer(pill: &PillWindow) -> Option<(f64, f64)> {
    let scale = pill.scale_factor().ok()?.max(0.1);
    let origin = pill.outer_position().ok()?.to_logical::<f64>(scale);
    // Windows and X11 report both in physical pixels of one desktop. macOS converts
    // the pointer with the primary monitor's scale and the window with its own.
    let pointer_scale = if cfg!(target_os = "macos") {
        pill.app().primary_monitor().ok().flatten()?.scale_factor().max(0.1)
    } else {
        scale
    };
    let pointer = pill.app().cursor_position().ok()?.to_logical::<f64>(pointer_scale);
    Some((pointer.x - origin.x, pointer.y - origin.y))
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use std::sync::atomic::{AtomicBool, Ordering};
    use super::PillWindow;

    static WANTED: AtomicBool = AtomicBool::new(false);

    pub(super) fn can_follow() -> bool {
        true
    }

    pub(super) fn pointer_on_canvas(pill: &PillWindow) -> Option<(f64, f64)> {
        super::native_pointer(pill)
    }

    pub(super) fn set_open(pill: &PillWindow, open: bool, _look_again: bool) {
        WANTED.store(open, Ordering::SeqCst);
        let target = pill.clone();
        pill.app().run_on_main_thread(move || {
            crate::pipeline::pill::set_native_click_through(&target, !WANTED.load(Ordering::SeqCst));
        })
        .ok();
    }

    pub(super) fn keep_focus() {}
}

#[cfg(test)]
mod tests {
    use super::{distance, Hover, LEAVE, PATIENCE, REACH};

    const SMALL: [i32; 4] = [150, 150, 100, 36];
    const CARD: [i32; 4] = [70, 110, 260, 76];

    #[test]
    fn only_the_capsule_and_a_small_reach_accept_the_pointer() {
        let over = |x, y| distance(SMALL, x, y) < REACH;
        assert!(over(200.0, 168.0));
        assert!(over(147.0, 168.0));
        assert!(!over(140.0, 168.0));
        assert!(!over(200.0, 100.0));
        assert!(!over(200.0, 199.0));
    }

    #[test]
    fn a_pill_that_appears_under_a_resting_pointer_was_not_pointed_at() {
        let mut hover = Hover::default();
        for _ in 0..5 {
            assert!(!hover.update(Some(SMALL), Some((200.0, 168.0))));
        }
        assert!(hover.update(Some(SMALL), Some((201.0, 168.0))));
        assert!(hover.update(Some(CARD), Some((201.0, 168.0))));
    }

    #[test]
    fn a_pointer_on_the_edge_cannot_make_the_pill_open_and_close() {
        let mut hover = Hover::default();
        hover.update(Some(SMALL), Some((200.0, 120.0)));
        assert!(hover.update(Some(SMALL), Some((200.0, 150.0))));
        for step in 0..40 {
            let y = 110.0 - f64::from(step % 2) * (LEAVE - 1.0);
            assert!(hover.update(Some(CARD), Some((200.0, y))));
        }
        assert!(!hover.update(Some(CARD), Some((200.0, 110.0 - LEAVE - 1.0))));
        assert!(!hover.update(Some(SMALL), Some((200.0, 110.0))));
    }

    #[test]
    fn nothing_is_hovered_without_a_capsule_or_a_pointer() {
        let mut hover = Hover::default();
        hover.update(Some(SMALL), Some((0.0, 0.0)));
        assert!(hover.update(Some(SMALL), Some((200.0, 168.0))));
        assert!(!hover.update(None, Some((200.0, 168.0))));
        hover.update(Some(SMALL), Some((201.0, 168.0)));
        assert!(hover.update(Some(SMALL), Some((202.0, 168.0))));
        assert!(hover.update(Some(SMALL), None));
        assert!(hover.update(Some(SMALL), Some((202.0, 168.0))));
        assert!(!(0..PATIENCE).map(|_| hover.update(Some(SMALL), None)).last().unwrap());
    }
}
