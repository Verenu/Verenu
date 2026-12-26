//! Takes back the last dictation by sending the target app its own undo
//! shortcut. Verenu never edits the document itself, so this is only offered
//! where that shortcut means "undo": not in terminals, where Ctrl+Z suspends
//! the running program, not on a compositor that cannot deliver keys, and not on
//! macOS, where clicking the pill takes focus away from the document.
use crate::core::window_geometry::WindowTarget;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Long enough to reach for the pill, short enough that the paste is still the
/// last thing that happened in the document.
const UNDO_WINDOW: Duration = Duration::from_secs(12);

static LAST_PASTE: Mutex<Option<(WindowTarget, Instant)>> = Mutex::new(None);

#[cfg(any(target_os = "windows", test))]
fn is_terminal_process(process: &str) -> bool {
    let name = process.trim().to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    [
        "alacritty", "cmd", "conhost", "hyper", "kitty", "mintty", "openconsole", "powershell", "pwsh",
        "putty", "rio", "tabby", "warp", "wezterm", "wezterm-gui", "windowsterminal", "wsl",
    ]
    .contains(&name)
}

fn supports_undo(target: &WindowTarget) -> bool {
    #[cfg(target_os = "linux")]
    {
        crate::pipeline::placement_backend() == crate::pipeline::PlacementBackend::Hyprland
            && target.linux.as_ref().is_some_and(|window| {
                !crate::core::hyprland::is_terminal(&window.class_name, &window.tags)
            })
    }
    #[cfg(target_os = "windows")]
    {
        target.id != 0 && target.process_name().is_some_and(|name| !is_terminal_process(&name))
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let _ = target;
        false
    }
}

/// Records a completed paste. Returns whether undo can be offered for it.
pub(crate) fn remember(target: &WindowTarget) -> bool {
    let supported = supports_undo(target);
    if let Ok(mut last) = LAST_PASTE.lock() {
        *last = supported.then(|| (target.clone(), Instant::now()));
    }
    supported
}

pub(crate) fn forget() {
    if let Ok(mut last) = LAST_PASTE.lock() {
        *last = None;
    }
}

fn take_fresh(now: Instant) -> Option<WindowTarget> {
    let (target, pasted_at) = LAST_PASTE.lock().ok()?.take()?;
    (now.saturating_duration_since(pasted_at) < UNDO_WINDOW).then_some(target)
}

/// Undoes the last paste once. A second call has nothing left to undo.
pub(crate) fn undo_last() -> Result<(), String> {
    let target = take_fresh(Instant::now()).ok_or("There is nothing to undo")?;
    send(&target)?;
    crate::core::injection::reset_injection_history();
    Ok(())
}

#[cfg(target_os = "linux")]
fn send(target: &WindowTarget) -> Result<(), String> {
    let window = target.linux.as_ref().ok_or("The original window is unavailable")?;
    crate::core::hyprland::focus(&window.address)?;
    let focused = crate::core::hyprland::active_window().map(|active| active.address);
    if focused.as_deref() != Some(window.address.as_str()) {
        return Err("The original window is no longer focused".into());
    }
    crate::core::hyprland::dispatch_undo()
}

#[cfg(target_os = "windows")]
fn send(target: &WindowTarget) -> Result<(), String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY, VK_CONTROL, VK_Z,
    };
    if crate::core::window_context::get_foreground_hwnd() != target.id {
        return Err("The original window is no longer focused".into());
    }
    let key = |vk: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() },
                ..Default::default()
            },
        },
    };
    crate::core::hotkey::begin_synthetic_paste_suppression(500);
    let events = [key(VK_CONTROL, false), key(VK_Z, false), key(VK_Z, true), key(VK_CONTROL, true)];
    let sent = unsafe { SendInput(&events, std::mem::size_of::<INPUT>() as i32) };
    if sent != events.len() as u32 {
        let release = [key(VK_Z, true), key(VK_CONTROL, true)];
        unsafe { SendInput(&release, std::mem::size_of::<INPUT>() as i32) };
        return Err("Could not send undo".into());
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", target_os = "windows")))]
fn send(_target: &WindowTarget) -> Result<(), String> {
    Err("Undo is not available on this platform".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminals_never_offer_undo() {
        for name in ["WindowsTerminal.exe", "pwsh.exe", "cmd", "kitty"] {
            assert!(is_terminal_process(name), "{name}");
        }
        for name in ["notepad.exe", "Slack", "chrome.exe", "TerminalNotes.exe"] {
            assert!(!is_terminal_process(name), "{name}");
        }
    }

    #[test]
    fn an_undo_is_used_once_and_expires() {
        let now = Instant::now();
        let set = |at| *LAST_PASTE.lock().unwrap() = Some((WindowTarget::default(), at));
        set(now);
        assert!(take_fresh(now).is_some());
        assert!(take_fresh(now).is_none());
        set(now);
        assert!(take_fresh(now + UNDO_WINDOW).is_none());
        set(now);
        forget();
        assert!(take_fresh(now).is_none());
    }
}
