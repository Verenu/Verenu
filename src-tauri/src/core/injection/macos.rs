use super::*;
use std::time::Duration;

struct ChunkBackend<'a> {
    target_pid: i32,
    restore: &'a mut ClipboardRestoreGuard,
}
impl chunks::PasteBackend for ChunkBackend<'_> {
    async fn check(&mut self) -> anyhow::Result<()> {
        anyhow::ensure!(crate::system::mac_app::frontmost_pid() == Some(self.target_pid), "Paste target lost focus");
        anyhow::ensure!(crate::system::mac_app::is_accessibility_verified() || crate::commands::check_accessibility_permission(false), "Accessibility permission is required for paste");
        if let Some(expected) = self.restore.expected_change_count {
            anyhow::ensure!(crate::system::mac_app::pasteboard_change_count() == Some(expected), "Clipboard changed during paste");
        }
        Ok(())
    }
    async fn write(&mut self, text: &str) -> anyhow::Result<()> {
        match crate::system::mac_app::pasteboard_write_string(text) {
            Ok(count) => { self.restore.mark_temporary_write(count); Ok(()) }
            Err(count) => { self.restore.mark_temporary_write(count); anyhow::bail!("Could not write pasteboard payload") }
        }
    }
    async fn paste(&mut self) -> anyhow::Result<()> {
        let posted = tokio::task::spawn_blocking(|| -> Option<()> {
            use core_graphics::{event::{CGEvent, CGEventFlags, CGEventTapLocation}, event_source::{CGEventSource, CGEventSourceStateID}};
            let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState).ok()?;
            let down = CGEvent::new_keyboard_event(source.clone(), 55, true).ok()?;
            let v_down = CGEvent::new_keyboard_event(source.clone(), 9, true).ok()?;
            let v_up = CGEvent::new_keyboard_event(source.clone(), 9, false).ok()?;
            let up = CGEvent::new_keyboard_event(source, 55, false).ok()?;
            crate::core::hotkey::begin_synthetic_paste_suppression(400);
            for event in [down, v_down, v_up] {
                event.set_flags(CGEventFlags::CGEventFlagCommand);
                event.post(CGEventTapLocation::HID);
                std::thread::sleep(Duration::from_millis(8));
            }
            up.set_flags(CGEventFlags::empty());
            up.post(CGEventTapLocation::HID);
            Some(())
        }).await.ok().flatten();
        anyhow::ensure!(posted.is_some(), "Could not dispatch paste keys");
        Ok(())
    }
}

pub(super) async fn copy_to_clipboard(text: &str) -> anyhow::Result<()> {
    crate::system::mac_app::pasteboard_write_string(text)
        .map(|_| ())
        .map_err(|_| anyhow::anyhow!("Could not write pasteboard text"))
}

struct ClipboardRestoreGuard {
    saved: Option<crate::system::mac_app::PasteboardSnapshot>,
    expected_change_count: Option<isize>,
}
impl ClipboardRestoreGuard {
    fn new(saved: Option<crate::system::mac_app::PasteboardSnapshot>) -> Self {
        Self {
            saved,
            expected_change_count: None,
        }
    }
    fn mark_temporary_write(&mut self, change_count: isize) {
        self.expected_change_count = Some(change_count);
    }
    fn restore_now(&mut self) {
        if let (Some(saved), Some(expected)) =
            (self.saved.take(), self.expected_change_count.take())
        {
            saved.restore_if_unchanged(expected);
        }
    }
}
impl Drop for ClipboardRestoreGuard {
    fn drop(&mut self) {
        self.restore_now();
    }
}

