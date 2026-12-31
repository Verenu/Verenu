//! The native pill's life outside of its picture: what reaches it from the rest of
//! Verenu, and what it asks for in return. Everything that belongs to the pill lives on
//! one thread, and the rest of Verenu reaches it through one queue, so nothing arrives
//! out of order. The window itself is the only part that each system has its own of.
use super::controller::{Command, Update};
#[cfg(not(target_os = "linux"))]
use super::engine::{HIDDEN, SHOWN};
use super::engine::Rest;
use super::layout::Button;
use super::pill::{Effect, Memory, Pill};
use super::raster::Canvas;
use super::scene::{Scene, Touch};
use super::text::{Style, Writer};
use super::theme::{Choice, Look, Palette};
use crate::data::store;
use crate::pipeline::pill_position::{PILL_CANVAS_HEIGHT, PILL_CANVAS_WIDTH};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use tauri::{AppHandle, Listener, Manager, PhysicalPosition, PhysicalSize};

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "macos.rs"]
mod system;
#[cfg(target_os = "windows")]
#[path = "windows.rs"]
mod system;

#[cfg(not(target_os = "linux"))]
pub(crate) use system::system_is_dark;
use system::{Shell, Surface};

const WIDTH: i32 = PILL_CANVAS_WIDTH as i32;
const HEIGHT: i32 = PILL_CANVAS_HEIGHT as i32;
/// A pressed button keeps its place for the length of a double click.
const DOUBLE_CLICK_MS: f64 = 400.0;
const EXPLAINED: u32 = 10;

static OPEN: AtomicBool = AtomicBool::new(false);
/// The system refused a window, so the page is the pill until the next start.
static REFUSED: AtomicBool = AtomicBool::new(false);
static INBOX: Mutex<Vec<Message>> = Mutex::new(Vec::new());
/// Device pixels per canvas unit, as the bits of an `f64`, for other threads.
static SCALE: AtomicU64 = AtomicU64::new(0x3ff0_0000_0000_0000);
/// Where the window is, in the units of `PillPlacement`.
static PLACE: Mutex<(i32, i32)> = Mutex::new((0, 0));

thread_local! {
    static HOST: RefCell<Option<Host>> = const { RefCell::new(None) };
}

#[cfg(target_os = "linux")]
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
    #[cfg(target_os = "linux")]
    Hide,
    #[cfg(target_os = "linux")]
    Region(Region),
    /// Whether the window takes the pointer.
    #[cfg(not(target_os = "linux"))]
    TakeClicks(bool),
    /// The system switched between light and dark.
    #[cfg(not(target_os = "linux"))]
    Theme,
    Place([i32; 2]),
    Choose(Change),
    Scale,
    Motion,
    /// A screen came, went or changed its size, or the taskbar moved.
    #[cfg(not(target_os = "linux"))]
    Screens,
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
    REFUSED.load(Ordering::SeqCst) || prefers_page(app)
}

fn refuse(why: &str) {
    log::error!("the native pill has no window, the page takes over: {why}");
    REFUSED.store(true, Ordering::SeqCst);
    OPEN.store(false, Ordering::SeqCst);
}

fn prefers_page(app: &AppHandle) -> bool {
    std::env::var_os("VERENU_WEB_PILL").is_some_and(|value| value == "1")
        || store::settings_snapshot(app)
            .ok()
            .and_then(|settings| settings.get(store::WEB_PILL)?.as_bool())
            .unwrap_or(false)
}

/// The desktop or Omarchy switched to other colors.
#[cfg(target_os = "linux")]
pub(crate) fn theme_changed() {
    if OPEN.load(Ordering::SeqCst) {
        send(Message::Choose(Change::Everything));
    }
}

