//! The native pill's window on Linux. GTK shows it, tells it about the pointer and
//! says when to draw. Everything that belongs to the pill lives on GTK's thread, and
//! the rest of Verenu reaches it through one queue, so nothing arrives out of order.
use super::controller::{Command, Update};
use super::engine::Rest;
use super::layout::Button;
use super::pill::{Effect, Memory, Pill};
use super::raster::{Area, Canvas};
use super::scene::{Scene, Touch};
use super::text::{Style, Writer};
use super::theme::{Choice, Look, Palette};
use crate::data::store;
use crate::pipeline::pill_position::{PILL_CANVAS_HEIGHT, PILL_CANVAS_WIDTH};
use gtk::cairo::{Format, ImageSurface, Operator};
use gtk::gdk::EventMask;
use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Listener, Manager, PhysicalPosition, PhysicalSize};

const WIDTH: i32 = PILL_CANVAS_WIDTH as i32;
const HEIGHT: i32 = PILL_CANVAS_HEIGHT as i32;
/// A pressed button keeps its place for the length of a double click.
const DOUBLE_CLICK_MS: f64 = 400.0;
const EXPLAINED: u32 = 10;

static OPEN: AtomicBool = AtomicBool::new(false);
static INBOX: Mutex<Vec<Message>> = Mutex::new(Vec::new());
/// Device pixels per canvas unit, and where the window is in those, for other threads.
static SCALE: AtomicU64 = AtomicU64::new(1);
static PLACE: Mutex<(i32, i32)> = Mutex::new((0, 0));

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

type Region = Box<dyn FnOnce() -> Option<[i32; 4]> + Send>;

enum Message {
    Open(AppHandle),
    Close,
    Update(Box<Update>),
    Voice { levels: Vec<f32>, voice: Option<bool>, raw: f32 },
    Speech,
    Hover(bool),
    CaptureCleared,
    Finished { command: Command, worked: bool },
    Press(Button),
    Show,
    Hide,
    Region(Region),
    Place([i32; 2]),
    Choose(Change),
    Scale,
    Motion,
}

/// What Settings said about colors.
enum Change {
    Mode(String),
    Accent(Option<String>),
    Custom(serde_json::Value),
    Everything,
}

/// The pill's own clock, in milliseconds.
pub(in crate::pipeline) fn now() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64() * 1000.0
}

/// The page is the fallback until the native pill has proven itself.
pub(in crate::pipeline) fn is_replaced_by_page(app: &AppHandle) -> bool {
    std::env::var_os("VERENU_WEB_PILL").is_some_and(|value| value == "1")
        || store::settings_snapshot(app)
            .ok()
            .and_then(|settings| settings.get(store::WEB_PILL)?.as_bool())
            .unwrap_or(false)
}

/// The desktop or Omarchy switched to other colors.
pub(crate) fn theme_changed() {
    if OPEN.load(Ordering::SeqCst) {
        send(Message::Choose(Change::Everything));
    }
}

fn send(message: Message) {
    let mut inbox = INBOX.lock().unwrap_or_else(|error| error.into_inner());
    inbox.push(message);
    if inbox.len() == 1 {
        // Before GTK draws, so a frame never shows an older state than it could.
        glib::idle_add_full(glib::Priority::DEFAULT, || {
            read_inbox();
            glib::ControlFlow::Break
        });
    }
}

fn read_inbox() {
    let messages = std::mem::take(&mut *INBOX.lock().unwrap_or_else(|error| error.into_inner()));
    for message in messages {
        match message {
            Message::Open(app) => open(app),
            Message::Close => {
                // Dropped outside of the borrow: closing a window calls its handlers.
                let host = HOST.with(|host| host.borrow_mut().take());
                if let Some(host) = host {
                    host.close();
                }
            }
            Message::Region(rect) => {
                let rect = rect();
                if let Some(window) = window() {
                    crate::system::linux_webview::set_input_region(&window, rect);
                }
            }
            Message::Show => {
                if let Some(window) = window() {
                    window.show_all();
                }
            }
            Message::Hide => {
                if let Some(window) = window() {
                    window.hide();
                }
                with_host(Host::rest_unseen);
            }
            Message::Place([x, y]) => {
                if let Some(window) = window() {
                    window.move_(x, y);
                }
            }
            message => with_host(|host| host.receive(message)),
        }
    }
}

