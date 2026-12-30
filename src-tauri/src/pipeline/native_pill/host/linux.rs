//! The pill's window on Linux. GTK shows it, tells it about the pointer and says when to draw.
use super::{frame, pointer, read_inbox, send, timer_fired, with_canvas, Message, Pointer, HEIGHT, WIDTH};
use crate::pipeline::native_pill::pill::Pill;
use crate::pipeline::native_pill::raster::{Area, Canvas};
use gtk::cairo::{Context, Format, ImageSurface, Operator};
use gtk::gdk::EventMask;
use gtk::glib;
use gtk::prelude::*;
use std::time::Duration;

#[path = "linux_speech.rs"]
mod speech;

use speech::Speech;

/// Has `read_inbox` called on the pill's thread.
pub(super) fn wake() {
    // Before GTK draws, so a frame never shows an older state than it could.
    glib::idle_add_full(glib::Priority::DEFAULT, || {
        read_inbox();
        glib::ControlFlow::Break
    });
}

/// WebKitGTK turned the same switch into `prefers-reduced-motion`.
pub(super) fn is_reduced() -> bool {
    gtk::Settings::default().is_some_and(|settings| !settings.is_gtk_enable_animations())
}

#[derive(Clone)]
pub(super) struct Shell(gtk::Window);

impl Shell {
    pub(super) fn show(&self) {
        self.0.show_all();
    }

    pub(super) fn hide(&self) {
        self.0.hide();
    }

    pub(super) fn place(&self, [x, y]: [i32; 2]) {
        self.0.move_(x, y);
    }

    pub(super) fn set_input_region(&self, rect: Option<[i32; 4]>) {
        crate::system::linux_webview::set_input_region(&self.0, rect);
    }
}

pub(super) struct Surface {
    window: gtk::Window,
    area: gtk::DrawingArea,
    speaks: Speech,
    timer: Option<glib::SourceId>,
}

impl Surface {
    pub(super) fn open() -> Result<Self, String> {
        let window = gtk::Window::new(gtk::WindowType::Toplevel);
        window.set_title("Verenu Dictation Pill");
        window.set_default_size(WIDTH, HEIGHT);
        window.set_decorated(false);
        window.set_app_paintable(true);
        window.set_keep_above(true);
        window.set_skip_taskbar_hint(true);
        window.set_skip_pager_hint(true);
        window.set_accept_focus(false);
        if let Some(visual) = gtk::prelude::GtkWindowExt::screen(&window).and_then(|screen| screen.rgba_visual()) {
            window.set_visual(Some(&visual));
        }
        crate::system::linux_webview::never_take_the_keyboard(&window);
        // Closing it from outside would leave Verenu without a pill.
        window.connect_delete_event(|_, _| glib::Propagation::Stop);

        let area = gtk::DrawingArea::new();
        area.set_size_request(WIDTH, HEIGHT);
        window.add_events(
            EventMask::POINTER_MOTION_MASK
                | EventMask::BUTTON_PRESS_MASK
                | EventMask::BUTTON_RELEASE_MASK
                | EventMask::ENTER_NOTIFY_MASK
                | EventMask::LEAVE_NOTIFY_MASK,
        );
        area.connect_draw(|_, context| {
            with_canvas(|canvas| draw(context, canvas));
            glib::Propagation::Stop
        });
        window.connect_enter_notify_event(|_, event| {
            pointer(Pointer::Entered(event.position().into()));
            glib::Propagation::Proceed
        });
        window.connect_motion_notify_event(|_, event| {
            pointer(Pointer::Moved(event.position().into()));
            glib::Propagation::Proceed
        });
        window.connect_leave_notify_event(|_, _| {
            pointer(Pointer::Left);
            glib::Propagation::Proceed
        });
        window.connect_button_press_event(|_, event| {
            if event.button() == 1 && event.event_type() == gtk::gdk::EventType::ButtonPress {
                pointer(Pointer::Pressed(event.position().into()));
            }
            glib::Propagation::Stop
        });
        window.connect_button_release_event(|_, event| {
            if event.button() == 1 {
                pointer(Pointer::Released(event.position().into()));
            }
            glib::Propagation::Stop
        });
        window.connect_scale_factor_notify(|_| send(Message::Scale));
        if let Some(settings) = gtk::Settings::default() {
            settings.connect_gtk_enable_animations_notify(|_| send(Message::Motion));
        }
        let speaks = Speech::new(&window, &area, |button| send(Message::Press(button)));
        Ok(Self { window, area, speaks, timer: None })
    }

    pub(super) fn close(mut self) {
        self.set_timer(None);
        // The handlers find no pill any more.
        unsafe { self.window.destroy() };
    }

    pub(super) fn shell(&self) -> Shell {
        Shell(self.window.clone())
    }

    /// How many pixels one unit of the canvas has.
    pub(super) fn scale(&self) -> f64 {
        f64::from(self.window.scale_factor().max(1))
    }

    /// Calls `timer_fired` after this long, instead of whenever it was asked to before.
    pub(super) fn set_timer(&mut self, wait: Option<Duration>) {
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
        self.timer = wait.map(|wait| glib::timeout_add_local_once(wait, || {
            // It is gone by now, and GLib complains when it is removed again.
            super::HOST.with(|host| host.try_borrow_mut().ok().and_then(|mut host| host.as_mut()?.surface.timer.take()));
            timer_fired();
        }));
    }

    /// Calls `frame` once for every screen refresh for as long as it says so, and never
    /// while the window is hidden.
    pub(super) fn start_ticking(&mut self) {
        self.area.add_tick_callback(|_, _| if frame() { glib::ControlFlow::Continue } else { glib::ControlFlow::Break });
    }

    /// Shows this part of the canvas, given in pixels.
    pub(super) fn present(&mut self, _canvas: &Canvas, Area { left, top, right, bottom }: Area) {
        let scale = self.window.scale_factor().max(1);
        let (x, y) = (left.div_euclid(scale), top.div_euclid(scale));
        self.area.queue_draw_area(x, y, (right + scale - 1).div_euclid(scale) - x, (bottom + scale - 1).div_euclid(scale) - y);
    }

    pub(super) fn follow(&mut self, pill: &Pill) {
        self.speaks.follow(pill);
    }

    pub(super) fn say(&mut self, text: &str) {
        self.speaks.say(text);
    }
}

fn draw(context: &Context, canvas: Option<&Canvas>) {
    context.set_operator(Operator::Source);
    let Some(canvas) = canvas else {
        context.set_source_rgba(0.0, 0.0, 0.0, 0.0);
        context.paint().ok();
        return;
    };
    let (width, height) = (canvas.width as i32, canvas.height as i32);
    // Cairo only reads the pixels, and it is done with them before this returns.
    let surface = unsafe {
        ImageSurface::create_for_data_unsafe(canvas.pixels.as_ptr().cast_mut(), Format::ARgb32, width, height, width * 4)
    };
    let Ok(surface) = surface else { return };
    let scale = f64::from(width) / f64::from(WIDTH);
    surface.set_device_scale(scale, scale);
    if context.set_source_surface(&surface, 0.0, 0.0).is_ok() {
        context.paint().ok();
    }
    context.set_source_rgba(0.0, 0.0, 0.0, 0.0);
    surface.finish();
}
