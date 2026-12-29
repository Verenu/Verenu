use tauri::{Emitter, Manager};
use webkit2gtk::{SettingsExt, WebContextExt, WebViewExt};

#[derive(Default)]
struct RendererRecovery {
    generation: u64,
    scheduled: Option<u64>,
    destroyed: bool,
    last_reload: Option<std::time::Instant>,
    attempts: u32,
}

impl RendererRecovery {
    fn schedule(&mut self, now: std::time::Instant) -> Option<(u64, std::time::Duration)> {
        if self.destroyed || self.scheduled.is_some() {
            return None;
        }
        if self
            .last_reload
            .is_some_and(|last| now.duration_since(last) >= std::time::Duration::from_secs(60))
        {
            self.attempts = 0;
        }
        self.generation = self.generation.wrapping_add(1);
        self.scheduled = Some(self.generation);
        let delay = if self.attempts == 0 {
            std::time::Duration::from_millis(250)
        } else {
            std::time::Duration::from_secs(1 << self.attempts.min(5))
        };
        Some((self.generation, delay))
    }

    fn cancel(&mut self) {
        self.scheduled = None;
    }

    fn destroy(&mut self) {
        self.destroyed = true;
        self.cancel();
    }

    fn take_scheduled(&mut self, generation: u64, now: std::time::Instant) -> bool {
        if self.destroyed || self.scheduled != Some(generation) {
            return false;
        }
        self.scheduled = None;
        self.last_reload = Some(now);
        self.attempts = self.attempts.saturating_add(1);
        true
    }
}

/// Resident memory, in MiB, at which a renderer drops its rebuildable caches.
///
/// WebKit compares this with the whole resident set, shared libraries included.
/// A fresh renderer holding both windows measures about 270 to 310 MiB, of which
/// about 100 MiB is private. The threshold has to stay above that, or an open
/// window releases caches at every check and spends CPU rebuilding them.
const RENDERER_RELEASE_MIB: u32 = 350;

/// Seconds between checks. WebKit defaults to 30. At this interval, a machine
/// whose renderer always exceeds the threshold showed no clear added idle CPU.
const RENDERER_CHECK_SECONDS: f64 = 120.0;

/// WebKit derives its thresholds from a limit. Verenu sets no kill threshold,
/// so the limit itself never ends a renderer.
fn memory_pressure_settings() -> webkit2gtk::MemoryPressureSettings {
    let mut settings = webkit2gtk::MemoryPressureSettings::new();
    settings.set_memory_limit(RENDERER_RELEASE_MIB * 2);
    // Only the strict level drops the caches that grow with each pill frame.
    settings.set_conservative_threshold(0.49);
    settings.set_strict_threshold(0.5);
    settings.set_poll_interval(RENDERER_CHECK_SECONDS);
    settings
}

type SetProperty = unsafe extern "C" fn(
    *mut gtk::glib::gobject_ffi::GObject,
    u32,
    *mut gtk::glib::gobject_ffi::GValue,
    *mut gtk::glib::gobject_ffi::GParamSpec,
);
static WEB_CONTEXT_SET_PROPERTY: std::sync::OnceLock<SetProperty> = std::sync::OnceLock::new();

unsafe extern "C" fn set_web_context_property(
    object: *mut gtk::glib::gobject_ffi::GObject,
    id: u32,
    value: *mut gtk::glib::gobject_ffi::GValue,
    spec: *mut gtk::glib::gobject_ffi::GParamSpec,
) {
    use gtk::glib::{gobject_ffi, translate::ToGlibPtrMut, value::ToValue};

    let Some(original) = WEB_CONTEXT_SET_PROPERTY.get() else {
        return;
    };
    let unset = std::ffi::CStr::from_ptr((*spec).name) == c"memory-pressure-settings"
        && gobject_ffi::g_value_get_boxed(value).is_null();
    if unset {
        let mut settings = memory_pressure_settings().to_value();
        original(object, id, settings.to_glib_none_mut().0, spec);
    } else {
        original(object, id, value, spec);
    }
}

/// Gives every WebKit context a memory release threshold.
///
/// WebKit accepts these settings only while a context is constructed, and wry
/// constructs it without a way to pass them. Filling in the unset construct
/// property avoids carrying a fork of wry. Call once, before the first window.
pub fn install_memory_release_policy() {
    use gtk::glib::{gobject_ffi, translate::IntoGlib, StaticType};

    // The class reference is kept for the life of the process.
    unsafe {
        let class = gobject_ffi::g_type_class_ref(webkit2gtk::WebContext::static_type().into_glib())
            as *mut gobject_ffi::GObjectClass;
        let Some(original) = (!class.is_null()).then(|| (*class).set_property).flatten() else {
            return;
        };
        if WEB_CONTEXT_SET_PROPERTY.set(original).is_ok() {
            (*class).set_property = Some(set_web_context_property);
        }
    }
}