fn window() -> Option<gtk::Window> {
    HOST.with(|host| Some(host.borrow().as_ref()?.window.clone()))
}

/// Does something with the pill, and then everything the pill asks for in return.
fn with_host(change: impl FnOnce(&mut Host)) {
    let effects = HOST.with(|host| {
        // GTK can call a handler from inside one of its own functions.
        let Ok(mut host) = host.try_borrow_mut() else { return Vec::new() };
        let Some(host) = host.as_mut() else { return Vec::new() };
        change(host);
        host.settle();
        std::mem::take(&mut host.wishes)
    });
    effects.into_iter().for_each(|wish| wish());
}

#[derive(Clone)]
pub(crate) struct Window {
    app: AppHandle,
}

impl Window {
    pub(in crate::pipeline) fn find(app: &AppHandle) -> Option<Self> {
        OPEN.load(Ordering::SeqCst).then(|| Self { app: app.clone() })
    }

    pub(in crate::pipeline) fn open(app: &AppHandle) {
        if !OPEN.swap(true, Ordering::SeqCst) {
            follow(app);
            send(Message::Open(app.clone()));
        }
    }

    pub(in crate::pipeline) fn close(&self) {
        OPEN.store(false, Ordering::SeqCst);
        send(Message::Close);
    }

    pub(in crate::pipeline) fn app(&self) -> &AppHandle {
        &self.app
    }

    pub(in crate::pipeline) fn update(&self, update: Update) {
        send(Message::Update(Box::new(update)));
    }

    pub(in crate::pipeline) fn hear(&self, levels: Vec<f32>, voice: Option<bool>, raw: f32) {
        send(Message::Voice { levels, voice, raw });
    }

    pub(in crate::pipeline) fn speech_detected(&self) {
        send(Message::Speech);
    }

    pub(in crate::pipeline) fn hover(&self, on: bool) {
        send(Message::Hover(on));
    }

    pub(in crate::pipeline) fn show(&self) {
        send(Message::Show);
    }

    pub(in crate::pipeline) fn hide(&self) {
        send(Message::Hide);
    }

    pub(in crate::pipeline) fn set_input_region(&self, rect: impl FnOnce() -> Option<[i32; 4]> + Send + 'static) {
        send(Message::Region(Box::new(rect)));
    }

    pub(in crate::pipeline) fn scale_factor(&self) -> f64 {
        SCALE.load(Ordering::Relaxed) as f64
    }

    pub(in crate::pipeline) fn position(&self) -> PhysicalPosition<i32> {
        let (x, y) = *PLACE.lock().unwrap_or_else(|error| error.into_inner());
        let scale = SCALE.load(Ordering::Relaxed) as i32;
        PhysicalPosition::new(x * scale, y * scale)
    }

    pub(in crate::pipeline) fn size(&self) -> PhysicalSize<u32> {
        let scale = SCALE.load(Ordering::Relaxed) as u32;
        PhysicalSize::new(WIDTH as u32 * scale, HEIGHT as u32 * scale)
    }

    pub(in crate::pipeline) fn set_position(&self, position: tauri::Position) {
        let to = position.to_logical::<f64>(self.scale_factor());
        let to = [to.x.round() as i32, to.y.round() as i32];
        *PLACE.lock().unwrap_or_else(|error| error.into_inner()) = (to[0], to[1]);
        send(Message::Place(to));
    }
}

/// Listens to the same events as the page. Once, however often the window is opened.
fn follow(app: &AppHandle) {
    static FOLLOWS: AtomicBool = AtomicBool::new(false);
    if FOLLOWS.swap(true, Ordering::SeqCst) {
        return;
    }
    let tell = |change: Message| {
        if OPEN.load(Ordering::SeqCst) {
            send(change);
        }
    };
    app.listen_any("verenu:cancelled-capture-cleared", move |_| tell(Message::CaptureCleared));
    app.listen_any("verenu:appearance-mode-changed", move |event| {
        if let Ok(mode) = serde_json::from_str(event.payload()) {
            tell(Message::Choose(Change::Mode(mode)));
        }
    });
    app.listen_any("verenu:accent-color-changed", move |event| {
        tell(Message::Choose(Change::Accent(serde_json::from_str(event.payload()).unwrap_or_default())));
    });
    app.listen_any("verenu:custom-theme-changed", move |event| {
        tell(Message::Choose(Change::Custom(serde_json::from_str(event.payload()).unwrap_or_default())));
    });
    app.listen_any(crate::system::omarchy_theme::THEME_CHANGED_EVENT, move |_| tell(Message::Choose(Change::Everything)));
    app.listen_any("verenu:agent-settings-changed", move |_| tell(Message::Choose(Change::Everything)));
}

