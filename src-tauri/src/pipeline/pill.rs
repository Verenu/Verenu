//! The native side of the dictation pill: one transparent window that stays the
//! same size and shows whatever state the pipeline publishes.
use super::pill_position::{self, PillEdge, PillPlacement, PILL_CANVAS_HEIGHT, PILL_CANVAS_WIDTH};
use super::pill_window::PillWindow;
use super::steps::Steps;
use super::SharedState;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, Runtime, WebviewWindow};

/// Keeps the Linux window mapped until the capsule has finished leaving.
#[cfg(target_os = "linux")]
const LINUX_EXIT_ANIMATION_MS: u64 = 320;

static REVEAL_GEN: AtomicU64 = AtomicU64::new(0);
static PILL_VISUALLY_ACTIVE: AtomicBool = AtomicBool::new(false);
/// Counts how often the pill has left, for whoever may have missed it.
static DEPARTURES: AtomicU64 = AtomicU64::new(0);
/// Whether the Linux window is currently mapped, so a state change on a visible
/// pill can skip every compositor round trip.
#[cfg(target_os = "linux")]
static LINUX_PILL_MAPPED: AtomicBool = AtomicBool::new(false);

struct PillInput {
    interactive: bool,
    /// The capsule in canvas CSS pixels, reported by the frontend.
    rect: Option<[i32; 4]>,
}
static PILL_INPUT: Mutex<PillInput> = Mutex::new(PillInput { interactive: false, rect: None });

#[derive(Clone, Default, serde::Serialize)]
struct PillSnapshot {
    state: String,
    context: Option<String>,
    /// The context names an app that is recording, not a Context.
    context_is_app: bool,
    /// Name of the cleanup level this dictation will use, or "none".
    cleanup: Option<String>,
    monitor_scale: Option<f64>,
    edge: &'static str,
    message: Option<String>,
    stage: Option<&'static str>,
    /// Length of the earlier recording that this one continues.
    carried_ms: u64,
    steps: Steps,
    revision: u64,
    state_revision: u64,
    context_revision: u64,
    message_revision: u64,
    stage_revision: u64,
}

impl PillSnapshot {
    const fn new() -> Self {
        Self {
            state: String::new(),
            context: None,
            context_is_app: false,
            cleanup: None,
            monitor_scale: None,
            edge: "bottom",
            message: None,
            stage: None,
            carried_ms: 0,
            steps: Steps::new(),
            revision: 0,
            state_revision: 0,
            context_revision: 0,
            message_revision: 0,
            stage_revision: 0,
        }
    }

    #[cfg(native_pill)]
    fn for_native(&self) -> super::native_pill::Update {
        super::native_pill::Update {
            state: self.state.clone(),
            context: self.context.clone(),
            context_is_app: self.context_is_app,
            cleanup: self.cleanup.clone(),
            monitor_scale: self.monitor_scale,
            edge: PillEdge::from_setting(self.edge),
            message: self.message.clone(),
            stage: self.stage.map(str::to_string),
            carried_ms: self.carried_ms as f64,
            steps: self.steps.for_native(),
            revision: self.revision,
            state_revision: self.state_revision,
            context_revision: self.context_revision,
            message_revision: self.message_revision,
            stage_revision: self.stage_revision,
        }
    }

    fn set_state(&mut self, state: &str, message: Option<&str>) {
        self.revision += 1;
        self.state_revision = self.revision;
        // Whatever follows an error has its own story, or none.
        if self.state == "error" {
            self.steps.close();
        }
        self.state = state.to_string();
        if !matches!(state, "processing" | "loading_local_model" | "handsfree" | "done") {
            self.context = None;
            self.context_is_app = false;
            self.cleanup = None;
            self.context_revision = self.revision;
        }
        if !matches!(state, "processing" | "loading_local_model") {
            self.stage = None;
            self.stage_revision = self.revision;
        }
        // The steps belong to one dictation, up to and including how it ended.
        if !matches!(state, "processing" | "loading_local_model" | "done" | "error" | "paste_failed" | "copied" | "clipboard_warning") {
            self.steps.close();
        }
        if matches!(
            state,
            "error" | "paste_failed" | "copied" | "clipboard_warning" | "muted"
        ) {
            self.message = message.map(str::to_string);
        } else {
            self.message = None;
        }
        self.message_revision = self.revision;
    }

    /// Other words for the same state.
    fn set_message(&mut self, message: &str) {
        self.revision += 1;
        self.message_revision = self.revision;
        self.message = Some(message.to_string());
    }

    fn swap_state(&mut self, from: &str, to: &str) -> bool {
        let current = self.state == from;
        if current {
            if to == "loading_local_model" {
                self.steps.loading();
            } else {
                self.steps.loaded();
            }
            self.set_state(to, None);
        }
        current
    }

    fn set_stage(&mut self, stage: &str) {
        if !matches!(self.state.as_str(), "processing" | "loading_local_model") {
            return;
        }
        let next = match stage {
            "transcribing" => Some("transcribing"),
            "cleaning" => Some("cleaning"),
            "pasting" => Some("pasting"),
            _ => return,
        };
        self.revision += 1;
        self.stage_revision = self.revision;
        self.stage = next;
    }

    /// Counts as news on its own, or the page would ignore it as a repeat.
    fn set_edge(&mut self, edge: &'static str) {
        if self.edge != edge {
            self.revision += 1;
            self.edge = edge;
        }
    }

    fn set_context(&mut self, context: &str, is_app: bool) {
        self.context_is_app = is_app;
        self.revision += 1;
        self.context_revision = self.revision;
        self.context = Some(context.to_string());
    }

    fn set_cleanup(&mut self, cleanup: &str) {
        self.revision += 1;
        self.context_revision = self.revision;
        self.cleanup = Some(cleanup.to_string());
    }
}

static CURRENT_PILL_SNAPSHOT: Mutex<PillSnapshot> = Mutex::new(PillSnapshot::new());
static PENDING_PILL_CONTEXT: Mutex<Option<String>> = Mutex::new(None);

/// Changes the snapshot and sends it while still holding the lock, so two
/// threads can never deliver their updates in the wrong order.
fn publish(
    snapshot: &Mutex<PillSnapshot>,
    change: impl FnOnce(&mut PillSnapshot),
    emit: impl FnOnce(&PillSnapshot),
) {
    let mut snapshot = match snapshot.lock() {
        Ok(snapshot) => snapshot,
        Err(poisoned) => poisoned.into_inner(),
    };
    change(&mut snapshot);
    emit(&snapshot);
}

fn send_snapshot(app: &AppHandle, snapshot: &PillSnapshot) {
    match PillWindow::find(app) {
        #[cfg(native_pill)]
        Some(PillWindow::Native(pill)) => pill.update(snapshot.for_native()),
        Some(page) => page.tell_page("pill-snapshot", snapshot),
        None => {}
    }
}

fn publish_to_pill(app: &AppHandle, change: impl FnOnce(&mut PillSnapshot)) {
    publish(&CURRENT_PILL_SNAPSHOT, change, |snapshot| {
        send_snapshot(app, snapshot);
    });
}

/// `change` says whether there is anything new to send.
pub(super) fn change_steps(app: &AppHandle, change: impl FnOnce(&mut Steps) -> bool) {
    if is_overtaken(app) {
        return;
    }
    let mut snapshot = match CURRENT_PILL_SNAPSHOT.lock() {
        Ok(snapshot) => snapshot,
        Err(poisoned) => poisoned.into_inner(),
    };
    if change(&mut snapshot.steps) {
        snapshot.revision += 1;
        send_snapshot(app, &snapshot);
    }
}

pub(crate) fn queue_pill_context(context: &str) {
    if let Ok(mut slot) = PENDING_PILL_CONTEXT.lock() {
        *slot = Some(context.to_string());
    }
}

/// Label of the app that owns the running dictation.
fn current_app(app: &AppHandle) -> Option<String> {
    let state = app.try_state::<SharedState>()?;
    let guard = state.lock().ok()?;
    guard.current_app().map(|session| session.label())
}

const APP_RECORDING: &str = "handsfree";

/// The user must see that another app is recording, so late events of earlier dictations
/// cannot change or hide the pill.
fn app_keeps_pill(app: &AppHandle, next: &str) -> bool {
    next != APP_RECORDING
        && app.try_state::<SharedState>().is_some_and(|state| state.lock().is_ok_and(|state| state.pill_is_held_by_app()))
}

/// Messages the user may have to act on.
fn needs_an_answer(state: &str) -> bool {
    matches!(state, "error" | "paste_failed" | "copied" | "clipboard_warning" | "cancelled" | "interrupted")
}