fn send(message: Message) {
    let mut inbox = INBOX.lock().unwrap_or_else(|error| error.into_inner());
    inbox.push(message);
    if inbox.len() == 1 {
        system::wake();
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
            #[cfg(target_os = "linux")]
            Message::Region(rect) => {
                let rect = rect();
                if let Some(shell) = shell() {
                    shell.set_input_region(rect);
                }
            }
            #[cfg(not(target_os = "linux"))]
            Message::TakeClicks(on) => {
                if let Some(shell) = shell() {
                    shell.take_clicks(on);
                }
            }
            Message::Show => {
                if let Some(shell) = shell() {
                    shell.show();
                }
                #[cfg(not(target_os = "linux"))]
                with_host(|host| {
                    host.on_screen = true;
                    host.stale = true;
                });
            }
            #[cfg(target_os = "linux")]
            Message::Hide => {
                if let Some(shell) = shell() {
                    shell.hide();
                }
                with_host(Host::rest_unseen);
            }
            Message::Place(to) => {
                if let Some(shell) = shell() {
                    shell.place(to);
                }
            }
            message => with_host(|host| host.receive(message)),
        }
    }
}

/// The window by itself. Moving or showing it can call its handlers, so nothing is borrowed then.
fn shell() -> Option<Shell> {
    HOST.with(|host| Some(host.borrow().as_ref()?.surface.shell()))
}