fn choice(app: &AppHandle) -> Choice {
    let settings = store::settings_snapshot(app).ok();
    let read = |key: &str| settings.as_ref().and_then(|settings| settings.get(key));
    let text = |key: &str| read(key).and_then(|value| value.as_str().map(str::to_string));
    Choice {
        mode: text(store::APPEARANCE_MODE).unwrap_or_else(|| "system".into()),
        accent: text(store::ACCENT_COLOR),
        custom: read(store::CUSTOM_THEME).filter(|theme| theme.is_object()).cloned(),
        omarchy: crate::system::omarchy_theme::current().map(Palette::omarchy),
        system_dark: crate::app_tray::system_is_dark(),
    }
}

/// What the pill remembers, in a file of its own: it is not a setting.
fn memory_file() -> std::path::PathBuf {
    crate::app_data_dir().join("pill.json")
}

fn recall(app: &AppHandle) -> Memory {
    if let Some(memory) = std::fs::read_to_string(memory_file()).ok().and_then(|text| serde_json::from_str(&text).ok()) {
        return memory;
    }
    // The page counted on its own. Whoever has dictated this often knows the marks.
    let known = app
        .try_state::<crate::DbHandle>()
        .is_some_and(|db| crate::data::db::has_dictations(&db, EXPLAINED).unwrap_or(false));
    Memory { runs: if known { EXPLAINED + 1 } else { 0 }, ..Memory::default() }
}

fn remember(memory: &Memory) {
    let Ok(text) = serde_json::to_string(memory) else { return };
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) = std::fs::write(memory_file(), text) {
            log::warn!("Could not save what the pill remembers: {error}");
        }
    });
}

/// Tells the rest of Verenu where the capsule is and whether it takes clicks.
/// The same rules as `src/lib/pill/clickArea.ts`.
#[derive(Default)]
struct Reach {
    latest: Option<([f64; 4], bool)>,
    /// The pill may shrink away from the pointer, so its old place still catches the second click.
    pressed: Option<([f64; 4], f64)>,
    sent: Option<([f64; 4], bool, String)>,
}

impl Reach {
    fn wanted(&self) -> Option<([f64; 4], bool)> {
        let (rect, interactive) = self.latest?;
        Some(match self.pressed {
            Some((pressed, _)) if rect[2] > 0.0 => (around(pressed, rect), true),
            _ => (rect, interactive),
        })
    }

    /// What has to be reported now, if that is news.
    fn news(&mut self, state: &str) -> Option<([f64; 4], bool, String)> {
        let (rect, interactive) = self.wanted()?;
        let news = (rect, interactive, state.to_string());
        if self.sent.as_ref() == Some(&news) {
            return None;
        }
        self.sent = Some(news.clone());
        Some(news)
    }

    fn press(&mut self, now: f64) {
        if let Some((rect, _)) = self.latest.filter(|(rect, _)| rect[2] > 0.0) {
            self.pressed = Some((rect, now + DOUBLE_CLICK_MS));
        }
    }
}

fn around(a: [f64; 4], b: [f64; 4]) -> [f64; 4] {
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    [x, y, (a[0] + a[2]).max(b[0] + b[2]) - x, (a[1] + a[3]).max(b[1] + b[3]) - y]
}

type Wish = Box<dyn FnOnce()>;