fn with_state<T>(app: &AppHandle, fallback: T, read: impl FnOnce(&mut super::AppState) -> T) -> T {
    match app.try_state::<SharedState>() {
        Some(state) => match state.lock() {
            Ok(mut state) => read(&mut state),
            Err(_) => fallback,
        },
        None => fallback,
    }
}

/// Whether the current task works for a dictation that the user has moved on from.
pub(super) fn is_overtaken(app: &AppHandle) -> bool {
    let run = super::queue::current_run();
    run.is_some() && with_state(app, false, |state| state.pill_owner(run) == super::queue::PillOwner::Newer)
}

/// Shows what an older dictation is doing, or had to say, once the newer one is over.
pub(crate) fn settle_pill(app: &AppHandle) {
    let (is_older, notice) = with_state(app, (false, None), |state| {
        (state.pill_owner(None) == super::queue::PillOwner::Older, state.take_notice_if_idle())
    });
    let current = current_pill_state();
    if is_older && matches!(current.as_str(), "idle" | "recording" | "handsfree" | "muted" | "unmuted") {
        show_pill(app, "processing");
    }
    // One Retry covers both failures.
    if let Some(notice) = notice.filter(|notice| notice.state != "error" || current != "error") {
        if super::start_stop_sounds_enabled(app) {
            crate::media::sound::play(crate::media::sound::SoundCue::Error);
        }
        show_pill_msg(app, &notice.state, notice.message.as_deref());
    }
}

/// Puts the pill back if an event that raced with the start of an app recording replaced it.
pub(crate) fn keep_app_pill(app: &AppHandle) {
    if crate::is_dev_session() || !app_keeps_pill(app, "") {
        return;
    }
    let is_recording = app.state::<SharedState>().lock().is_ok_and(|state| state.lifecycle.is_recording());
    let names_app = CURRENT_PILL_SNAPSHOT.lock().is_ok_and(|snapshot| snapshot.state == APP_RECORDING && snapshot.context_is_app);
    if is_recording && (!names_app || !PILL_VISUALLY_ACTIVE.load(Ordering::SeqCst)) {
        show_pill(app, APP_RECORDING);
        emit_pill_context(app, "");
    }
}

pub(crate) fn current_pill_state() -> String {
    CURRENT_PILL_SNAPSHOT
        .lock()
        .ok()
        .filter(|snapshot| !snapshot.state.is_empty())
        .map(|snapshot| snapshot.state.clone())
        .unwrap_or_else(|| "idle".to_string())
}

pub(crate) fn replay_pill_state(app: &AppHandle) {
    let edge = configured_edge(app).as_str();
    publish_to_pill(app, |snapshot| snapshot.set_edge(edge));
}

fn configured_edge(app: &AppHandle) -> PillEdge {
    crate::data::store::settings_snapshot(app)
        .ok()
        .and_then(|settings| {
            settings
                .get(crate::data::store::PILL_EDGE)
                .and_then(|value| value.as_str().map(PillEdge::from_setting))
        })
        .unwrap_or_default()
}

fn create_pill_if_needed(app: &AppHandle) -> bool {
    if PillWindow::find(app).is_some() {
        return false;
    }
    // The place of the window before says nothing about this one.
    with_state(app, (), |state| state.pill_placement_stale = true);
    #[cfg(native_pill)]
    if !super::native_pill::is_replaced_by_page(app) {
        #[cfg(target_os = "linux")]
        LINUX_PILL_MAPPED.store(false, Ordering::SeqCst);
        super::native_pill::Window::open(app);
        return true;
    }
    // Its own renderer, so it survives the main window.
    let result = build_pill(app);

    match result {
        Ok(pill) => {
            crate::apply_runtime_icons(app, None);
            #[cfg(target_os = "linux")]
            {
                LINUX_PILL_MAPPED.store(false, Ordering::SeqCst);
                crate::system::linux_webview::configure_window(&pill);
                crate::system::linux_webview::configure_overlay(&pill);
            }
            pill.set_background_color(Some(tauri::utils::config::Color(0, 0, 0, 0)))
                .ok();
            // Until it has buttons to press, all clicks are for the windows below.
            #[cfg(not(target_os = "linux"))]
            pill.set_ignore_cursor_events(true).ok();
            harden_pill_window(&pill);
            true
        }
        Err(err) => {
            log::warn!("Failed to create dictation pill window: {err}");
            false
        }
    }
}

/// The native pill has no window, so the page takes over what it was about to show.
#[cfg(native_pill)]
pub(super) fn fall_back_to_page(app: &AppHandle) {
    let shown = shown_edge();
    let generation = REVEAL_GEN.load(Ordering::SeqCst);
    let created = create_pill_if_needed(app);
    let Some(pill) = PillWindow::find(app) else {
        // Nobody may be recorded without seeing it.
        if let Some(session) = with_state(app, None, |state| state.current_app().cloned()) {
            log::error!("app dictation: stopped because the pill cannot be shown");
            crate::app_dictation::cancel(app, &session, crate::app_dictation::CancelReason::ByApp);
        }
        return;
    };
    // A page that was there already has shown it all.
    if !created || !is_on_screen() {
        return;
    }
    // Only the window is new. The page asks for the snapshot once it has loaded, and says
    // then where its buttons are. Setting the state again would lose half of the snapshot.
    let moved = next_pill_placement(app, &pill, None);
    let state = current_pill_state();
    reveal_pill(app, &pill, &state, None, moved, shown, generation.wrapping_sub(1));
}

fn build_pill(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    tauri::WebviewWindowBuilder::new(
        app,
        "pill",
        tauri::WebviewUrl::App("/pill.html".into()),
    )
        .title("Verenu Dictation Pill")
        .inner_size(PILL_CANVAS_WIDTH, PILL_CANVAS_HEIGHT)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .visible(false)
        // GTK advertises a non-resizable window's size as both its min and
        // max, and Hyprland enforces those hints. Without decorations or focus
        // the user still cannot resize it.
        .resizable(cfg!(target_os = "linux"))
        .shadow(false)
        .focused(false)
        .build()
}

/// Makes the pill, so the first dictation does not have to wait for it.
#[cfg(desktop)]
pub(crate) fn initialize_pill(app: &AppHandle) {
    create_pill_if_needed(app);
    // Off Linux, a page starts to work once its window is shown. There is nothing to see yet.
    #[cfg(not(target_os = "linux"))]
    if matches!(PillWindow::find(app), Some(PillWindow::Page(_))) {
        show_pill(app, "idle");
        PILL_VISUALLY_ACTIVE.store(false, Ordering::SeqCst);
    }
}

#[cfg(lean_tray)]
pub(crate) fn pill_is_page(app: &AppHandle) -> bool {
    matches!(PillWindow::find(app), Some(PillWindow::Page(_)))
}