pub(super) async fn inject_text(
    text: &str,
    target: &crate::core::window_geometry::WindowTarget,
    options: &Options<'_>,
    paste_in_chunks: bool,
    press_enter: bool,
    quiet: &super::Quiet<'_>,
) -> anyhow::Result<InjectionOutcome> {
    use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation, CGKeyCode};
    use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};

    const VK_ANSI_V: CGKeyCode = 9;
    let target_hwnd = target.id;

    let _injection_guard = super::injection_lock().lock().await;

    let was_focused = crate::system::mac_app::frontmost_pid() == Some((target_hwnd & 0xFFFF_FFFF) as i32);
    if target_hwnd != 0 {
        let pid = (target_hwnd & 0xFFFFFFFF) as i32;
        crate::system::mac_app::activate_pid(pid);
        tokio::time::sleep(Duration::from_millis(120)).await;
    }

    let saved = crate::system::mac_app::pasteboard_snapshot();
    let mut restore_guard = ClipboardRestoreGuard::new(saved);

    let mut injection_probe = if options.contextual_caps || options.auto_spacing || press_enter {
        crate::core::context_probe::read_injection_context_probe().await
    } else {
        unavailable_injection_probe()
    };
    let target_pid = target_hwnd & 0xFFFF_FFFF;
    if injection_probe.target_id != 0 && injection_probe.target_id != target_pid {
        log::debug!(
            "injection: rejecting stale AX probe target_pid={} probe_pid={}",
            target_pid,
            injection_probe.target_id
        );
        injection_probe = unavailable_injection_probe();
    }
    let place = Place::new(target_hwnd, &target.process_name().unwrap_or_default(), target_pid);
    let plan = insertion::plan(text, options, &place, &injection_probe);
    let adjusted = plan.text.clone();

    if paste_in_chunks {
        let mut backend = ChunkBackend { target_pid: target_pid as i32, restore: &mut restore_guard };
        let result = chunks::paste(&mut backend, &adjusted, quiet).await;
        restore_guard.restore_now();
        if let Err(error) = result {
            if !error.is::<super::TalkingAgain>() {
                insertion::paste_uncertain(&place);
            }
            return Err(error);
        }
        insertion::pasted(&adjusted, options, &place, &injection_probe);
        let mut outcome = InjectionOutcome::new(plan, &injection_probe);
        if press_enter {
            outcome.enter = enter::press_when_landed(target, target, was_focused, &injection_probe, &adjusted, quiet).await;
            forget_sent(outcome.enter, &place);
        }
        return Ok(outcome);
    }
    quiet.check()?;
    let change_count = match crate::system::mac_app::pasteboard_write_string(&adjusted) {
        Ok(change_count) => change_count,
        Err(change_count) => {
            restore_guard.mark_temporary_write(change_count);
            anyhow::bail!("Could not write temporary pasteboard payload");
        }
    };
    restore_guard.mark_temporary_write(change_count);
    tokio::time::sleep(Duration::from_millis(20)).await;
    quiet.check()?;

    if !crate::system::mac_app::is_accessibility_verified()
        && !crate::commands::check_accessibility_permission(false)
    {
        log::error!(
            "inject_text: Cmd+V injection attempted but Accessibility is not granted — \
             grant Verenu Accessibility permission in System Settings → Privacy & Security → Accessibility"
        );
    }

    const VK_COMMAND: CGKeyCode = 55;
    let posted = tokio::task::spawn_blocking(move || -> Option<()> {
        use std::{thread::sleep, time::Duration as Std};
        let src = CGEventSource::new(CGEventSourceStateID::CombinedSessionState).ok()?;
        crate::core::hotkey::begin_synthetic_paste_suppression(400);
        let cmd_down = CGEvent::new_keyboard_event(src.clone(), VK_COMMAND, true).ok()?;
        cmd_down.set_flags(CGEventFlags::CGEventFlagCommand);
        cmd_down.post(CGEventTapLocation::HID);
        sleep(Std::from_millis(8));
        let result = (|| -> Option<()> {
            let v_down = CGEvent::new_keyboard_event(src.clone(), VK_ANSI_V, true).ok()?;
            v_down.set_flags(CGEventFlags::CGEventFlagCommand);
            v_down.post(CGEventTapLocation::HID);
            sleep(Std::from_millis(8));
            if let Ok(v_up) = CGEvent::new_keyboard_event(src.clone(), VK_ANSI_V, false) {
                v_up.set_flags(CGEventFlags::CGEventFlagCommand);
                v_up.post(CGEventTapLocation::HID);
                sleep(Std::from_millis(8));
                Some(())
            } else {
                None
            }
        })();
        if let Ok(cmd_up) = CGEvent::new_keyboard_event(src, VK_COMMAND, false) {
            cmd_up.set_flags(CGEventFlags::empty());
            cmd_up.post(CGEventTapLocation::HID);
        }
        result
    })
    .await
    .ok()
    .flatten();

    log::info!(
        "inject_text(macos): target_pid={} text_len={} posted={}",
        (target_hwnd & 0xFFFFFFFF) as i32,
        adjusted.len(),
        posted.is_some(),
    );

    let settled = tokio::time::Instant::now() + Duration::from_millis(120);
    let enter = if press_enter && posted.is_some() {
        enter::press_when_landed(target, target, was_focused, &injection_probe, &adjusted, quiet).await
    } else {
        Enter::NotAsked
    };
    if enter != Enter::Pressed {
        tokio::time::sleep_until(settled).await;
    }

    restore_guard.restore_now();

    if posted.is_none() {
        return Err(anyhow::anyhow!(
            "inject_text: failed to synthesise Cmd+V — grant Verenu Accessibility permission"
        ));
    }

    if crate::system::mac_app::is_accessibility_verified() {
        insertion::pasted(&adjusted, options, &place, &injection_probe);
    } else {
        insertion::paste_uncertain(&place);
    }
    forget_sent(enter, &place);
    Ok(InjectionOutcome { enter, ..InjectionOutcome::new(plan, &injection_probe) })
}

pub(super) async fn press_enter() -> Result<(), enter::Withheld> {
    let posted = tokio::task::spawn_blocking(|| -> Option<()> {
        use core_graphics::{event::{CGEvent, CGEventFlags, CGEventTapLocation}, event_source::{CGEventSource, CGEventSourceStateID}};
        const VK_RETURN: u16 = 36;
        let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState).ok()?;
        let down = CGEvent::new_keyboard_event(source.clone(), VK_RETURN, true).ok()?;
        let up = CGEvent::new_keyboard_event(source, VK_RETURN, false).ok()?;
        // Without this a held Shift or Command would turn it into another key.
        down.set_flags(CGEventFlags::empty());
        up.set_flags(CGEventFlags::empty());
        down.post(CGEventTapLocation::HID);
        std::thread::sleep(Duration::from_millis(8));
        up.post(CGEventTapLocation::HID);
        Some(())
    })
    .await
    .ok()
    .flatten();
    posted.ok_or(enter::Withheld::KeyFailed)
}