struct Host {
    app: AppHandle,
    window: gtk::Window,
    area: gtk::DrawingArea,
    speaks: super::speech::Speech,
    pill: Pill,
    writer: Rc<RefCell<Writer>>,
    /// Only while the pill is on screen.
    canvas: Option<Canvas>,
    choice: Choice,
    look: Look,
    touch: Touch,
    pointer: Option<[f64; 2]>,
    /// Someone points at the pill, so its buttons light up.
    near: bool,
    /// Verenu follows the pointer itself, and then it is the only judge.
    follows: bool,
    reach: Reach,
    ticking: bool,
    timer: Option<(f64, glib::SourceId)>,
    /// Something other than the engine changed what is on screen.
    stale: bool,
    /// Calls into the rest of Verenu, made once this is no longer borrowed.
    wishes: Vec<Wish>,
}

fn open(app: AppHandle) {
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
        HOST.with(|host| {
            if let Ok(host) = host.try_borrow() {
                if let Some(host) = host.as_ref() {
                    host.draw(context);
                }
            }
        });
        glib::Propagation::Stop
    });
    window.connect_enter_notify_event(|_, event| {
        with_host(|host| host.pointer = Some(event.position().into()));
        glib::Propagation::Proceed
    });
    window.connect_motion_notify_event(|_, event| {
        with_host(|host| host.moved(event.position().into()));
        glib::Propagation::Proceed
    });
    window.connect_leave_notify_event(|_, _| {
        with_host(Host::left);
        glib::Propagation::Proceed
    });
    window.connect_button_press_event(|_, event| {
        if event.button() == 1 && event.event_type() == gtk::gdk::EventType::ButtonPress {
            with_host(|host| host.pressed(event.position().into()));
        }
        glib::Propagation::Stop
    });
    window.connect_button_release_event(|_, event| {
        if event.button() == 1 {
            with_host(|host| host.released(event.position().into()));
        }
        glib::Propagation::Stop
    });
    window.connect_scale_factor_notify(|_| send(Message::Scale));
    if let Some(settings) = gtk::Settings::default() {
        settings.connect_gtk_enable_animations_notify(|_| send(Message::Motion));
    }

    let speaks = super::speech::Speech::new(&window, &area, |button| send(Message::Press(button)));
    let writer = Rc::new(RefCell::new(Writer::new(super::foreign::write)));
    let measure = writer.clone();
    let choice = choice(&app);
    let look = Look::of(&choice);
    let ruler = Box::new(move |text: &str| measure.borrow_mut().line(Style::Word, text).width);
    let host = Host {
        pill: Pill::new(recall(&app), look.tones(), ruler),
        app,
        window,
        area,
        speaks,
        writer,
        canvas: None,
        choice,
        look,
        touch: Touch::default(),
        pointer: None,
        near: false,
        follows: false,
        reach: Reach::default(),
        ticking: false,
        timer: None,
        stale: false,
        wishes: Vec::new(),
    };
    HOST.with(|slot| *slot.borrow_mut() = Some(host));
    with_host(|host| {
        host.rescale();
        host.pill.set_reduced(now(), is_reduced());
        host.pill.start(now());
    });
}

/// WebKitGTK turned the same switch into `prefers-reduced-motion`.
fn is_reduced() -> bool {
    gtk::Settings::default().is_some_and(|settings| !settings.is_gtk_enable_animations())
}

impl Host {
    fn close(self) {
        if let Some((_, timer)) = self.timer {
            timer.remove();
        }
        // The handlers find no pill any more.
        unsafe { self.window.destroy() };
    }

    fn receive(&mut self, message: Message) {
        let now = now();
        let pill = &mut self.pill;
        match message {
            Message::Update(update) => pill.receive(now, *update),
            Message::Voice { levels, voice, raw } => pill.hear(now, &levels, voice, raw),
            Message::Speech => pill.speech_detected(now),
            Message::Hover(on) => {
                self.follows = true;
                self.point(on);
            }
            Message::CaptureCleared => pill.capture_cleared(now),
            Message::Finished { command, worked } => pill.finished(now, &command, worked),
            Message::Press(button) => {
                if pill.engine().enabled[button as usize] {
                    self.push(button);
                }
            }
            Message::Choose(change) => self.choose(change),
            Message::Scale => self.rescale(),
            Message::Motion => pill.set_reduced(now, is_reduced()),
            _ => {}
        }
    }