/// Follows a choice between the native pill and the page. One on screen stays until it has left.
#[cfg(native_pill)]
pub(crate) fn replace_pill(app: &AppHandle) {
    let wants_page = super::native_pill::is_replaced_by_page(app);
    let Some(pill) = PillWindow::find(app) else {
        create_pill_if_needed(app);
        return;
    };
    if matches!(pill, PillWindow::Page(_)) == wants_page {
        return;
    }
    #[cfg(target_os = "linux")]
    let shown = is_on_screen() || LINUX_PILL_MAPPED.load(Ordering::SeqCst);
    #[cfg(not(target_os = "linux"))]
    let shown = is_on_screen();
    if shown {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            replace_pill(&app);
        });
        return;
    }
    match pill {
        PillWindow::Native(native) => native.close(),
        PillWindow::Page(page) => {
            if let Some(readiness) = app.try_state::<crate::FrontendReadiness>() {
                readiness.pill.store(false, Ordering::Release);
            }
            app.run_on_main_thread(move || {
                #[cfg(target_os = "linux")]
                crate::system::linux_webview::end_page(&page);
                page.destroy().ok();
            })
            .ok();
        }
    }
    // The old window has to be gone first: both have the same name.
    for _ in 0..50 {
        if PillWindow::find(app).is_none() {
            create_pill_if_needed(app);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    log::warn!("The old pill did not close");
}

pub(crate) fn has_pill(app: &AppHandle) -> bool {
    PillWindow::find(app).is_some()
}

#[cfg(target_os = "windows")]
fn harden_pill_window<R: Runtime>(pill: &WebviewWindow<R>) {
    use windows::Win32::{
        Foundation::{GetLastError, SetLastError, WIN32_ERROR},
        Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE,
            DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
        },
        UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, GWL_STYLE,
            HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, WS_CAPTION,
            WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_MAXIMIZEBOX, WS_MINIMIZEBOX,
            WS_SYSMENU, WS_THICKFRAME,
        },
    };

    let Ok(hwnd) = pill.hwnd() else {
        return;
    };

    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            &DWMWA_COLOR_NONE as *const _ as *const _,
            std::mem::size_of_val(&DWMWA_COLOR_NONE) as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &DWMWCP_DONOTROUND as *const _ as *const _,
            std::mem::size_of_val(&DWMWCP_DONOTROUND) as u32,
        );
        SetLastError(WIN32_ERROR(0));
        let current = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        if current == 0 {
            let err = GetLastError();
            if err != WIN32_ERROR(0) {
                log::warn!("Failed to read pill extended window styles: {err:?}");
                return;
            }
        }
        let desired = (current | WS_EX_NOACTIVATE.0 as isize | WS_EX_TOOLWINDOW.0 as isize)
            & !(WS_EX_APPWINDOW.0 as isize);

        if desired != current {
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, desired);
        }

        // Tauri creates this window borderless, but a later WebView2 hit-test
        // transition can make tao reapply caption styles. Remove every native
        // frame bit defensively so clicking the transparent area can never
        // expose a title bar, close button, or resize border around the pill.
        SetLastError(WIN32_ERROR(0));
        let current_style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        if current_style == 0 {
            let err = GetLastError();
            if err != WIN32_ERROR(0) {
                log::warn!("Failed to read pill window styles: {err:?}");
            }
        } else {
            let frame_bits = WS_CAPTION.0 as isize
                | WS_THICKFRAME.0 as isize
                | WS_SYSMENU.0 as isize
                | WS_MINIMIZEBOX.0 as isize
                | WS_MAXIMIZEBOX.0 as isize;
            let desired_style = current_style & !frame_bits;
            if desired_style != current_style {
                let _ = SetWindowLongPtrW(hwnd, GWL_STYLE, desired_style);
            }
        }

        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );

        // Re-present the transparent overlay after native hit-testing or
        // frame changes. Windows can leave a WebView-backed overlay hidden
        // when it switches between click-through and interactive states.
        use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_SHOWNOACTIVATE};
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

#[cfg(not(target_os = "windows"))]
fn harden_pill_window<R: Runtime>(_pill: &WebviewWindow<R>) {}

/// Opens or closes the pill to the pointer. Only the capsule ever takes clicks;
/// the transparent canvas around it always belongs to the window underneath.
fn apply_pill_hit_testing(pill: &PillWindow, interactive: bool) {
    if let Ok(mut input) = PILL_INPUT.lock() {
        input.interactive = interactive;
    }
    // Linux owns an explicit GTK input region instead of tao's all-or-nothing
    // cursor-ignore flag, which unwraps the GTK surface and aborts when it is
    // toggled before the window is first realized.
    #[cfg(target_os = "linux")]
    apply_linux_input_region(pill);
    if !interactive {
        super::pill_pointer::close(pill);
        #[cfg(not(target_os = "linux"))]
        set_native_click_through(pill, true);
    }
}

pub(super) fn is_on_screen() -> bool {
    PILL_VISUALLY_ACTIVE.load(Ordering::SeqCst)
}

pub(super) fn departures() -> u64 {
    DEPARTURES.load(Ordering::SeqCst)
}

/// The capsule in canvas coordinates, whether or not it accepts clicks.
pub(super) fn capsule_rect() -> Option<[i32; 4]> {
    PILL_INPUT.lock().ok().and_then(|input| input.rect)
}

/// The capsule in canvas coordinates while it accepts clicks.
pub(super) fn clickable_rect() -> Option<[i32; 4]> {
    PILL_INPUT
        .lock()
        .ok()
        .and_then(|input| input.rect.filter(|_| input.interactive))
}

/// Windows and macOS can only ignore the pointer for a whole window, so
/// `pill_pointer` flips this as the pointer crosses the capsule.
#[cfg(not(target_os = "linux"))]
pub(super) fn set_native_click_through(pill: &PillWindow, click_through: bool) {
    // Where the page is the only one, there is nothing to choose from.
    #[allow(clippy::infallible_destructuring_match)]
    let pill = match pill {
        PillWindow::Page(pill) => pill,
        #[cfg(native_pill)]
        PillWindow::Native(pill) => return pill.take_clicks(!click_through),
    };
    pill.set_ignore_cursor_events(click_through).ok();
    harden_pill_window(pill);
    pill.set_background_color(Some(tauri::utils::config::Color(0, 0, 0, 0)))
        .ok();
}

#[cfg(target_os = "linux")]
fn apply_linux_input_region(pill: &PillWindow) {
    pill.set_input_region(|| {
        // Where the compositor hides the pointer, the pill can only notice it
        // over the capsule, so the capsule is solid there even without buttons.
        let hides_pointer = pill_position::placement_backend() == pill_position::PlacementBackend::CompositorDecides;
        if hides_pointer && is_on_screen() { capsule_rect() } else { clickable_rect() }
    });
}

pub(crate) fn set_pill_hit_rect(app: &AppHandle, x: f64, y: f64, width: f64, height: f64) {
    if ![x, y, width, height].iter().all(|v| v.is_finite()) {
        return;
    }
    let left = (x.floor() as i32).max(0);
    let top = (y.floor() as i32).max(0);
    let right = ((x + width).ceil() as i32).max(left);
    let bottom = ((y + height).ceil() as i32).max(top);
    let rect = [left, top, right - left, bottom - top];

    {
        let Ok(mut input) = PILL_INPUT.lock() else {
            return;
        };
        if input.rect == Some(rect) {
            return;
        }
        input.rect = Some(rect);
    }
    #[cfg(target_os = "linux")]
    if let Some(pill) = PillWindow::find(app) {
        apply_linux_input_region(&pill);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = app;
}

pub(crate) fn set_pill_interactive(
    app: &AppHandle,
    interactive: bool,
    expected_state: Option<&str>,
) {
    let Some(pill) = PillWindow::find(app) else {
        return;
    };
    let Ok(snapshot) = CURRENT_PILL_SNAPSHOT.lock() else {
        return;
    };
    let Some(interactive) = pill_interactivity_for_state(&snapshot.state, interactive, expected_state)
    else {
        return;
    };
    apply_pill_hit_testing(&pill, interactive);
}

pub(crate) fn show_pill(app: &AppHandle, state: &str) {
    show_pill_msg(app, state, None);
}

/// Changes the state of a pill that is already where it belongs.
pub(crate) fn update_pill_state(app: &AppHandle, state: &str) {
    if app_keeps_pill(app, state) {
        return;
    }
    let Some(pill) = PillWindow::find(app) else {
        show_pill(app, state);
        return;
    };
    let generation = next_reveal();
    reveal_pill(app, &pill, state, None, None, shown_edge(), generation);
}

fn show_pill_msg(app: &AppHandle, state: &str, message: Option<&str>) {
    if app_keeps_pill(app, state) {
        return;
    }
    if is_overtaken(app) {
        if needs_an_answer(state) {
            with_state(app, (), |st| st.hold_notice(state, message));
        }
        return;
    }
    if crate::is_dev_session() {
        app.emit(
            "verenu:pill-state",
            serde_json::json!({"state": state, "message": message}),
        )
        .ok();
        return;
    }
    show_native_pill_msg(app, state, message);
    // A recording can be cancelled while its pill is on the way. That hid the pill before
    // it was there, and nothing else would.
    if matches!(state, "recording" | APP_RECORDING) && with_state(app, false, |state| state.lifecycle.is_idle()) {
        hide_pill(app);
    }
}

fn show_native_pill_msg(app: &AppHandle, state: &str, message: Option<&str>) {
    let created = create_pill_if_needed(app);
    let Some(pill) = PillWindow::find(app) else {
        return;
    };
    if created {
        wait_for_pill_frontend(app, &pill);
    }
    let on_screen = is_on_screen();
    let shown = shown_edge();
    let generation = next_reveal();
    // A visible pill is shown on the edge it is on first. If another one is chosen
    // by now, it then makes the same trip as for a choice in Settings.
    let from = on_screen
        .then(|| super::pill_flight::starting_edge(shown, configured_edge(app)))
        .flatten();
    let moved = next_pill_placement(app, &pill, from);
    reveal_pill(app, &pill, state, message, moved, shown, generation);
    // Settings leaves a choice made meanwhile to this. It saves before it looks for
    // a pill, and the state is out by now, so one of the two always sees the other.
    if shown_edge() != configured_edge(app).as_str() {
        replay_pill_state(app);
    }
}

/// The edge the page was last told about.
fn shown_edge() -> &'static str {
    CURRENT_PILL_SNAPSHOT.lock().map_or("", |snapshot| snapshot.edge)
}

