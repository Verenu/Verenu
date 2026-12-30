//! What a screen reader finds in the pill on Windows: real buttons and texts that belong
//! to its window. A layered window never paints them, and the pointer goes through them.
use crate::pipeline::native_pill::layout::{Button, BUTTONS};
use crate::pipeline::native_pill::pill::Pill;
use crate::pipeline::native_pill::scene::button_box;
use crate::pipeline::native_pill::speech::{name, name_of_more};
use super::super::{send, Message};
use super::super::{HEIGHT, WIDTH};
use windows::core::{w, BSTR, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Accessibility::{NotificationKind_Other, NotificationProcessing_MostRecent, UiaHostProviderFromHwnd, UiaRaiseNotificationEvent};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, SetWindowPos, SetWindowTextW, ShowWindow, BM_CLICK, HTTRANSPARENT, SWP_NOACTIVATE, SWP_NOZORDER,
    SW_HIDE, SW_SHOWNA, WINDOW_EX_STYLE, WINDOW_STYLE, WM_NCHITTEST, WS_CHILD, WS_VISIBLE,
};

pub(super) struct Speech {
    /// Says what the pill is and does.
    name: Option<HWND>,
    /// Says what just happened.
    news: Option<HWND>,
    buttons: Vec<(Button, HWND)>,
    label: String,
    said: String,
    shown: Vec<Option<[i32; 4]>>,
    all: bool,
}

fn child(parent: HWND, class: PCWSTR, text: &str, style: WINDOW_STYLE) -> Option<HWND> {
    unsafe {
        let made = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            &HSTRING::from(text),
            WS_CHILD | style,
            0,
            0,
            WIDTH,
            HEIGHT,
            Some(parent),
            None,
            None,
            None,
        );
        made.inspect_err(|error| log::warn!("a screen reader will miss a part of the pill: {error}")).ok()
    }
}

/// The pill draws and presses its buttons itself. This is only for whoever cannot see them.
unsafe extern "system" fn handle(window: HWND, message: u32, wide: WPARAM, long: LPARAM, _: usize, button: usize) -> LRESULT {
    match message {
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        BM_CLICK => {
            if let Some(button) = BUTTONS.get(button) {
                send(Message::Press(*button));
            }
            LRESULT(0)
        }
        _ => DefSubclassProc(window, message, wide, long),
    }
}

impl Speech {
    pub(super) fn new(window: HWND) -> Self {
        let name_window = child(window, w!("STATIC"), "", WS_VISIBLE);
        let news = child(window, w!("STATIC"), "", WS_VISIBLE);
        let buttons: Vec<_> = BUTTONS
            .into_iter()
            .filter(|button| *button != Button::Sign)
            .filter_map(|button| {
                let made = child(window, w!("BUTTON"), name(button), WINDOW_STYLE(0))?;
                let _ = unsafe { SetWindowSubclass(made, Some(handle), 0, button as usize) };
                Some((button, made))
            })
            .collect();
        let shown = vec![None; buttons.len()];
        Self { name: name_window, news, buttons, label: String::new(), said: String::new(), shown, all: false }
    }

    /// Puts the names and buttons where the pill has them now.
    pub(super) fn follow(&mut self, pill: &Pill, scale: f64) {
        if self.label != pill.label() {
            self.label = pill.label().to_string();
            write(self.name, &self.label);
        }
        let engine = pill.engine();
        for ((button, window), shown) in self.buttons.iter().zip(&mut self.shown) {
            let at = engine.enabled[*button as usize].then(|| button_box(engine, *button).map(|side| (side * scale).round() as i32));
            // On the way to its place it is only moved once it is there.
            if at.is_some() == shown.is_some() && (at == *shown || engine.wants_frame()) {
                continue;
            }
            *shown = at;
            unsafe {
                if let Some([x, y, width, height]) = at {
                    let _ = SetWindowPos(*window, None, x, y, width, height, SWP_NOZORDER | SWP_NOACTIVATE);
                }
                let _ = ShowWindow(*window, if at.is_some() { SW_SHOWNA } else { SW_HIDE });
            }
        }
        if self.all != pill.shows_all() {
            self.all = pill.shows_all();
            write(self.buttons.iter().find(|(button, _)| *button == Button::More).map(|(_, window)| *window), name_of_more(self.all));
        }
    }

    pub(super) fn say(&mut self, text: &str) {
        if self.said == text {
            return;
        }
        self.said = text.to_string();
        write(self.news, text);
        if let Some(news) = self.news.filter(|_| !text.is_empty()) {
            // Read out right away. The usual mark for a text that does this has no effect on
            // the text controls of current Windows.
            let read_out = || unsafe {
                UiaRaiseNotificationEvent(
                    &UiaHostProviderFromHwnd(news)?,
                    NotificationKind_Other,
                    NotificationProcessing_MostRecent,
                    &BSTR::from(text),
                    &BSTR::from("verenu-pill"),
                )
            };
            if let Err(error) = read_out() {
                log::warn!("a screen reader will not say the pill's news: {error}");
            }
        }
    }
}

fn write(window: Option<HWND>, text: &str) {
    if let Some(window) = window {
        let _ = unsafe { SetWindowTextW(window, &HSTRING::from(text)) };
    }
}