pub(super) fn configure(webview: &webkit2gtk::WebView) {
    if let Some(context) = webview.context() {
        context.set_cache_model(webkit2gtk::CacheModel::DocumentViewer);
    }
    if let Some(settings) = webview.settings() {
        // wry explicitly enables this during construction, so override it
        // after construction even though DocumentViewer also limits caches.
        settings.set_enable_page_cache(false);
    }
}

pub fn configure_window(window: &tauri::WebviewWindow) {
    let label = window.label().to_owned();
    let app = window.app_handle().clone();
    if let Err(error) = window.with_webview(move |platform| {
        use gtk::prelude::WidgetExt;

        let webview = platform.inner();
        configure(&webview);
        let recovery = std::rc::Rc::new(std::cell::RefCell::new(RendererRecovery::default()));
        let on_load = recovery.clone();
        webview.connect_load_changed(move |_, event| {
            if event == webkit2gtk::LoadEvent::Started {
                on_load.borrow_mut().cancel();
            }
        });
        let on_destroy = recovery.clone();
        webview.connect_destroy(move |_| on_destroy.borrow_mut().destroy());
        webview.connect_web_process_terminated(move |_, reason| {
            // Verenu ended it itself.
            if reason == webkit2gtk::WebProcessTerminationReason::TerminatedByApi {
                return;
            }
            log::warn!("Linux webview {label} renderer terminated ({reason:?})");
            let now = std::time::Instant::now();
            let Some((generation, delay)) = recovery.borrow_mut().schedule(now) else {
                return;
            };
            let app = app.clone();
            let label = label.clone();
            let recovery = recovery.clone();
            gtk::glib::timeout_add_local_once(delay, move || {
                if !recovery
                    .borrow_mut()
                    .take_scheduled(generation, std::time::Instant::now())
                {
                    return;
                }
                if let Some(window) = app.get_webview_window(&label) {
                    log::info!("Reloading Linux webview {label} after renderer termination");
                    if let Err(error) = window.reload() {
                        log::error!("could not reload Linux webview {label}: {error}");
                    }
                }
            });
        });
    }) {
        log::warn!("could not configure Linux webview memory policy: {error}");
    }
}

/// Ends the page's renderer. Call it right before the window is destroyed.
///
/// Wry's message handler holds the web view, and the web view holds the handler. So
/// destroying the window alone frees neither, and the renderer would run on for good.
///
/// Must run on the GTK main thread.
pub fn end_page(window: &tauri::WebviewWindow) {
    use gtk::glib::prelude::Cast;
    use webkit2gtk::UserContentManagerExt;

    if let Err(error) = window.with_webview(|platform| {
        let webview = platform.inner();
        webview.terminate_web_process();
        if let Some(manager) = webview.user_content_manager() {
            manager.unregister_script_message_handler("ipc");
            disconnect_all(manager.upcast_ref(), c"script-message-received");
        }
    }) {
        log::warn!("could not end the page's renderer: {error}");
    }
}