fn wait_for_pill_frontend(app: &AppHandle, pill: &PillWindow) {
    use std::time::{Duration, Instant};

    // Only a page has to load first.
    #[allow(irrefutable_let_patterns)]
    let PillWindow::Page(_) = pill else { return };

    let Some(readiness) = app.try_state::<crate::FrontendReadiness>() else {
        return;
    };
    let deadline = Instant::now() + Duration::from_millis(750);
    while !readiness.pill.load(Ordering::Acquire) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    if !readiness.pill.load(Ordering::Acquire) {
        log::warn!("pill frontend did not complete its listener startup handshake");
    }
}

/// Where the pill has to go before it is shown, or `None` if it is there.
struct PillMove {
    placement: PillPlacement,
    edge: PillEdge,
    scale: Option<f64>,
}

fn next_pill_placement(app: &AppHandle, pill: &PillWindow, edge: Option<PillEdge>) -> Option<PillMove> {
    let (target_point, cached, stale) = {
        let state = app.try_state::<SharedState>()?;
        let guard = state.lock().ok()?;
        (
            guard.target.display_point,
            guard.pill_placement,
            guard.pill_placement_stale,
        )
    };
    if !stale && cached.is_some() {
        return None;
    }
    let edge = edge.unwrap_or_else(|| configured_edge(app));
    #[cfg(target_os = "linux")]
    let scale = (pill_position::placement_backend() == pill_position::PlacementBackend::Hyprland)
        .then(|| {
            let point = target_point.unwrap_or(crate::core::window_geometry::DesktopPoint {
                x: f64::NAN,
                y: f64::NAN,
            });
            crate::core::hyprland::logical_monitor_for_point(point.x, point.y).map(|monitor| monitor.scale)
        })
        .flatten();
    #[cfg(not(target_os = "linux"))]
    let scale = None;

    let placement = pill_position::resolve_pill_placement(pill, target_point, edge);
    if let Some(state) = app.try_state::<SharedState>() {
        if let Ok(mut guard) = state.lock() {
            guard.pill_placement = placement.or(cached);
            guard.pill_placement_stale = false;
        }
    }
    match placement {
        Some(placement) => Some(PillMove { placement, edge, scale }),
        None => {
            // Nothing can move the window here, but the capsule still has to
            // know which side of its canvas to hold on to.
            publish_to_pill(app, |snapshot| snapshot.set_edge(edge.as_str()));
            None
        }
    }
}

/// Ends a flight exactly where the pill belongs.
pub(super) fn put_pill_at(app: &AppHandle, pill: &PillWindow, placement: PillPlacement) {
    pill_position::apply_pill_placement(pill, placement);
    #[cfg(target_os = "linux")]
    place_linux_pill(app, false);
    #[cfg(not(target_os = "linux"))]
    let _ = app;
}

/// Where the pill belongs may be somewhere else now, also if it is not on screen.
#[cfg(all(native_pill, not(target_os = "linux")))]
pub(super) fn screens_changed(app: &AppHandle) {
    // The window that is typed in can have moved along with its screen.
    let target = with_state(app, None, |state| Some(state.target.clone()));
    let refreshed = target.map(|target| match target.id {
        // A recording in the window of Verenu itself.
        0 => (0, app.get_webview_window("main").and_then(|main| crate::core::window_geometry::capture_webview_center(&main)).or(target.display_point)),
        id => (id, target.refreshed().display_point),
    });
    if let Some((id, point)) = refreshed {
        with_state(app, (), |state| {
            if state.target.id == id {
                state.target.display_point = point;
            }
        });
    }
    with_state(app, (), |state| state.pill_placement_stale = true);
    move_pill(app, false);
}

/// The page has noticed its new edge and starts moving, so the window does too.
pub(crate) fn move_pill(app: &AppHandle, animate: bool) {
    let Some(pill) = PillWindow::find(app).filter(|_| is_on_screen()) else {
        return;
    };
    if let Some(state) = app.try_state::<SharedState>() {
        if let Ok(mut guard) = state.lock() {
            guard.pill_placement_stale = true;
        }
    }
    let Some(moved) = next_pill_placement(app, &pill, None) else {
        return;
    };
    if animate {
        super::pill_flight::fly(app, &pill, moved.placement);
    } else {
        super::pill_flight::cancel();
        put_pill_at(app, &pill, moved.placement);
    }
}

fn next_reveal() -> u64 {
    // On both sides: `SeenPill` may not see the new number without it, and `leaves_the_screen`
    // may not take it away from the new number.
    PILL_VISUALLY_ACTIVE.store(true, Ordering::SeqCst);
    let generation = REVEAL_GEN.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    PILL_VISUALLY_ACTIVE.store(true, Ordering::SeqCst);
    generation
}