/// Does something with the pill, and then everything the pill asks for in return.
fn with_host(change: impl FnOnce(&mut Host)) {
    let effects = HOST.with(|host| {
        // The system can call a handler from inside one of its own functions.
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

    #[cfg(target_os = "linux")]
    pub(in crate::pipeline) fn hide(&self) {
        send(Message::Hide);
    }

    #[cfg(not(target_os = "linux"))]
    pub(in crate::pipeline) fn take_clicks(&self, on: bool) {
        send(Message::TakeClicks(on));
    }

    #[cfg(target_os = "linux")]
    pub(in crate::pipeline) fn set_input_region(&self, rect: impl FnOnce() -> Option<[i32; 4]> + Send + 'static) {
        send(Message::Region(Box::new(rect)));
    }

    pub(in crate::pipeline) fn scale_factor(&self) -> f64 {
        f64::from_bits(SCALE.load(Ordering::Relaxed))
    }

    pub(in crate::pipeline) fn position(&self) -> PhysicalPosition<i32> {
        let (x, y) = *PLACE.lock().unwrap_or_else(|error| error.into_inner());
        if cfg!(target_os = "windows") {
            return PhysicalPosition::new(x, y);
        }
        tauri::LogicalPosition::new(x, y).to_physical(self.scale_factor())
    }

    pub(in crate::pipeline) fn size(&self) -> PhysicalSize<u32> {
        tauri::LogicalSize::new(WIDTH, HEIGHT).to_physical(self.scale_factor())
    }

    pub(in crate::pipeline) fn set_position(&self, position: tauri::Position) {
        let to = if cfg!(target_os = "windows") {
            let to = position.to_physical::<i32>(self.scale_factor());
            [to.x, to.y]
        } else {
            let to = position.to_logical::<f64>(self.scale_factor());
            [to.x.round() as i32, to.y.round() as i32]
        };
        *PLACE.lock().unwrap_or_else(|error| error.into_inner()) = (to[0], to[1]);
        send(Message::Place(to));
    }
}

#[cfg(target_os = "windows")]
impl Window {
    /// Puts the window there. How large it is says which scale that monitor has.
    pub(in crate::pipeline) fn place(&self, to: crate::pipeline::pill_position::PillPlacement) {
        let scale = f64::from(to.width) / f64::from(WIDTH);
        self.set_position(PhysicalPosition::new(to.x, to.y).into());
        if SCALE.swap(scale.to_bits(), Ordering::Relaxed) != scale.to_bits() {
            send(Message::Scale);
        }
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
    #[cfg(target_os = "linux")]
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
    surface: Surface,
    pill: Pill,
    writer: Rc<RefCell<Writer>>,
    /// Only while the pill is on screen.
    canvas: Option<Canvas>,
    #[cfg(not(target_os = "linux"))]
    on_screen: bool,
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
    /// When the system was asked to call `run_timers`.
    due: Option<f64>,
    /// Something other than the engine changed what is on screen.
    stale: bool,
    /// Calls into the rest of Verenu, made once this is no longer borrowed.
    wishes: Vec<Wish>,
}

fn open(app: AppHandle) {
    let surface = match Surface::open() {
        Ok(surface) => surface,
        Err(error) => {
            refuse(&error);
            tauri::async_runtime::spawn_blocking(move || crate::pipeline::pill::fall_back_to_page(&app));
            return;
        }
    };
    let writer = Rc::new(RefCell::new(Writer::new(super::foreign::write)));
    let measure = writer.clone();
    let choice = choice(&app);
    let look = Look::of(&choice);
    let ruler = Box::new(move |text: &str| measure.borrow_mut().line(Style::Word, text).width);
    let host = Host {
        pill: Pill::new(recall(&app), look.tones(), ruler),
        app,
        surface,
        writer,
        canvas: None,
        #[cfg(not(target_os = "linux"))]
        on_screen: false,
        choice,
        look,
        touch: Touch::default(),
        pointer: None,
        near: false,
        follows: false,
        reach: Reach::default(),
        ticking: false,
        due: None,
        stale: false,
        wishes: Vec::new(),
    };
    HOST.with(|slot| *slot.borrow_mut() = Some(host));
    with_host(|host| {
        host.rescale();
        host.pill.set_reduced(now(), system::is_reduced());
        host.pill.start(now());
    });
}

/* ---------- what the window calls ---------- */

/// What the pointer did to the window, in units of the canvas.
enum Pointer {
    Entered([f64; 2]),
    Moved([f64; 2]),
    Left,
    Pressed([f64; 2]),
    Released([f64; 2]),
}

fn pointer(what: Pointer) {
    with_host(|host| match what {
        Pointer::Entered(at) => host.pointer = Some(at),
        Pointer::Moved(at) => host.moved(at),
        Pointer::Left => host.left(),
        Pointer::Pressed(at) => host.pressed(at),
        Pointer::Released(at) => host.released(at),
    });
}

/// The screen refreshes. Returns whether the pill still moves.
fn frame() -> bool {
    with_host(Host::frame);
    // Decided last, because what came of this frame can call for more of them.
    HOST.with(|host| {
        host.borrow_mut().as_mut().is_some_and(|host| {
            host.ticking = host.moves(now());
            host.ticking
        })
    })
}

/// The wait that `Surface::set_timer` was asked for is over.
fn timer_fired() {
    with_host(|host| {
        host.due = None;
        host.pill.run_timers(now());
    });
}

/// The picture as it is now, for a window that is asked to draw itself again.
#[cfg(target_os = "linux")]
fn with_canvas(draw: impl FnOnce(Option<&Canvas>)) {
    HOST.with(|host| {
        if let Ok(host) = host.try_borrow() {
            if let Some(host) = host.as_ref() {
                draw(host.canvas.as_ref());
            }
        }
    });
}

impl Host {
    fn close(self) {
        self.surface.close();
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
            #[cfg(not(target_os = "linux"))]
            Message::Theme => {
                self.choose(Change::Everything);
                let app = self.app.clone();
                self.wishes.push(Box::new(move || crate::app_tray::system_theme_changed(&app)));
            }
            Message::Scale => self.rescale(),
            Message::Motion => pill.set_reduced(now, system::is_reduced()),
            #[cfg(not(target_os = "linux"))]
            Message::Screens => {
                let app = self.app.clone();
                tauri::async_runtime::spawn_blocking(move || crate::pipeline::pill::screens_changed(&app));
            }
            _ => {}
        }
    }

    fn rescale(&mut self) {
        let scale = self.surface.scale();
        SCALE.store(scale.to_bits(), Ordering::Relaxed);
        self.canvas = None;
        self.writer.borrow_mut().set_ratio(scale);
        self.pill.set_ratio(now(), scale);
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
                    self.surface.say(&text);
                }
                Effect::Command(command) => {
                    let app = self.app.clone();
                    self.wishes.push(Box::new(move || carry_out(app, command)));
                }
                Effect::Remember => remember(self.pill.memory()),
                Effect::Hidden => {}
            }
        }
        // On Linux the pipeline hides the window, which takes a trip to the compositor.
        #[cfg(not(target_os = "linux"))]
        if self.on_screen && self.has_left() {
            self.on_screen = false;
            self.wishes.push(Box::new(|| {
                if let Some(shell) = shell() {
                    shell.hide();
                }
                with_host(Host::rest_unseen);
            }));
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
        self.surface.follow(&self.pill);
        let over = self.pointer.filter(|_| self.near);
        self.stale |= self.touch.point(now, self.pill.engine(), over);
        self.set_timer(now);
        self.keep_ticking(now);
    }

    fn set_timer(&mut self, now: f64) {
        let due = [self.pill.next_timer(), self.reach.pressed.map(|(_, until)| until)].into_iter().flatten().reduce(f64::min);
        if self.due != due {
            self.due = due;
            self.surface.set_timer(due.map(|due| std::time::Duration::from_millis((due - now).max(0.0).ceil() as u64)));
        }
    }

    /* ---------- drawing ---------- */

    fn moves(&self, now: f64) -> bool {
        // A hidden window is painted when it returns.
        #[cfg(not(target_os = "linux"))]
        let stale = self.stale && self.on_screen;
        #[cfg(target_os = "linux")]
        let stale = self.stale;
        stale || self.pill.engine().wants_frame() || self.touch.moves(now)
    }

    fn keep_ticking(&mut self, now: f64) {
        if !self.ticking && self.moves(now) {
            self.ticking = true;
            self.surface.start_ticking();
        }
    }

    fn frame(&mut self) {
        let now = now();
        self.pill.run_timers(now);
        if self.pill.engine().wants_frame() {
            self.pill.tick(now);
        }
        let over = self.pointer.filter(|_| self.near);
        self.touch.point(now, self.pill.engine(), over);
        #[cfg(not(target_os = "linux"))]
        if !self.on_screen {
            return;
        }
        self.paint(now);
        self.stale = false;
    }

    fn paint(&mut self, now: f64) {
        let scale = self.surface.scale();
        let canvas = self.canvas.get_or_insert_with(|| {
            Canvas::new((f64::from(WIDTH) * scale).round() as usize, (f64::from(HEIGHT) * scale).round() as usize)
        });
        let scene = Scene { engine: self.pill.engine(), look: &self.look, touch: &self.touch, now };
        let changed = scene.paint(canvas, &mut self.writer.borrow_mut(), scale);
        if !changed.is_empty() {
            self.surface.present(canvas, changed);
        }
    }

    /// Nothing is painted, and nothing will be. A recording that has just begun is not
    /// painted either: the pill waits a moment, in case it was only a tap of the shortcut.
    #[cfg(not(target_os = "linux"))]
    fn has_left(&self) -> bool {
        let engine = self.pill.engine();
        self.pill.backend_state() == "idle" && !engine.wants_frame() && engine.springs.position[SHOWN] < HIDDEN
    }

    /// The window is hidden, so nothing of the last picture may show when it returns.
    fn rest_unseen(&mut self) {
        self.canvas = None;
        #[cfg(target_os = "windows")]
        self.surface.forget_picture();
        #[cfg(target_os = "macos")]
        {
            self.surface.stop_ticking();
            self.ticking = false;
        }
        self.pointer = None;
        self.near = false;
        self.stale = true;
    }
}

/// Does what a button or the end of a message calls for, and tells the pill how it went.
fn carry_out(app: AppHandle, command: Command) {
    use crate::commands;
    // Now, because it is about who asks for silence at the time of the click.
    let unmuted = (command == Command::Unmute).then(|| commands::overrule_mutes(app.clone()));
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
            Command::Unmute => unmuted.unwrap_or(Ok(())),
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
