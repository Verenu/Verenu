//! The pill's window, whoever paints it: the system, or the web page that stays
//! as the fallback. `build.rs` says which systems have a native one.
#[cfg(native_pill)]
use super::native_pill;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewWindow};

/// Found again for every call and dropped after it, so its size does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Clone)]
pub(crate) enum PillWindow {
    Page(WebviewWindow),
    #[cfg(native_pill)]
    Native(native_pill::Window),
}

/// Passes a call on to the page's window, or does the same for the native one.
macro_rules! either {
    ($self:ident, $page:ident => $web:expr, $native:ident => $own:expr) => {
        match $self {
            Self::Page($page) => $web,
            #[cfg(native_pill)]
            Self::Native($native) => $own,
        }
    };
}

impl PillWindow {
    pub(crate) fn find(app: &AppHandle) -> Option<Self> {
        #[cfg(native_pill)]
        if let Some(window) = native_pill::Window::find(app) {
            return Some(Self::Native(window));
        }
        app.get_webview_window("pill").map(Self::Page)
    }

    #[cfg(not(target_os = "linux"))]
    pub(super) fn page(&self) -> Option<&WebviewWindow> {
        match self {
            Self::Page(page) => Some(page),
            #[cfg(native_pill)]
            Self::Native(_) => None,
        }
    }

    /// The events of `src/PillApp.svelte`, for a pill that is a page.
    pub(super) fn tell_page(&self, event: &str, payload: impl Serialize + Clone) {
        either!(self, page => { page.emit_to("pill", event, payload).ok(); }, _native => { let _ = (event, payload); });
    }

    pub(super) fn hover(&self, on: bool) {
        either!(self, page => { page.emit_to("pill", "pill-hover", on).ok(); }, native => native.hover(on));
    }

    #[cfg(target_os = "linux")]
    pub(super) fn show(&self) {
        either!(self, page => { page.show().ok(); }, native => native.show());
    }

    #[cfg(target_os = "linux")]
    pub(super) fn hide(&self) {
        either!(self, page => { page.hide().ok(); }, native => native.hide());
    }

    /// Which part of the window takes the pointer. `rect` runs on the main thread.
    #[cfg(target_os = "linux")]
    pub(super) fn set_input_region(&self, rect: impl FnOnce() -> Option<[i32; 4]> + Send + 'static) {
        either!(self, page => {
            let target = page.clone();
            page.run_on_main_thread(move || {
                if let Ok(window) = target.gtk_window() {
                    crate::system::linux_webview::set_input_region(&window, rect());
                }
            })
            .ok();
        }, native => native.set_input_region(rect));
    }

    pub(super) fn app(&self) -> &AppHandle {
        either!(self, page => page.app_handle(), native => native.app())
    }

    pub(super) fn scale_factor(&self) -> tauri::Result<f64> {
        either!(self, page => page.scale_factor(), native => Ok(native.scale_factor()))
    }

    pub(super) fn outer_position(&self) -> tauri::Result<PhysicalPosition<i32>> {
        either!(self, page => page.outer_position(), native => Ok(native.position()))
    }

    pub(super) fn inner_size(&self) -> tauri::Result<PhysicalSize<u32>> {
        either!(self, page => page.inner_size(), native => Ok(native.size()))
    }

    pub(super) fn set_position(&self, position: impl Into<tauri::Position>) {
        either!(self, page => { page.set_position(position).ok(); }, native => native.set_position(position.into()));
    }

    /// The native window never has another size than the canvas.
    #[cfg(not(target_os = "windows"))]
    pub(super) fn set_size(&self, size: impl Into<tauri::Size>) {
        either!(self, page => { page.set_size(size).ok(); }, _native => { let _ = size; });
    }
}

#[cfg(not(target_os = "android"))]
pub(super) fn hear(app: &AppHandle, update: super::session::VoiceUpdate) {
    match PillWindow::find(app) {
        #[cfg(native_pill)]
        Some(PillWindow::Native(pill)) => pill.hear(update.levels.to_vec(), update.voice, update.raw),
        Some(page) => page.tell_page("audio-envelope", update),
        None => {}
    }
}

#[cfg(not(target_os = "android"))]
pub(super) fn speech_detected(app: &AppHandle) {
    match PillWindow::find(app) {
        #[cfg(native_pill)]
        Some(PillWindow::Native(pill)) => pill.speech_detected(),
        Some(page) => page.tell_page("pill-speech-detected", ()),
        None => {}
    }
}