/// What a reveal adds to the snapshot besides its state.
struct Reveal {
    edge: Option<(&'static str, Option<f64>)>,
    /// The page's edge when `edge` was decided.
    shown: &'static str,
    context: Option<(String, bool)>,
    carried_ms: u64,
}

impl Reveal {
    /// `state` is `None` when a newer reveal or a hide overtook this one while the window opened.
    /// Returns false if the pill was sent to another edge meanwhile. That choice stands, and
    /// the window has to follow it.
    fn apply(&self, snapshot: &mut PillSnapshot, state: Option<(&str, Option<&str>)>) -> bool {
        let mut in_place = true;
        if let Some((edge, scale)) = self.edge {
            in_place = snapshot.edge == self.shown || snapshot.edge == edge;
            if in_place {
                snapshot.edge = edge;
            }
            snapshot.monitor_scale = scale;
        }
        if let Some((state, message)) = state {
            snapshot.carried_ms = self.carried_ms;
            snapshot.set_state(state, message);
        } else if snapshot.state == "idle" || snapshot.context.is_some() {
            return in_place;
        }
        if let Some((context, is_app)) = &self.context {
            snapshot.set_context(context, *is_app);
        }
        in_place
    }
}

/// How much of the recording was made before it was cancelled and continued.
fn carried_ms(app: &AppHandle) -> u64 {
    use super::state::DictationLifecycle::{Recording, Starting};
    app.try_state::<SharedState>()
        .and_then(|state| {
            let state = state.lock().ok()?;
            match &state.lifecycle {
                Starting { prepend_audio } | Recording { prepend_audio, .. } => prepend_audio.as_ref().map(|audio| audio.duration_ms),
                _ => None,
            }
        })
        .unwrap_or(0)
}

fn reveal_pill(
    app: &AppHandle,
    pill: &PillWindow,
    state: &str,
    message: Option<&str>,
    moved: Option<PillMove>,
    shown: &'static str,
    generation: u64,
) {
    let queued = PENDING_PILL_CONTEXT.lock().ok().and_then(|mut slot| slot.take());
    // The pill names a recording app from its first frame.
    let app_label = (state == APP_RECORDING).then(|| current_app(app)).flatten();
    let reveal = Reveal {
        edge: moved.as_ref().map(|moved| (moved.edge.as_str(), moved.scale)),
        shown,
        context: app_label.map(|label| (label, true)).or(queued.map(|context| (context, false))),
        carried_ms: carried_ms(app),
    };
    let clickable = clickable_rect().is_some();
    // Only a new state takes the buttons away. Without one, the page may have reported
    // them already, and says nothing about them again.
    let is_new = REVEAL_GEN.load(Ordering::SeqCst) == generation;
    let close_to_clicks = || {
        if is_new {
            apply_pill_hit_testing(pill, false);
        } else {
            #[cfg(target_os = "linux")]
            apply_linux_input_region(pill);
        }
    };
    // A pill already on its way to a new edge keeps flying. It only learns where to.
    #[cfg(target_os = "linux")]
    let visible = LINUX_PILL_MAPPED.load(Ordering::SeqCst);
    #[cfg(not(target_os = "linux"))]
    let visible = true;
    let flying = visible && moved.as_ref().is_some_and(|moved| super::pill_flight::head_for(moved.placement));
    if moved.is_some() && !flying {
        super::pill_flight::cancel();
    }
    if state != "preview" {
        super::pill_pointer::watch(pill.clone());
    }
    let announce = |app: &AppHandle| {
        // Checked under the snapshot lock: whatever comes later publishes after this.
        let mut in_place = true;
        publish_to_pill(app, |snapshot| {
            let latest = REVEAL_GEN.load(Ordering::SeqCst) == generation;
            in_place = reveal.apply(snapshot, latest.then_some((state, message)));
        });
        if !in_place {
            move_pill(app, true);
        }
    };

    #[cfg(target_os = "linux")]
    {
        let mapped = LINUX_PILL_MAPPED.swap(true, Ordering::SeqCst);
        if mapped && clickable {
            close_to_clicks();
        }
        if mapped && (moved.is_none() || flying) {
            // Already on screen and in place or on its way: the state is all that changes.
            announce(app);
        } else {
            super::pill_flight::cancel();
            if let Some(moved) = &moved {
                pill_position::apply_pill_placement(pill, moved.placement);
            }
            super::pill_pointer::forget_window();
            pill.show();
            // GTK only has an input surface after show().
            close_to_clicks();
            place_linux_pill(app, true);
            announce(app);
        }
        schedule_linux_raise(app);
    }

    #[cfg(not(target_os = "linux"))]
    {
        if let Some(moved) = moved.as_ref().filter(|_| !flying) {
            pill_position::apply_pill_placement(pill, moved.placement);
        }
        if clickable || moved.is_some() {
            close_to_clicks();
        }
        #[cfg(target_os = "windows")]
        {
            use windows::Win32::UI::WindowsAndMessaging::{
                SetWindowPos, ShowWindow, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
                SW_SHOWNOACTIVATE,
            };
            // The window can be logically visible while its compositor surface
            // is behind another one, so it is presented again every time.
            if let Some(hwnd) = pill.page().and_then(|page| page.hwnd().ok()) {
                unsafe {
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    let _ = SetWindowPos(
                        hwnd,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                    );
                }
            }
        }
        #[cfg(target_os = "macos")]
        if let Some(page) = pill.page().cloned() {
            page.show().ok();
            // `show()` is ignored for a background app, so the pill would only
            // appear while Verenu is frontmost. Force it above the active app's
            // windows without stealing focus. AppKit calls must run on the main
            // thread; a raw msg_send off-thread aborts the process.
            let _ = app.run_on_main_thread(move || {
                if let Ok(ns_window) = page.ns_window() {
                    crate::system::mac_app::float_pill_window(ns_window);
                }
            });
        }
        announce(app);
        // Hidden while it has nothing to show. It hears what to show first, so a pill that
        // has just finished leaving cannot take the window along.
        #[cfg(native_pill)]
        if let (PillWindow::Native(native), true) = (pill, state != "idle") {
            native.show();
        }
    }
}

#[cfg(target_os = "linux")]
fn place_linux_pill(app: &AppHandle, just_shown: bool) {
    use crate::core::hyprland;

    if pill_position::placement_backend() != pill_position::PlacementBackend::Hyprland
        || super::pill_flight::in_progress()
    {
        return;
    }
    let placement = app
        .try_state::<SharedState>()
        .and_then(|state| state.lock().ok().and_then(|guard| guard.pill_placement));
    let window = if just_shown {
        hyprland::pill_window_after_show()
    } else {
        hyprland::pill_window()
    };
    let Some(window) = window else {
        return;
    };
    let mut position = window.at;
    if let Some(placement) = placement {
        pill_position::place_hyprland_window(&window, placement);
        position = [placement.x, placement.y];
    }
    if let Err(error) = hyprland::raise_window(&window.address) {
        log::warn!("Failed to raise Linux dictation pill: {error}");
    }
    super::pill_pointer::note_window(&window.address, position);
}

#[cfg(target_os = "linux")]
fn schedule_linux_raise(app: &AppHandle) {
    let app = app.clone();
    let generation = REVEAL_GEN.load(Ordering::SeqCst);
    tauri::async_runtime::spawn(async move {
        for delay in [120_u64, 280, 600] {
            tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
            if !PILL_VISUALLY_ACTIVE.load(Ordering::SeqCst)
                || REVEAL_GEN.load(Ordering::SeqCst) != generation
                || PillWindow::find(&app).is_none()
            {
                return;
            }
            place_linux_pill(&app, false);
        }
    });
}

fn pill_state_has_clickable_buttons(state: &str) -> bool {
    matches!(
        state,
        "handsfree"
            // These only have the button that opens the list of steps.
            | "processing"
            | "loading_local_model"
            | "done"
            | "error"
            | "cancelled"
            | "interrupted"
            | "paste_failed"
            | "copied"
            | "clipboard_warning"
            | "muted"
    )
}

fn pill_interactivity_for_state(
    current: &str,
    requested: bool,
    expected: Option<&str>,
) -> Option<bool> {
    if expected.is_some_and(|state| state != current) {
        None
    } else {
        Some(requested && pill_state_has_clickable_buttons(current))
    }
}

/// Keeps the updates about other devices in order, wherever they come from.
static MUTED_PILL: Mutex<()> = Mutex::new(());
/// The reveal that showed the muted pill. Any later one belongs to someone else.
static MUTED_REVEAL: AtomicU64 = AtomicU64::new(0);

/// Shows which other device keeps this one silent, for as long as `who` has an answer. Anything
/// about a dictation on this device comes first, so this has to be called again after one.
pub(crate) fn show_muted_pill(app: &AppHandle, who: impl FnOnce() -> Option<String>) {
    // A dev session has no window of its own to show it in.
    if crate::is_dev_session() {
        return;
    }
    let _order = MUTED_PILL.lock().unwrap_or_else(|error| error.into_inner());
    let seen = SeenPill::now();
    match (who(), seen.state.as_str()) {
        (Some(who), "muted") => {
            let is_news = CURRENT_PILL_SNAPSHOT.lock().is_ok_and(|snapshot| snapshot.message.as_ref() != Some(&who));
            if is_news {
                publish_to_pill(app, |snapshot| if snapshot.state == "muted" { snapshot.set_message(&who) });
            }
        }
        (Some(who), "idle" | "unmuted") => reveal_about_muting(app, seen, "muted", Some(&who)),
        (None, "muted") => end_muted_pill(app),
        _ => {}
    }
}

/// The user has turned the sound back on. Says so for a moment, and then leaves by itself.
pub(crate) fn show_unmuted_pill(app: &AppHandle) {
    let _order = MUTED_PILL.lock().unwrap_or_else(|error| error.into_inner());
    let seen = SeenPill::now();
    if seen.state == "muted" {
        reveal_about_muting(app, seen, "unmuted", None);
    }
}

/// The pill at one moment. Whatever is shown after it stays: a dictation that fails at once is
/// over again soon, but its warning is still to be read.
struct SeenPill {
    generation: u64,
    is_active: bool,
    state: String,
}

impl SeenPill {
    fn now() -> Self {
        // In this order: whoever shows something counts first, and publishes last.
        let generation = REVEAL_GEN.load(Ordering::SeqCst);
        Self { generation, is_active: is_on_screen(), state: current_pill_state() }
    }

