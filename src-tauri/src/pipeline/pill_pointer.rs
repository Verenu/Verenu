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
/// Often enough while the pointer is nowhere near.
const FAR_POLL: Duration = Duration::from_millis(48);
const NEAR: f64 = 160.0;
/// Opens slightly early so a fast click never lands before the window does.
const REACH: f64 = 4.0;
/// How far the pointer has to get away before it has left. More than `REACH`,
/// so a pointer resting on the edge cannot make the pill open and close.
const LEAVE: f64 = 12.0;

/// About half a second.
const PATIENCE: u32 = 12;

static WATCHING: AtomicBool = AtomicBool::new(false);
/// Whether the window accepts the pointer. Locked while it is being switched.
static OPEN: Mutex<bool> = Mutex::new(false);
static PASTING: AtomicBool = AtomicBool::new(false);

/// How far a point is outside the capsule. 0 is on it.
fn distance(rect: [i32; 4], x: f64, y: f64) -> f64 {
    let [left, top, width, height] = rect.map(f64::from);
    let dx = (left - x).max(x - left - width).max(0.0);
    let dy = (top - y).max(y - top - height).max(0.0);
    dx.max(dy)
}

/// Decides whether the pointer is on the pill.
#[derive(Default)]
struct Hover {
    on: bool,
    last: Option<(f64, f64)>,
    /// How many looks in a row did not find the pointer.
    lost: u32,
}

impl Hover {
    /// A pill that appears or grows under a resting pointer was not pointed at,
    /// so only a pointer that moves can arrive.
    ///
    /// While the window is being placed again, nobody can say where the pointer is
    /// on it. That does not mean it left.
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

/// Follows the pointer until the pill leaves the screen.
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
            // The page can take over from a native pill that got no window.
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
            // The page forgot the pointer when the pill left, even if it is back already.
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
        // The pill may have come back after the last check.
        if !is_on_screen() || WATCHING.swap(true, Ordering::SeqCst) {
            break;
        }
    });
}

/// Returns whether the window is open now.
fn switch(pill: &PillWindow, over: bool) -> bool {
    let Ok(mut open) = OPEN.lock() else { return false };
    // Read under the lock, so a state that just closed the pill stays closed.
    let wanted = over && clickable_rect().is_some() && !PASTING.load(Ordering::SeqCst);
    if *open != wanted {
        *open = wanted;
        // A pill that closes under the pointer, like for a paste, leaves it alone.
        platform::set_open(pill, wanted, wanted || !over);
    }
    wanted
}

/// Gives every click back to the window underneath.
pub(super) fn close(pill: &PillWindow) {
    let Ok(mut open) = OPEN.lock() else { return };
    if std::mem::take(&mut *open) {
        platform::set_open(pill, false, false);
    }
}

/// Keeps a click on the pill from taking the keyboard while keys are being sent.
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
    /// The window that had the keyboard before the pill appeared or could be clicked.
    static TYPING_IN: Mutex<Option<String>> = Mutex::new(None);
    /// Where the pointer was just before the pill appeared.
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

    /// Call before showing the pill, so the window that appears counts as new.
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

    /// Records where the compositor put the pill. A window seen for the first
    /// time is closed to the pointer, which also clears any user rule. That can
    /// be a later placement pass when the window was slow to appear.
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

    /// Elsewhere the GTK input region already limits clicks to the capsule.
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

/// The pointer on the pill's canvas, from the window system's own coordinates.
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
        // The caller holds `OPEN`, which the main thread may be waiting for, and
        // window calls from here can wait for the main thread. So only that thread
        // makes them. It uses the newest wish, because its own calls skip the queue.
        WANTED.store(open, Ordering::SeqCst);
        let target = pill.clone();
        pill.app().run_on_main_thread(move || {
            crate::pipeline::pill::set_native_click_through(&target, !WANTED.load(Ordering::SeqCst));
        })
        .ok();
    }

    /// The window is created so that it can never take the keyboard.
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
        // It stays once it is there, even if it rests.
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
        // The smaller capsule is further away than the card's edge was.
        assert!(!hover.update(Some(SMALL), Some((200.0, 110.0))));
    }

    #[test]
    fn nothing_is_hovered_without_a_capsule_or_a_pointer() {
        let mut hover = Hover::default();
        hover.update(Some(SMALL), Some((0.0, 0.0)));
        assert!(hover.update(Some(SMALL), Some((200.0, 168.0))));
        assert!(!hover.update(None, Some((200.0, 168.0))));
        // Not knowing for a moment changes nothing. Not knowing for long does.
        hover.update(Some(SMALL), Some((201.0, 168.0)));
        assert!(hover.update(Some(SMALL), Some((202.0, 168.0))));
        assert!(hover.update(Some(SMALL), None));
        assert!(hover.update(Some(SMALL), Some((202.0, 168.0))));
        assert!(!(0..PATIENCE).map(|_| hover.update(Some(SMALL), None)).last().unwrap());
    }
}