    fn rescale(&mut self) {
        let scale = self.window.scale_factor().max(1);
        SCALE.store(scale as u64, Ordering::Relaxed);
        self.canvas = None;
        self.writer.borrow_mut().set_ratio(f64::from(scale));
        self.pill.set_ratio(now(), f64::from(scale));
        self.stale = true;
    }

    fn choose(&mut self, change: Change) {
        match change {
            Change::Mode(mode) => self.choice.mode = mode,
            Change::Accent(accent) => self.choice.accent = accent,
            Change::Custom(custom) => self.choice.custom = custom.is_object().then_some(custom),
            Change::Everything => self.choice = choice(&self.app),
        }
        let look = Look::of(&self.choice);
        if look != self.look {
            self.look = look;
            self.pill.set_tones(now(), look.tones());
            self.stale = true;
        }
    }

    /* ---------- pointer ---------- */

    fn point(&mut self, on: bool) {
        self.near = on;
        self.pill.point(now(), on);
    }

    fn moved(&mut self, at: [f64; 2]) {
        // A pill that appears under a resting pointer must not open by itself.
        let moved = self.pointer.is_some_and(|before| before != at);
        self.pointer = Some(at);
        if moved && !self.follows && !self.near {
            self.point(true);
        }
    }

    fn left(&mut self) {
        self.pointer = None;
        if !self.follows {
            self.point(false);
        }
    }

    fn pressed(&mut self, at: [f64; 2]) {
        self.pointer = Some(at);
        self.touch.point(now(), self.pill.engine(), Some(at));
        self.touch.press(now(), self.pill.engine());
    }

    fn released(&mut self, at: [f64; 2]) {
        self.pointer = Some(at);
        self.touch.point(now(), self.pill.engine(), Some(at));
        if let Some(button) = self.touch.release(now(), self.pill.engine()) {
            self.push(button);
        }
    }

    fn push(&mut self, button: Button) {
        self.reach.press(now());
        self.pill.press(now(), button);
    }

    /* ---------- what the pill asks for ---------- */

    fn settle(&mut self) {
        let now = now();
        for effect in self.pill.take_effects() {
            match effect {
                Effect::Rest(Rest { rect, interactive, text }) => {
                    self.reach.latest = Some((rect, interactive));
                    self.speaks.say(&text);
                }
                Effect::Command(command) => {
                    let app = self.app.clone();
                    self.wishes.push(Box::new(move || carry_out(app, command)));
                }
                Effect::Remember => remember(self.pill.memory()),
                Effect::Hidden => {}
            }
        }
        if self.reach.pressed.is_some_and(|(_, until)| until <= now) {
            self.reach.pressed = None;
        }
        if let Some((rect, interactive, state)) = self.reach.news(self.pill.backend_state()) {
            let app = self.app.clone();
            self.wishes.push(Box::new(move || {
                let [x, y, width, height] = rect;
                if width > 0.0 {
                    crate::pipeline::set_pill_hit_rect(&app, x, y, width, height);
                }
                crate::pipeline::set_pill_interactive(&app, interactive, Some(&state));
            }));
        }
        self.speaks.follow(&self.pill);
        let over = self.pointer.filter(|_| self.near);
        self.stale |= self.touch.point(now, self.pill.engine(), over);
        self.set_timer(now);
        self.keep_ticking(now);
    }

    fn set_timer(&mut self, now: f64) {
        let due = [self.pill.next_timer(), self.reach.pressed.map(|(_, until)| until)].into_iter().flatten().reduce(f64::min);
        if self.timer.as_ref().map(|(at, _)| *at) == due {
            return;
        }
        if let Some((_, timer)) = self.timer.take() {
            timer.remove();
        }
        if let Some(due) = due {
            let wait = Duration::from_millis((due - now).max(0.0).ceil() as u64);
            let timer = glib::timeout_add_local_once(wait, || {
                with_host(|host| {
                    host.timer = None;
                    host.pill.run_timers(self::now());
                });
            });
            self.timer = Some((due, timer));
        }
    }

    /* ---------- drawing ---------- */

    fn moves(&self, now: f64) -> bool {
        self.stale || self.pill.engine().wants_frame() || self.touch.moves(now)
    }