    /// The next generation, if the pill was free or about muting then, and is untouched since.
    fn claim(&self, reveals: &AtomicU64, about_muting: u64) -> Option<u64> {
        let was_free = self.state == "idle" && !self.is_active;
        let next = self.generation.wrapping_add(1);
        ((was_free || self.generation == about_muting)
            && reveals.compare_exchange(self.generation, next, Ordering::SeqCst, Ordering::SeqCst).is_ok())
        .then_some(next)
    }
}

fn reveal_about_muting(app: &AppHandle, seen: SeenPill, state: &str, message: Option<&str>) {
    // Counted under the lock that starts a dictation, so one that starts now always comes
    // after this and keeps the pill.
    let claim = || {
        with_state(app, None, |state| {
            let is_free = state.lifecycle.is_idle() && !state.has_more_to_show() && state.pill_owner(None) == super::queue::PillOwner::Mine;
            let generation = is_free.then(|| seen.claim(&REVEAL_GEN, MUTED_REVEAL.load(Ordering::SeqCst))).flatten()?;
            PILL_VISUALLY_ACTIVE.store(true, Ordering::SeqCst);
            Some(generation)
        })
    };
    let created = create_pill_if_needed(app);
    let Some(pill) = PillWindow::find(app) else {
        return;
    };
    if created {
        wait_for_pill_frontend(app, &pill);
    }
    let shown = shown_edge();
    let Some(generation) = claim() else { return };
    MUTED_REVEAL.store(generation, Ordering::SeqCst);
    let moved = next_pill_placement(app, &pill, None);
    reveal_pill(app, &pill, state, message, moved, shown, generation);
}

/// Returns false if something newer than `generation` is shown, which stays then.
fn leaves_the_screen(generation: u64) -> bool {
    if REVEAL_GEN.load(Ordering::SeqCst) != generation {
        return false;
    }
    PILL_VISUALLY_ACTIVE.store(false, Ordering::SeqCst);
    let leaves = REVEAL_GEN.load(Ordering::SeqCst) == generation;
    if !leaves {
        PILL_VISUALLY_ACTIVE.store(true, Ordering::SeqCst);
    }
    leaves
}

/// Another device ends its dictation whenever it likes, also in the very moment that one starts
/// here. So this only ever hides the pill that it has shown itself.
fn end_muted_pill(app: &AppHandle) {
    let shown = MUTED_REVEAL.load(Ordering::SeqCst);
    let generation = shown.wrapping_add(1);
    if REVEAL_GEN.compare_exchange(shown, generation, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return;
    }
    if !leaves_the_screen(generation) {
        return;
    }
    DEPARTURES.fetch_add(1, Ordering::SeqCst);
    publish_to_pill(app, |snapshot| {
        if REVEAL_GEN.load(Ordering::SeqCst) == generation {
            snapshot.set_state("idle", None);
        }
    });
    let Some(pill) = PillWindow::find(app).filter(|_| forget_buttons(generation)) else {
        return;
    };
    // From what is noted by now. A newer pill can have buttons already.
    #[cfg(target_os = "linux")]
    apply_linux_input_region(&pill);
    #[cfg(not(target_os = "linux"))]
    if clickable_rect().is_none() {
        super::pill_pointer::close(&pill);
        set_native_click_through(&pill, true);
    }
    #[cfg(target_os = "linux")]
    unmap_after_exit(app, generation);
}

/// Returns false if something newer than `generation` is shown, whose buttons these are then.
fn forget_buttons(generation: u64) -> bool {
    // A pill publishes itself under this lock before it says where its buttons are.
    let _published = CURRENT_PILL_SNAPSHOT.lock();
    let is_latest = REVEAL_GEN.load(Ordering::SeqCst) == generation;
    if let Some(mut input) = PILL_INPUT.lock().ok().filter(|_| is_latest) {
        *input = PillInput { interactive: false, rect: None };
    }
    is_latest
}

/// Hides the pill once its exit has played. The frontend passes the state it
/// dismissed, so a dictation that started in the meantime keeps its pill.
pub(crate) fn dismiss_pill(app: &AppHandle, expected_state: Option<&str>) {
    if expected_state == Some("unmuted") {
        // Nobody waits for this one to go, so a dictation can start in the same moment. Not on
        // the UI thread, which whoever holds the lock may be waiting for.
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let _order = MUTED_PILL.lock().unwrap_or_else(|error| error.into_inner());
            if current_pill_state() == "unmuted" {
                end_muted_pill(&app);
            }
        });
        return;
    }
    let current = current_pill_state();
    if expected_state.is_some_and(|expected| expected != current && current != "idle") {
        return;
    }
    hide_pill(app);
}

pub(crate) fn hide_pill(app: &AppHandle) {
    if app_keeps_pill(app, "idle") || is_overtaken(app) || keeps_newer_message(app) {
        return;
    }
    if with_state(app, false, |state| state.has_more_to_show() || state.pill_owner(None) == super::queue::PillOwner::Older && !state.is_returned(super::queue::current_run())) {
        settle_after_hiding(app);
        return;
    }
    if crate::is_dev_session() {
        app.emit("verenu:pill-state", serde_json::json!({"state": "idle"}))
            .ok();
        if PillWindow::find(app).is_none() {
            return;
        }
    }
    let Some(pill) = PillWindow::find(app) else {
        // The page that takes over from a native pill may be on its way. It must not show
        // what is over by then.
        PILL_VISUALLY_ACTIVE.store(false, Ordering::SeqCst);
        REVEAL_GEN.fetch_add(1, Ordering::SeqCst);
        publish_to_pill(app, |snapshot| snapshot.set_state("idle", None));
        return;
    };
    PILL_VISUALLY_ACTIVE.store(false, Ordering::SeqCst);
    DEPARTURES.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut input) = PILL_INPUT.lock() {
        input.rect = None;
    }
    let generation = REVEAL_GEN.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    // Again, because the pill can have been shown since the first time.
    leaves_the_screen(generation);
    #[cfg(target_os = "linux")]
    let was_idle = current_pill_state() == "idle";
    publish_to_pill(app, |snapshot| snapshot.set_state("idle", None));
    apply_pill_hit_testing(&pill, false);
    // Never hidden on Windows or macOS: hiding suspends the WebView2 renderer,
    // and the next state would be lost before it wakes up.
    #[cfg(target_os = "linux")]
    if was_idle {
        LINUX_PILL_MAPPED.store(false, Ordering::SeqCst);
        pill.hide();
    } else {
        unmap_after_exit(app, generation);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = generation;
}

#[cfg(target_os = "linux")]
fn unmap_after_exit(app: &AppHandle, generation: u64) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(LINUX_EXIT_ANIMATION_MS)).await;
        if REVEAL_GEN.load(Ordering::SeqCst) == generation {
            if let Some(pill) = PillWindow::find(&app) {
                LINUX_PILL_MAPPED.store(false, Ordering::SeqCst);
                pill.hide();
            }
        }
    });
}

/// The dismissed message or recording makes room for the older dictation.
fn settle_after_hiding(app: &AppHandle) {
    if with_state(app, false, |state| state.pill_owner(None) == super::queue::PillOwner::Older) && needs_an_answer(&current_pill_state()) {
        show_pill(app, "processing");
    } else {
        settle_pill(app);
    }
}

/// An older dictation that ends after a newer one leaves the newer one's message on screen.
fn keeps_newer_message(app: &AppHandle) -> bool {
    needs_an_answer(&current_pill_state())
        && with_state(app, false, |state| state.is_returned(super::queue::current_run()))
}

/// Ends a successful dictation with a short confirmation.
pub(super) fn show_done_pill(app: &AppHandle) {
    if app_keeps_pill(app, "done")
        || is_overtaken(app)
        || keeps_newer_message(app)
        || with_state(app, false, |state| state.has_more_to_show())
    {
        return;
    }
    if crate::is_dev_session() {
        app.emit("verenu:pill-state", serde_json::json!({"state": "done"}))
            .ok();
        return;
    }
    if PillWindow::find(app).is_none() {
        return;
    }
    update_pill_state(app, "done");
}

/// How long the preview is seen on its old edge before it leaves for the new one.
const PREVIEW_HEAD_START: std::time::Duration = std::time::Duration::from_millis(170);

/// Follows a new choice in Settings at once. A pill on screen moves there, also
/// in the middle of a dictation. Without one, a preview makes the trip.
pub(crate) fn preview_pill_edge(app: &AppHandle) {
    let state = current_pill_state();
    let busy = !matches!(state.as_str(), "idle" | "preview");
    if busy && is_on_screen() {
        replay_pill_state(app);
        return;
    }
    let idle = |then: &dyn Fn()| {
        app.try_state::<SharedState>().is_some_and(|state| {
            state.lock().is_ok_and(|mut guard| {
                guard.pill_placement_stale = true;
                let idle = guard.lifecycle.is_idle();
                if idle {
                    then();
                }
                idle
            })
        })
    };
    if busy || !idle(&|| ()) {
        return;
    }
    let created = create_pill_if_needed(app);
    let Some(pill) = PillWindow::find(app) else {
        return;
    };
    if created {
        wait_for_pill_frontend(app, &pill);
    }
    let chosen = configured_edge(app);
    if state == "preview" && is_on_screen() {
        // Already out from an earlier choice: it turns around and stays longer.
        publish_to_pill(app, |snapshot| {
            snapshot.set_edge(chosen.as_str());
            // Unless a dictation has just taken over the pill.
            if snapshot.state == "preview" {
                snapshot.set_state("preview", None);
            }
        });
        return;
    }
    let shown = shown_edge();
    let from = super::pill_flight::starting_edge(shown, chosen);
    // Counted under the same lock that starts a dictation, so a dictation that starts
    // now always comes after the preview and keeps the pill.
    let generation = std::cell::Cell::new(0);
    if !idle(&|| generation.set(next_reveal())) {
        return;
    }
    let moved = next_pill_placement(app, &pill, from);
    reveal_pill(app, &pill, "preview", None, moved, shown, generation.get());
    if from.is_some() {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(PREVIEW_HEAD_START).await;
            replay_pill_state(&app);
        });
    }
}