/// Drops every handler of a signal, and what those handlers hold.
fn disconnect_all(object: &gtk::glib::Object, signal: &std::ffi::CStr) {
    use gtk::glib::{gobject_ffi, prelude::ObjectExt, translate::{IntoGlib, ToGlibPtr}};

    unsafe {
        let signal = gobject_ffi::g_signal_lookup(signal.as_ptr(), object.type_().into_glib());
        if signal != 0 {
            let (any_closure, any) = (std::ptr::null_mut(), std::ptr::null_mut());
            gobject_ffi::g_signal_handlers_disconnect_matched(object.to_glib_none().0, gobject_ffi::G_SIGNAL_MATCH_ID, signal, 0, any_closure, any, any);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        install_memory_release_policy, set_web_context_property, RendererRecovery,
        WEB_CONTEXT_SET_PROPERTY,
    };
    use std::time::{Duration, Instant};

    #[test]
    fn release_policy_wraps_the_web_context_setter_once() {
        use gtk::glib::{gobject_ffi, translate::IntoGlib, StaticType};

        install_memory_release_policy();
        install_memory_release_policy();
        let installed = unsafe {
            let class =
                gobject_ffi::g_type_class_ref(webkit2gtk::WebContext::static_type().into_glib())
                    as *mut gobject_ffi::GObjectClass;
            (*class).set_property.unwrap() as usize
        };
        assert_eq!(installed, set_web_context_property as *const () as usize);
        assert_ne!(*WEB_CONTEXT_SET_PROPERTY.get().unwrap() as usize, installed);
    }

    #[test]
    fn a_signal_without_handlers_holds_nothing_any_more() {
        use gtk::{gio, glib::prelude::Cast};

        // The content manager itself needs a display.
        let action = gio::SimpleAction::new("test", None);
        let held = std::rc::Rc::new(());
        let handler = held.clone();
        action.connect_activate(move |_, _| {
            let _ = &handler;
        });
        assert_eq!(std::rc::Rc::strong_count(&held), 2);
        super::disconnect_all(action.upcast_ref(), c"no-such-signal");
        assert_eq!(std::rc::Rc::strong_count(&held), 2);
        super::disconnect_all(action.upcast_ref(), c"activate");
        assert_eq!(std::rc::Rc::strong_count(&held), 1);
    }

    #[test]
    fn recovery_cancels_stale_timers_and_keeps_backoff_per_view() {
        let mut pill = RendererRecovery::default();
        let mut main = RendererRecovery::default();
        let now = Instant::now();
        let (first, delay) = pill.schedule(now).unwrap();
        assert_eq!(delay, Duration::from_millis(250));
        assert!(pill.schedule(now).is_none());
        assert!(pill.take_scheduled(first, now));
        // The load started by automatic recovery must not reset its backoff.
        pill.cancel();
        let (stale, delay) = pill.schedule(now).unwrap();
        assert_eq!(delay, Duration::from_secs(2));
        // A manual navigation invalidates the queued automatic reload.
        pill.cancel();
        let (current, _) = pill.schedule(now).unwrap();
        assert!(!pill.take_scheduled(stale, now));
        assert!(pill.take_scheduled(current, now));

        let (main_timer, delay) = main.schedule(now).unwrap();
        assert_eq!(delay, Duration::from_millis(250));
        main.destroy();
        assert!(!main.take_scheduled(main_timer, now));
        assert!(main.schedule(now).is_none());
        assert_eq!(
            pill.schedule(now + Duration::from_secs(60)).unwrap().1,
            Duration::from_millis(250)
        );
    }
}

/// Restricts which part of a window receives pointer input, in the window's
/// logical (CSS px) coordinates. `None` makes the whole window click-through.
///
/// Tao's `set_ignore_cursor_events` can only toggle "all or nothing", and
/// refuses (by unwrapping) on a window GTK has not realized yet. The Linux
/// pill needs a real input region that excludes the transparent margin.
/// Returns `false` when the surface is not realized
/// yet; the caller re-applies after the window is shown.
///
/// Must run on the GTK main thread.
pub fn set_input_region(gtk_window: &impl gtk::glib::prelude::IsA<gtk::Widget>, rect: Option<[i32; 4]>) -> bool {
    use gtk::cairo::{RectangleInt, Region};
    use gtk::prelude::WidgetExt;

    let Some(surface) = gtk_window.window() else {
        return false;
    };
    let region = match rect.filter(|[_, _, w, h]| *w > 0 && *h > 0) {
        Some([x, y, width, height]) => {
            Region::create_rectangle(&RectangleInt::new(x, y, width, height))
        }
        None => Region::create(),
    };
    gtk_window.input_shape_combine_region(Some(&region));
    surface.input_shape_combine_region(&region, 0, 0);
    true
}

/// Prepares the pill's window: reports when the pointer leaves it, and tells an
/// X11 window manager that it is a notification that never takes the keyboard.
///
/// Must run on the GTK main thread, before the window is first shown.
pub fn configure_overlay(window: &tauri::WebviewWindow) {
    use gtk::prelude::WidgetExt;

    // WebKitGTK repeats the last pointer position when the pointer leaves
    // instead of telling the page, so the page would believe it is still there.
    let app = window.app_handle().clone();
    if let Err(error) = window.with_webview(move |platform| {
        platform.inner().connect_leave_notify_event(move |_, _| {
            app.emit_to("pill", "pill-pointer-left", ()).ok();
            gtk::glib::Propagation::Proceed
        });
    }) {
        log::warn!("Could not follow the pointer over the pill: {error}");
    }
    if let Ok(gtk_window) = window.gtk_window() {
        never_take_the_keyboard(&gtk_window);
    }
}

/// Wayland compositors get this from their window rules.
pub fn never_take_the_keyboard(gtk_window: &impl gtk::glib::prelude::IsA<gtk::Window>) {
    use gtk::prelude::GtkWindowExt;

    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        gtk_window.set_accept_focus(false);
        gtk_window.set_focus_on_map(false);
        gtk_window.set_type_hint(gtk::gdk::WindowTypeHint::Notification);
    }
}