    /// GTK calls back once for every screen refresh, and never while the window is hidden.
    fn keep_ticking(&mut self, now: f64) {
        if self.ticking || !self.moves(now) {
            return;
        }
        self.ticking = true;
        self.area.add_tick_callback(|_, _| {
            let mut goes_on = false;
            with_host(|host| goes_on = host.frame());
            if goes_on { glib::ControlFlow::Continue } else { glib::ControlFlow::Break }
        });
    }

    fn frame(&mut self) -> bool {
        let now = now();
        self.pill.run_timers(now);
        if self.pill.engine().wants_frame() {
            self.pill.tick(now);
        }
        let over = self.pointer.filter(|_| self.near);
        self.touch.point(now, self.pill.engine(), over);
        self.paint(now);
        self.stale = false;
        self.ticking = self.moves(now);
        self.ticking
    }

    fn paint(&mut self, now: f64) {
        let scale = self.window.scale_factor().max(1);
        let canvas = self.canvas.get_or_insert_with(|| Canvas::new((WIDTH * scale) as usize, (HEIGHT * scale) as usize));
        let scene = Scene { engine: self.pill.engine(), look: &self.look, touch: &self.touch, now };
        let Area { left, top, right, bottom } = scene.paint(canvas, &mut self.writer.borrow_mut(), f64::from(scale));
        if left < right && top < bottom {
            let (x, y) = (left.div_euclid(scale), top.div_euclid(scale));
            self.area.queue_draw_area(x, y, (right + scale - 1).div_euclid(scale) - x, (bottom + scale - 1).div_euclid(scale) - y);
        }
    }

    fn draw(&self, context: &gtk::cairo::Context) {
        context.set_operator(Operator::Source);
        let Some(canvas) = &self.canvas else {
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

    /// The window is hidden, so nothing of the last picture may show when it returns.
    fn rest_unseen(&mut self) {
        self.canvas = None;
        self.pointer = None;
        self.near = false;
        self.stale = true;
    }
}

/// Does what a button or the end of a message calls for, and tells the pill how it went.
fn carry_out(app: AppHandle, command: Command) {
    use crate::commands;
    tauri::async_runtime::spawn(async move {
        let state = || app.state::<crate::pipeline::SharedState>();
        let done = match &command {
            Command::Hide { expected } => commands::hide_dictation_pill(app.clone(), Some(expected.clone())),
            Command::Move { animate } => commands::move_pill(app.clone(), *animate).await,
            Command::Confirm => commands::stop_handless_mode(app.clone(), state()).await,
            Command::Cancel => commands::stop_recording(app.clone(), state()).await,
            Command::Retry => commands::retry_transcription(app.clone(), state(), Some(true)).await.map(|_| ()),
            Command::Resume => commands::resume_cancelled_capture(app.clone(), state()).await,
            Command::DismissCancelled => commands::dismiss_cancelled_capture(app.clone(), state()).await,
            Command::Copy => commands::copy_paste_failure_to_clipboard(state()).await,
        };
        send(Message::Finished { command, worked: done.is_ok() });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shrinking_pill_still_catches_the_second_click() {
        let (large, small) = ([100.0, 100.0, 200.0, 60.0], [150.0, 120.0, 100.0, 36.0]);
        let mut reach = Reach { latest: Some((large, true)), ..Reach::default() };
        assert_eq!(reach.news("error"), Some((large, true, "error".into())));
        assert_eq!(reach.news("error"), None);
        reach.press(1000.0);
        reach.latest = Some((small, false));
        assert_eq!(reach.news("error"), None);
        assert_eq!(reach.wanted(), Some((large, true)));
        reach.pressed = None;
        assert_eq!(reach.news("error"), Some((small, false, "error".into())));
        // The same place belongs to another state now.
        assert_eq!(reach.news("idle"), Some((small, false, "idle".into())));
    }

    #[test]
    fn a_hidden_pill_is_not_held_open_by_a_click() {
        let mut reach = Reach { latest: Some(([1.0, 1.0, 50.0, 30.0], true)), ..Reach::default() };
        reach.press(0.0);
        reach.latest = Some(([0.0; 4], false));
        assert_eq!(reach.wanted(), Some(([0.0; 4], false)));
    }
}