#[cfg(all(feature = "native-testing", debug_assertions, desktop))]
pub(crate) fn native_test_pill(
    app: &AppHandle,
    state: Option<&str>,
    message: Option<&str>,
    context: Option<&str>,
    point: Option<[f64; 2]>,
) -> Result<serde_json::Value, String> {
    if !crate::is_dev_session() {
        return Err("Native pill tests require an isolated dev session".into());
    }
    // Stands in for the window being dictated into, to pick the monitor.
    if let (Some([x, y]), Some(shared)) = (point, app.try_state::<SharedState>()) {
        if let Ok(mut guard) = shared.lock() {
            guard.target.display_point = Some(crate::core::window_geometry::DesktopPoint { x, y });
            guard.pill_placement_stale = true;
        }
    }
    if let Some(state) = state {
        if !matches!(
            state,
            "idle"
                | "recording"
                | "handsfree"
                | "processing"
                | "loading_local_model"
                | "done"
                | "preview"
                | "error"
                | "cancelled"
                | "interrupted"
                | "paste_failed"
                | "copied"
                | "clipboard_warning"
                | "muted"
                | "unmuted"
        ) {
            return Err("Unknown pill test state".into());
        }
        if state == "idle" {
            hide_pill(app);
        } else {
            show_native_pill_msg(app, state, message);
            if let Some(context) = context {
                publish_to_pill(app, |snapshot| snapshot.set_context(context, false));
            }
        }
    }
    let result = serde_json::json!({"state": current_pill_state()});
    #[cfg(target_os = "linux")]
    let result = {
        let mut result = result;
        if let Ok(input) = PILL_INPUT.lock() {
            result["interactive"] = input.interactive.into();
            result["rect"] = serde_json::json!(input.rect);
        }
        let (sender, receiver) = std::sync::mpsc::channel();
        let owner = app.clone();
        app.run_on_main_thread(move || {
            use gtk::prelude::GtkWindowExt;
            let icon = |label| owner.get_webview_window(label)
                .and_then(|window| window.gtk_window().ok())
                .and_then(|window| window.icon());
            let main = icon("main");
            let pill = icon("pill");
            let matches = match (main, pill) {
                (Some(main), Some(pill)) => main.width() == pill.width()
                    && main.height() == pill.height()
                    && main.read_pixel_bytes() == pill.read_pixel_bytes(),
                _ => false,
            };
            let _ = sender.send(serde_json::json!({
                "windowClass": gtk::glib::prgname().map(|name| name.to_string()),
                "matchesMain": matches,
            }));
        }).map_err(|error| error.to_string())?;
        result["appIcon"] = receiver.recv_timeout(std::time::Duration::from_secs(5))
            .map_err(|error| error.to_string())?;
        result
    };
    Ok(result)
}

pub(super) fn show_cancelled_pill(app: &AppHandle) {
    show_pill_msg(app, "cancelled", None);
}

pub(super) fn show_interrupted_pill(app: &AppHandle) {
    show_pill_msg(app, "interrupted", None);
}

pub(super) fn show_paste_failed_pill(app: &AppHandle) {
    if !is_overtaken(app) && super::start_stop_sounds_enabled(app) {
        crate::media::sound::play(crate::media::sound::SoundCue::Error);
    }
    show_pill_msg(app, "paste_failed", Some("Not pasted"));
}

pub(super) fn show_partial_paste_pill(app: &AppHandle) {
    show_pill_msg(app, "paste_failed", Some("Partly pasted"));
}

pub(crate) fn show_copied_pill(app: &AppHandle, msg: &str) {
    if current_app(app).is_some() {
        return;
    }
    if !is_overtaken(app) && super::start_stop_sounds_enabled(app) {
        crate::media::sound::play(crate::media::sound::SoundCue::Stop);
    }
    show_pill_msg(app, "copied", Some(msg));
}

pub(crate) fn emit_pill_stage(app: &AppHandle, stage: &str) {
    if is_overtaken(app) {
        return;
    }
    if crate::is_dev_session() {
        app.emit("verenu:pill-stage", stage).ok();
        return;
    }
    publish_to_pill(app, |snapshot| snapshot.set_stage(stage));
}

/// The dictation being worked on has to wait for a local model to load.
pub(crate) fn pill_model_loading(app: &AppHandle) {
    swap_working_state(app, "processing", "loading_local_model");
}

/// The model it waited for is in memory, so the work itself starts now.
pub(crate) fn pill_model_ready(app: &AppHandle) {
    swap_working_state(app, "loading_local_model", "processing");
}

/// Loading can end after the dictation was cancelled or replaced, so this never
/// touches a pill that has moved on.
fn swap_working_state(app: &AppHandle, from: &str, to: &str) {
    if crate::is_dev_session() {
        app.emit("verenu:pill-state", serde_json::json!({"state": to, "message": null}))
            .ok();
        return;
    }
    publish_to_pill(app, |snapshot| {
        snapshot.swap_state(from, to);
    });
}

pub(crate) fn emit_pill_context(app: &AppHandle, context: &str) {
    if is_overtaken(app) {
        return;
    }
    let label = current_app(app);
    let is_app = label.is_some();
    let context = label.as_deref().unwrap_or(context);
    if crate::is_dev_session() {
        app.emit("verenu:pill-context", context).ok();
        return;
    }
    publish_to_pill(app, |snapshot| snapshot.set_context(context, is_app));
}

pub(crate) fn emit_pill_cleanup(app: &AppHandle, cleanup: &str) {
    if !crate::is_dev_session() && !is_overtaken(app) {
        publish_to_pill(app, |snapshot| snapshot.set_cleanup(cleanup));
    }
}

/// The error pill offers Retry, which only exists for the user's own dictation.
fn error_state(app: &AppHandle) -> &'static str {
    if current_app(app).is_some() { "clipboard_warning" } else { "error" }
}

pub(super) async fn show_error_pill(app: &AppHandle, msg: &str) {
    log::error!("pipeline error: {msg}");
    reject_with_pill(app, msg);
}

pub(crate) fn show_clipboard_warning_pill(app: &AppHandle, msg: &str) {
    show_pill_msg(app, "clipboard_warning", Some(msg));
}

/// Advice, not a failure: the quiet notice pill, with no error sound or toast.
pub(super) fn show_hint_pill(app: &AppHandle, msg: &str) {
    show_pill_msg(app, "clipboard_warning", Some(msg));
}

pub(super) fn reject_with_pill(app: &AppHandle, msg: &str) {
    super::emit_error(app, msg);
    if !is_overtaken(app) && super::start_stop_sounds_enabled(app) {
        crate::media::sound::play(crate::media::sound::SoundCue::Error);
    }
    show_pill_msg(app, error_state(app), Some(msg));
}

/// A dictation that never started. There is no recording to retry, so this is a
/// notice and not the error pill.
pub(super) fn show_start_failure(app: &AppHandle, msg: &str) {
    super::emit_error(app, msg);
    if super::start_stop_sounds_enabled(app) {
        crate::media::sound::play(crate::media::sound::SoundCue::Error);
    }
    show_pill_msg(app, "clipboard_warning", Some(msg));
}

#[cfg(test)]
mod context_replay_tests {
    use super::{pill_interactivity_for_state, PillSnapshot};

    #[test]
    fn updates_from_two_threads_are_delivered_in_revision_order() {
        use super::publish;
        use std::sync::{mpsc, Arc, Mutex};
        use std::time::Duration;

        let snapshot = Arc::new(Mutex::new(PillSnapshot::default()));
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let first_snapshot = Arc::clone(&snapshot);
        let first_events = event_tx.clone();
        let first = std::thread::spawn(move || {
            publish(&first_snapshot, |s| s.set_state("recording", None), |s| {
                entered_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                first_events.send(s.revision).unwrap();
            });
        });
        entered_rx.recv().unwrap();
        let second = std::thread::spawn(move || {
            publish(&snapshot, |s| s.set_state("processing", None), |s| event_tx.send(s.revision).unwrap());
        });
        let premature = event_rx.recv_timeout(Duration::from_millis(100));
        release_tx.send(()).unwrap();
        first.join().unwrap();
        second.join().unwrap();
        assert!(premature.is_err(), "the newer update was sent before the older one");
        assert_eq!(event_rx.recv().unwrap(), 1);
        assert_eq!(event_rx.recv().unwrap(), 2);
    }

    #[test]
    fn a_reveal_that_was_overtaken_keeps_the_newer_state() {
        let late = super::Reveal { edge: Some(("left", Some(2.0))), context: Some(("Synthetic app".into(), true)), carried_ms: 7000, shown: "" };
        let mut hidden = PillSnapshot::default();
        hidden.set_state("idle", None);
        late.apply(&mut hidden, None);
        assert_eq!(hidden.carried_ms, 0);
        assert_eq!((hidden.state.as_str(), hidden.edge, hidden.context.as_deref()), ("idle", "left", None));

        // The newer state still needs the name that only the older reveal carried.
        let mut working = PillSnapshot::default();
        working.set_state("processing", None);
        late.apply(&mut working, None);
        assert_eq!((working.state.as_str(), working.context.as_deref()), ("processing", Some("Synthetic app")));

        let mut current = PillSnapshot::default();
        late.apply(&mut current, Some(("handsfree", None)));
        assert_eq!((current.state.as_str(), current.context_is_app), ("handsfree", true));
    }

