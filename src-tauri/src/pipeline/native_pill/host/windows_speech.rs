//! What a screen reader finds in the pill on Windows: real buttons and texts that belong
//! to its window. A layered window never paints them, and the pointer goes through them.
use crate::pipeline::native_pill::layout::{Button, BUTTONS};
use crate::pipeline::native_pill::pill::Pill;
use crate::pipeline::native_pill::scene::button_box;
use crate::pipeline::native_pill::speech::{describe, name, name_of_more};
use super::super::{send, Message};
use super::super::{HEIGHT, WIDTH};
use windows::core::{implement, w, IUnknown, BSTR, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    IRawElementProviderSimple, IRawElementProviderSimple_Impl, NotificationKind_Other, NotificationProcessing_MostRecent, Polite,
    ProviderOptions, ProviderOptions_ServerSideProvider, ProviderOptions_UseComThreading, UIA_LiveSettingPropertyId, UiaHostProviderFromHwnd,
    UiaRaiseNotificationEvent, UiaReturnRawElementProvider, UiaRootObjectId, UIA_PATTERN_ID, UIA_PROPERTY_ID,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, SetWindowPos, SetWindowTextW, ShowWindow, BM_CLICK, HTTRANSPARENT, SWP_NOACTIVATE, SWP_NOZORDER,
    SW_HIDE, SW_SHOWNA, WINDOW_EX_STYLE, WINDOW_STYLE, WM_DESTROY, WM_GETOBJECT, WM_NCHITTEST, WS_CHILD, WS_VISIBLE,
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
    /// Where they were in the picture before.
    before: Vec<Option<[i32; 4]>>,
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

/// The text that says what just happened. Windows knows everything else about its window.
/// It passes news on to other programs only from an object like this, and drops them without
/// an error if they come from a plain text control.
#[implement(IRawElementProviderSimple)]
struct News(HWND);

impl IRawElementProviderSimple_Impl for News_Impl {
    fn ProviderOptions(&self) -> windows::core::Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }

    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> windows::core::Result<IUnknown> {
        Err(windows::core::Error::empty())
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> windows::core::Result<VARIANT> {
        Ok(if property == UIA_LiveSettingPropertyId { VARIANT::from(Polite.0) } else { VARIANT::default() })
    }

    fn HostRawElementProvider(&self) -> windows::core::Result<IRawElementProviderSimple> {
        unsafe { UiaHostProviderFromHwnd(self.0) }
    }
}

unsafe extern "system" fn handle_news(window: HWND, message: u32, wide: WPARAM, long: LPARAM, _: usize, _: usize) -> LRESULT {
    match message {
        WM_NCHITTEST => return LRESULT(HTTRANSPARENT as isize),
        // Only the lower half counts.
        WM_GETOBJECT if long.0 as i32 == UiaRootObjectId => {
            let news: IRawElementProviderSimple = News(window).into();
            return UiaReturnRawElementProvider(window, wide, long, &news);
        }
        WM_DESTROY => {
            UiaReturnRawElementProvider(window, WPARAM(0), LPARAM(0), None);
        }
        _ => {}
    }
    DefSubclassProc(window, message, wide, long)
}

impl Speech {
    pub(super) fn new(window: HWND) -> Self {
        let name_window = child(window, w!("STATIC"), "", WS_VISIBLE);
        let news = child(window, w!("STATIC"), "", WS_VISIBLE).inspect(|news| {
            let _ = unsafe { SetWindowSubclass(*news, Some(handle_news), 0, 0) };
        });
        let buttons: Vec<_> = BUTTONS
            .into_iter()
            .filter(|button| *button != Button::Sign)
            .filter_map(|button| {
                let made = child(window, w!("BUTTON"), name(button), WINDOW_STYLE(0))?;
                let _ = unsafe { SetWindowSubclass(made, Some(handle), 0, button as usize) };
                Some((button, made))
            })
            .collect();
        let none = vec![None; buttons.len()];
        Self { name: name_window, news, buttons, label: String::new(), said: String::new(), shown: none.clone(), before: none, all: false }
    }

    /// Puts the names and buttons where the pill has them now.
    pub(super) fn follow(&mut self, pill: &Pill, scale: f64) {
        let label = describe(pill);
        if self.label != label {
            self.label = label;
            write(self.name, &self.label);
        }
        let engine = pill.engine();
        for (((button, window), shown), before) in self.buttons.iter().zip(&mut self.shown).zip(&mut self.before) {
            let at = engine.enabled[*button as usize].then(|| button_box(engine, *button).map(|side| (side * scale).round() as i32));
            // On the way to its place it is only moved once it is there. The voice bars go on
            // moving, so frames alone say nothing about that.
            let on_its_way = std::mem::replace(before, at) != at && engine.wants_frame();
            if at.is_some() == shown.is_some() && (at == *shown || on_its_way) {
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
            // Read out right away.
            let read_out = || unsafe {
                UiaRaiseNotificationEvent(
                    &IRawElementProviderSimple::from(News(news)),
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
