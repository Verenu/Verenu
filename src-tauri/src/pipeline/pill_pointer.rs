//! Gives the capsule clicks without taking any from the window underneath.
//!
//! Windows, macOS, and Hyprland can only switch the pointer on or off for a
//! whole window, and the pill's transparent canvas is larger than its capsule.
//! While the capsule has buttons, this follows the pointer and opens the window
//! only while the pointer is over the capsule.
use super::pill::clickable_rect;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::WebviewWindow;

const POLL: Duration = Duration::from_millis(16);
/// Opens slightly early so a fast click never lands before the window does.
const REACH: f64 = 4.0;

static WATCHING: AtomicBool = AtomicBool::new(false);

fn contains(rect: [i32; 4], x: f64, y: f64) -> bool {
    let [left, top, width, height] = rect.map(f64::from);
    x >= left - REACH && x < left + width + REACH && y >= top - REACH && y < top + height + REACH
}

/// Follows the pointer until the capsule stops accepting clicks.
pub(super) fn watch(pill: WebviewWindow) {
    if !platform::needed() || WATCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    tauri::async_runtime::spawn_blocking(move || loop {
        let mut open = false;
        while let Some(rect) = clickable_rect() {
            let inside = platform::pointer_in_canvas(&pill).is_some_and(|(x, y)| contains(rect, x, y));
            if inside != open {
                open = inside;
                platform::set_open(&pill, open);
            }
            std::thread::sleep(POLL);
        }
        if open {
            platform::set_open(&pill, false);
        }
        WATCHING.store(false, Ordering::SeqCst);
        // A new clickable state may have arrived after the last check.
        if clickable_rect().is_none() || WATCHING.swap(true, Ordering::SeqCst) {
            break;
        }
    });
}

#[cfg(target_os = "linux")]
pub(super) use platform::{forget_window, note_window};

#[cfg(target_os = "linux")]
mod platform {
    use crate::core::hyprland;
    use crate::pipeline::{placement_backend, PlacementBackend};
    use std::sync::Mutex;
    use tauri::WebviewWindow;

    static WINDOW: Mutex<Option<(String, [i32; 2])>> = Mutex::new(None);

    /// Call before showing the pill, so the window that appears counts as new.
    pub(in crate::pipeline) fn forget_window() {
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
            set_pointer(address, false);
        }
    }

    fn set_pointer(address: &str, open: bool) {
        if let Err(error) = hyprland::set_pointer_input(address, open) {
            log::warn!("{error}");
        }
    }

    /// Elsewhere the GTK input region already limits clicks to the capsule.
    pub(super) fn needed() -> bool {
        placement_backend() == PlacementBackend::Hyprland
    }

    pub(super) fn pointer_in_canvas(_pill: &WebviewWindow) -> Option<(f64, f64)> {
        let (x, y) = hyprland::cursor_position()?;
        let window = WINDOW.lock().ok()?;
        let (_, [left, top]) = window.as_ref()?;
        Some((x - f64::from(*left), y - f64::from(*top)))
    }

    pub(super) fn set_open(_pill: &WebviewWindow, open: bool) {
        let address = WINDOW.lock().ok().and_then(|window| window.as_ref().map(|(address, _)| address.clone()));
        if let Some(address) = address {
            set_pointer(&address, open);
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod platform {
    use tauri::WebviewWindow;

    pub(super) fn needed() -> bool {
        true
    }

    pub(super) fn pointer_in_canvas(pill: &WebviewWindow) -> Option<(f64, f64)> {
        let scale = pill.scale_factor().ok()?.max(0.1);
        let origin = pill.outer_position().ok()?.to_logical::<f64>(scale);
        // Windows reports both in physical pixels of one desktop. macOS converts
        // the pointer with the primary monitor's scale and the window with its own.
        let pointer_scale = if cfg!(target_os = "macos") {
            pill.primary_monitor().ok().flatten()?.scale_factor().max(0.1)
        } else {
            scale
        };
        let pointer = pill.cursor_position().ok()?.to_logical::<f64>(pointer_scale);
        Some((pointer.x - origin.x, pointer.y - origin.y))
    }

    pub(super) fn set_open(pill: &WebviewWindow, open: bool) {
        crate::pipeline::pill::set_native_click_through(pill, !open);
    }
}

#[cfg(test)]
mod tests {
    use super::contains;

    #[test]
    fn only_the_capsule_and_a_small_reach_accept_the_pointer() {
        let capsule = [150, 150, 100, 36];
        assert!(contains(capsule, 200.0, 168.0));
        assert!(contains(capsule, 147.0, 168.0));
        assert!(!contains(capsule, 140.0, 168.0));
        assert!(!contains(capsule, 200.0, 100.0));
        assert!(!contains(capsule, 200.0, 199.0));
    }
}