    #[test]
    fn a_choice_made_while_the_pill_opens_is_not_taken_back() {
        let opening = super::Reveal { edge: Some(("bottom", None)), shown: "bottom", context: None, carried_ms: 0 };
        let mut snapshot = PillSnapshot::new();
        snapshot.set_edge("left");
        assert!(!opening.apply(&mut snapshot, Some(("recording", None))), "the window has to follow");
        assert_eq!((snapshot.edge, snapshot.state.as_str()), ("left", "recording"));

        // With no other choice, the pill opens where it was meant to.
        let elsewhere = super::Reveal { edge: Some(("top", None)), shown: "left", context: None, carried_ms: 0 };
        assert!(elsewhere.apply(&mut snapshot, Some(("recording", None))));
        assert_eq!(snapshot.edge, "top");
    }

    #[test]
    fn a_retry_does_not_begin_with_the_steps_that_failed() {
        let mut snapshot = PillSnapshot::new();
        let steps = |snapshot: &PillSnapshot| serde_json::to_value(&snapshot.steps).unwrap().as_array().unwrap().len();
        snapshot.set_state("processing", None);
        snapshot.steps.open(1);
        snapshot.swap_state("processing", "loading_local_model");
        snapshot.set_state("error", Some("Synthetic failure"));
        assert_eq!(steps(&snapshot), 1, "the error explains itself with them");
        snapshot.set_state("processing", None);
        assert_eq!(steps(&snapshot), 0);
    }

    #[test]
    fn a_new_edge_reaches_a_page_that_already_has_this_state() {
        let mut snapshot = PillSnapshot::new();
        snapshot.set_state("handsfree", None);
        let (revision, state_revision) = (snapshot.revision, snapshot.state_revision);
        snapshot.set_edge("left");
        assert!(snapshot.revision > revision);
        assert_eq!(snapshot.state_revision, state_revision, "the state itself did not change");
        let revision = snapshot.revision;
        snapshot.set_edge("left");
        assert_eq!(snapshot.revision, revision);
    }

    #[test]
    fn terminal_messages_do_not_outlive_their_state() {
        for state in ["error", "paste_failed", "copied", "clipboard_warning", "muted"] {
            let mut snapshot = PillSnapshot::default();
            snapshot.set_state(state, Some("Synthetic status"));
            assert_eq!(snapshot.message.as_deref(), Some("Synthetic status"));
            snapshot.set_state("idle", None);
            assert!(snapshot.message.is_none(), "stale message after {state}");
        }
    }

    #[test]
    fn the_muted_pill_only_takes_a_place_that_was_free_and_still_is() {
        use super::SeenPill;
        use std::sync::atomic::{AtomicU64, Ordering};
        let seen = |generation, is_active, state: &str| SeenPill { generation, is_active, state: state.into() };
        let reveals = AtomicU64::new(7);
        assert_eq!(seen(7, true, "idle").claim(&reveals, 3), None, "a warning is on its way");
        assert_eq!(seen(7, true, "error").claim(&reveals, 3), None);
        assert_eq!(seen(6, false, "idle").claim(&reveals, 3), None, "a dictation came and failed since");
        assert_eq!(seen(7, false, "idle").claim(&reveals, 3), Some(8));
        assert_eq!(seen(8, true, "muted").claim(&reveals, 8), Some(9), "from muted to unmuted");
        assert_eq!(seen(8, true, "muted").claim(&reveals, 8), None);
        assert_eq!(reveals.load(Ordering::SeqCst), 9);
    }

    #[test]
    fn another_name_does_not_show_the_muted_pill_again() {
        let mut snapshot = PillSnapshot::default();
        snapshot.set_state("muted", Some("Fold and Laptop requested mute"));
        let shown = snapshot.state_revision;
        snapshot.set_message("Fold requested mute");
        assert_eq!((snapshot.state.as_str(), snapshot.state_revision), ("muted", shown));
        assert_eq!((snapshot.message.as_deref(), snapshot.message_revision), (Some("Fold requested mute"), snapshot.revision));
    }

    #[test]
    fn snapshots_capture_repeated_states_and_independent_updates() {
        let mut snapshot = PillSnapshot::default();
        snapshot.set_state("processing", None);
        let first = snapshot.clone();
        snapshot.set_context("Browser: example.org", true);
        assert!(snapshot.context_is_app);
        snapshot.set_context("Synthetic context", false);
        assert!(!snapshot.context_is_app);
        snapshot.set_stage("cleaning");
        let updated = snapshot.clone();
        assert_eq!(updated.state_revision, first.state_revision);
        assert!(updated.context_revision > first.revision);
        assert!(updated.stage_revision > updated.context_revision);
        snapshot.set_state("processing", None);
        assert!(snapshot.state_revision > updated.revision);
        assert_eq!(snapshot.stage, Some("cleaning"));
        snapshot.set_state("error", Some("Synthetic status"));
        snapshot.set_state("error", None);
        assert_eq!(snapshot.message, None);
        assert_eq!(snapshot.stage, None);
        assert_eq!(snapshot.context, None);
    }

    #[test]
    fn passive_pills_reject_even_an_explicit_input_enable() {
        for state in [
            "idle",
            "recording",
            "preview",
            "unknown",
        ] {
            assert_eq!(
                pill_interactivity_for_state(state, true, Some(state)),
                Some(false),
                "{state}"
            );
            assert_eq!(
                pill_interactivity_for_state(state, true, None),
                Some(false),
                "{state}"
            );
        }
    }

    #[test]
    fn actionable_pills_open_input_only_when_the_frontend_requests_it() {
        for state in [
            "handsfree",
            "processing",
            "loading_local_model",
            "done",
            "error",
            "cancelled",
            "interrupted",
            "paste_failed",
            "copied",
            "clipboard_warning",
        ] {
            assert_eq!(
                pill_interactivity_for_state(state, true, Some(state)),
                Some(true),
                "{state}"
            );
            assert_eq!(
                pill_interactivity_for_state(state, false, Some(state)),
                Some(false),
                "{state}"
            );
        }
    }

    #[test]
    fn stale_enables_and_disables_do_not_override_a_new_pill_state() {
        assert_eq!(
            pill_interactivity_for_state("recording", true, Some("handsfree")),
            None
        );
        assert_eq!(
            pill_interactivity_for_state("handsfree", false, Some("recording")),
            None
        );
        assert_eq!(
            pill_interactivity_for_state("idle", true, Some("error")),
            None
        );
    }

    #[test]
    fn context_survives_local_model_loading_and_processing() {
        let mut snapshot = PillSnapshot::default();
        snapshot.set_state("recording", None);
        snapshot.context = Some("Synthetic context".to_string());
        for state in [
            "handsfree",
            "processing",
            "loading_local_model",
            "processing",
        ] {
            snapshot.set_state(state, None);
            assert_eq!(snapshot.context.as_deref(), Some("Synthetic context"));
        }
        let replay = snapshot.clone();
        assert_eq!(replay.state, "processing");
        assert_eq!(replay.context, snapshot.context);
    }

    #[test]
    fn loading_keeps_the_stage_and_never_revives_a_finished_dictation() {
        let mut snapshot = PillSnapshot::default();
        snapshot.set_state("processing", None);
        snapshot.set_stage("cleaning");
        assert!(snapshot.swap_state("processing", "loading_local_model"));
        assert_eq!(snapshot.stage, Some("cleaning"));
        assert!(snapshot.swap_state("loading_local_model", "processing"));
        assert_eq!((snapshot.state.as_str(), snapshot.stage), ("processing", Some("cleaning")));
        for state in ["idle", "cancelled", "recording", "error"] {
            snapshot.set_state(state, None);
            let revision = snapshot.revision;
            assert!(!snapshot.swap_state("loading_local_model", "processing"));
            assert_eq!((snapshot.state.as_str(), snapshot.revision), (state, revision));
        }
    }

    #[test]
    fn new_and_terminal_states_do_not_replay_a_previous_context() {
        for state in [
            "recording",
            "idle",
            "error",
            "cancelled",
            "interrupted",
            "paste_failed",
            "copied",
            "clipboard_warning",
        ] {
            let mut snapshot = PillSnapshot {
                state: "processing".to_string(),
                context: Some("Previous context".to_string()),
                ..Default::default()
            };
            snapshot.set_state(state, None);
            assert!(snapshot.context.is_none(), "stale context in {state}");
        }
    }

}

