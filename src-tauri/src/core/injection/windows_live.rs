//! Writes a made-up text into real fields of a Windows PC and reads it back with UI Automation. It takes no pictures
//! and needs nobody at the keyboard. Run it on a machine that nobody is using:
//!
//! ```text
//! set VERENU_LIVE_FIELD=start        opens Start with the Windows key, and closes it again
//! set VERENU_LIVE_FIELD=foreground   uses the field that has the focus
//! set VERENU_LIVE_EXPECT=query       or "sentence" for a field that must keep its punctuation
//! verenu_lib-….exe --ignored --exact core::injection::windows_live::writes_into_a_real_field --nocapture
//! ```
use super::*;
use crate::core::context_probe::read_injection_context_probe;
use crate::core::window_geometry::WindowTarget;
use std::time::Duration;

const SENTENCE: &str = "What is the weather in Paris?";
const QUERY: &str = "what is the weather in Paris";

fn tap(key: ::windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY) {
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP};
    let event = |up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT { wVk: key, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, ..Default::default() },
        },
    };
    let events = [event(false), event(true)];
    // SAFETY: `events` is a valid array of correctly sized structures.
    unsafe { SendInput(&events, std::mem::size_of::<INPUT>() as i32) };
}

/// What the paste code used to insist on: does the window's thread name a control with the focus?
fn has_classic_focus(target: &WindowTarget) -> bool {
    use ::windows::Win32::Foundation::HWND;
    use ::windows::Win32::UI::WindowsAndMessaging::{GetGUIThreadInfo, GetWindowThreadProcessId, GUITHREADINFO};
    let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: both calls accept any window handle, and `info` has its size set.
    unsafe {
        let thread = GetWindowThreadProcessId(HWND(target.id as *mut core::ffi::c_void), None);
        GetGUIThreadInfo(thread, &mut info).is_ok() && !info.hwndFocus.0.is_null()
    }
}

#[tokio::test]
#[ignore = "types into the focused field of a real Windows PC"]
async fn writes_into_a_real_field() {
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_LWIN};
    let start = std::env::var("VERENU_LIVE_FIELD").as_deref() == Ok("start");
    let expected = if std::env::var("VERENU_LIVE_EXPECT").as_deref() == Ok("sentence") { SENTENCE } else { QUERY };
    if start {
        tap(VK_LWIN);
        tokio::time::sleep(Duration::from_millis(1500)).await;
    }
    let target = WindowTarget::capture_foreground();
    // Somebody else's window must never get the text.
    let in_start = |target: &WindowTarget| {
        target.process_name().is_some_and(|name| {
            let name = name.to_lowercase();
            name.starts_with("search") || name.starts_with("startmenu")
        })
    };
    assert!(!start || in_start(&target), "Start did not open, nothing was written");
    let before = read_injection_context_probe().await;
    println!(
        "VERENU_LIVE before process={:?} classic_focus={} source={} control={} search={:?}",
        target.process_name(),
        has_classic_focus(&target),
        before.source.as_str(),
        before.control_type,
        before.search,
    );
    let clipboard = windows::read_clipboard_text().await;
    let query = || {
        crate::core::search_text::for_search(
            SENTENCE,
            &crate::core::search_text::Spoken {
                transcript: SENTENCE,
                verbatim: &[],
                language: "en",
                lower_sentence_starts: true,
            },
        )
    };
    let began = std::time::Instant::now();
    let result =
        inject_text(SENTENCE, &query, &target, true, true, "casual", "en", false, false, false, &|| false).await;
    let took = began.elapsed().as_millis();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let after = read_injection_context_probe().await;
    let shown = format!("{}{}", after.context_tail, after.context_head);
    // Start may complete the query behind the caret.
    let arrived = if start { after.context_tail.ends_with(expected) } else { shown.trim_end().ends_with(expected) };
    println!(
        "VERENU_LIVE after result={} ms={took} process={:?} source={} arrived={arrived} clipboard_kept={}",
        result.as_ref().map_or_else(|error| format!("error: {error}"), |outcome| outcome.case_decision.to_string()),
        WindowTarget::capture_foreground().process_name(),
        after.source.as_str(),
        clipboard == windows::read_clipboard_text().await,
    );
    if start && in_start(&WindowTarget::capture_foreground()) {
        println!("VERENU_LIVE Start holds {shown:?}");
    }
    if start {
        for _ in 0..2 {
            tap(VK_ESCAPE);
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }
    assert!(result.is_ok() && arrived, "the field does not hold the expected text");
}
