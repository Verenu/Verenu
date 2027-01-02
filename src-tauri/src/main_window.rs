use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Listener, Manager, WebviewWindow};

const DESTROY_AFTER: Duration = Duration::from_secs(4);
const RECHECK: Duration = Duration::from_secs(2);
const FIRST_DRAW: Duration = Duration::from_millis(1500);
const FAILURE_WINDOW: Duration = Duration::from_secs(5);

static TURN: AtomicU64 = AtomicU64::new(0);
static DRAWN: AtomicBool = AtomicBool::new(false);
static LISTENING: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicBool = AtomicBool::new(false);
static WAITING: Mutex<Vec<(String, serde_json::Value)>> = Mutex::new(Vec::new());
static KEPT: Mutex<BTreeMap<String, serde_json::Value>> = Mutex::new(BTreeMap::new());
static MISSED: Mutex<Missed> = Mutex::new(Missed { failure: None, transcribed: false, storage_full: false });
static STAGE: Mutex<Stage> = Mutex::new(Stage { opening: false, leaving: false, wanted: false });
static FRAME: Mutex<Option<Frame>> = Mutex::new(None);

#[cfg_attr(not(lean_tray), allow(dead_code))]
struct Stage {
    opening: bool,
    leaving: bool,
    wanted: bool,
}

impl Stage {
    fn open(&mut self) -> bool {
        self.wanted |= self.leaving;
        !self.leaving && !std::mem::replace(&mut self.opening, true)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Missed {
    failure: Option<String>,
    transcribed: bool,
    storage_full: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
struct Frame {
    size: [u32; 2],
    at: [i32; 2],
    maximized: bool,
}

#[cfg(lean_tray)]
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Kept {
    waiting: Vec<(String, serde_json::Value)>,
    memory: BTreeMap<String, serde_json::Value>,
    missed: Missed,
    frame: Option<Frame>,
}

#[cfg(lean_tray)]
pub(crate) fn kept() -> Kept {
    Kept {
        waiting: lock(&WAITING).iter().map(|(event, payload)| (event.to_string(), payload.clone())).collect(),
        memory: lock(&KEPT).clone(),
        missed: lock(&MISSED).clone(),
        frame: *lock(&FRAME),
    }
}

#[cfg(lean_tray)]
pub(crate) fn restore_kept(kept: Kept) {
    *lock(&WAITING) = kept.waiting;
    *lock(&KEPT) = kept.memory;
    *lock(&MISSED) = kept.missed;
    *lock(&FRAME) = kept.frame;
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

pub(crate) fn page_is_gone(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_none()
}

pub(crate) fn is_hidden(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_none_or(|window| window.is_visible().is_ok_and(|visible| !visible))
}

pub(crate) fn tell(app: &AppHandle, event: &'static str, payload: impl Serialize) {
    let payload = serde_json::to_value(payload).unwrap_or_default();
    let mut waiting = lock(&WAITING);
    if LISTENING.load(Ordering::Acquire) {
        drop(waiting);
        let _ = app.emit(event, payload);
    } else {
        waiting.retain(|(name, _)| name != event);
        waiting.push((event.to_string(), payload));
    }
}

pub(crate) fn watch(app: &AppHandle) {
    static LAST_ERROR: Mutex<Option<(String, Instant)>> = Mutex::new(None);
    app.listen_any("verenu:error", |event| {
        *lock(&LAST_ERROR) = serde_json::from_str(event.payload()).ok().map(|text| (text, Instant::now()));
    });
    app.listen_any("verenu:pipeline-failed", |_| {
        let last = lock(&LAST_ERROR).take();
        if LISTENING.load(Ordering::Acquire) {
            return;
        }
        if let Some((text, at)) = last {
            if at.elapsed() < FAILURE_WINDOW {
                lock(&MISSED).failure = Some(text);
            }
        }
    });
    app.listen_any("verenu:transcribed", |_| {
        if !LISTENING.load(Ordering::Acquire) {
            let mut missed = lock(&MISSED);
            missed.failure = None;
            missed.transcribed = true;
        }
    });
    app.listen_any("verenu:storage-full", |_| {
        if !LISTENING.load(Ordering::Acquire) {
            lock(&MISSED).storage_full = true;
        }
    });
}

pub(crate) fn show(app: &AppHandle) {
    TURN.fetch_add(1, Ordering::AcqRel);
    if let Some(window) = app.get_webview_window("main") {
        reveal(&window);
        return;
    }
    if !lock(&STAGE).open() {
        return;
    }
    let app = app.clone();
    // Windows cannot build a window from inside one of its own event handlers.
    std::thread::spawn(move || {
        let window = build(&app);
        lock(&STAGE).opening = false;
        let window = match window {
            Ok(window) => window,
            Err(error) => {
                log::error!("could not open the main window: {error}");
                return;
            }
        };
        let begun = Instant::now();
        while !DRAWN.load(Ordering::Acquire) && begun.elapsed() < FIRST_DRAW {
            std::thread::sleep(Duration::from_millis(5));
        }
        reveal(&window);
    });
}

#[cfg(lean_tray)]
pub(crate) fn leave(app: &AppHandle) -> bool {
    let mut stage = lock(&STAGE);
    stage.leaving = !stage.opening && page_is_gone(app);
    stage.leaving
}

#[cfg(lean_tray)]
pub(crate) fn stay(app: &AppHandle) {
    let wanted = {
        let mut stage = lock(&STAGE);
        stage.leaving = false;
        std::mem::take(&mut stage.wanted)
    };
    if wanted {
        show(app);
    }
}

#[cfg(lean_tray)]
pub(crate) fn is_wanted() -> bool {
    lock(&STAGE).wanted
}

fn reveal(window: &WebviewWindow) {
    if window.is_minimized().unwrap_or(false) {
        window.unminimize().ok();
    }
    #[cfg(target_os = "macos")]
    {
        crate::system::mac_app::set_regular_activation_policy_on_main_thread(window.app_handle());
        crate::system::mac_app::activate_current_app_on_main_thread(window.app_handle());
    }
    window.show().ok();
    window.set_focus().ok();
}

fn build(app: &AppHandle) -> Result<WebviewWindow, String> {
    let mut config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == "main")
        .cloned()
        .ok_or("the main window has no configuration")?;
    config.focus = true;
    config.visible = false;
    DRAWN.store(false, Ordering::Release);
    #[cfg(target_os = "linux")]
    app.run_on_main_thread(crate::system::plain_theme::end).map_err(|error| error.to_string())?;
    let window = tauri::WebviewWindowBuilder::from_config(app, &config)
        .and_then(|builder| builder.build())
        .map_err(|error| error.to_string())?;
    if let Some(frame) = *lock(&FRAME) {
        restore(&window, frame);
    }
    let owner = window.clone();
    app.run_on_main_thread(move || configure(&owner)).map_err(|error| error.to_string())?;
    Ok(window)
}

pub(crate) fn configure(window: &WebviewWindow) {
    #[cfg(target_os = "linux")]
    {
        crate::system::linux_webview::configure_window(window);
        if let Err(error) = crate::system::linux_titlebar::enable(window) {
            log::error!("could not set up the title bar: {error}");
        }
    }
    #[cfg(target_os = "windows")]
    crate::system::windows_titlebar::enable(window, window.theme().ok());
    crate::apply_runtime_icons(window.app_handle(), window.theme().ok());
}

fn frame(window: &WebviewWindow) -> Option<Frame> {
    let (size, at) = (window.inner_size().ok()?, window.outer_position().ok()?);
    let maximized = window.is_maximized().unwrap_or(false);
    if window.is_minimized().unwrap_or(false) || size.width == 0 || size.height == 0 {
        return None;
    }
    let before = maximized.then(|| *lock(&FRAME)).flatten();
    Some(Frame {
        size: before.map_or([size.width, size.height], |frame| frame.size),
        at: before.map_or([at.x, at.y], |frame| frame.at),
        maximized,
    })
}

fn restore(window: &WebviewWindow, frame: Frame) {
    window.set_size(tauri::PhysicalSize::new(frame.size[0], frame.size[1])).ok();
    let reachable = window.available_monitors().is_ok_and(|monitors| {
        monitors.iter().any(|monitor| is_on(frame, *monitor.position(), *monitor.size()))
    });
    if reachable {
        window.set_position(tauri::PhysicalPosition::new(frame.at[0], frame.at[1])).ok();
    }
    if frame.maximized {
        window.maximize().ok();
    }
}

fn is_on(frame: Frame, at: tauri::PhysicalPosition<i32>, size: tauri::PhysicalSize<u32>) -> bool {
    let ([x, y], [width, _]) = (frame.at, frame.size);
    x + width as i32 > at.x && x < at.x + size.width as i32 && y >= at.y && y < at.y + size.height as i32
}

pub(crate) fn close(window: &tauri::Window) {
    let app = window.app_handle();
    if let Some(window) = app.get_webview_window("main") {
        if let Some(frame) = frame(&window) {
            *lock(&FRAME) = Some(frame);
        }
    }
    #[cfg(target_os = "macos")]
    crate::system::mac_app::set_accessory_activation_policy_on_main_thread(app);
    window.hide().ok();
    retire(app);
}

pub(crate) fn retire(app: &AppHandle) {
    let turn = TURN.fetch_add(1, Ordering::AcqRel) + 1;
    if crate::is_dev_session() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(DESTROY_AFTER).await;
        loop {
            if TURN.load(Ordering::Acquire) != turn {
                return;
            }
            if !needed(&app) {
                break;
            }
            tokio::time::sleep(RECHECK).await;
        }
        let owner = app.clone();
        let _ = app.run_on_main_thread(move || {
            let Some(window) = owner.get_webview_window("main") else { return };
            if TURN.load(Ordering::Acquire) != turn || window.is_visible().unwrap_or(true) {
                return;
            }
            LISTENING.store(false, Ordering::Release);
            #[cfg(target_os = "linux")]
            crate::system::linux_webview::end_page(&window);
            if let Err(error) = window.destroy() {
                log::warn!("could not destroy the hidden main window: {error}");
                return;
            }
            stop_what_the_page_started();
            log::info!("the main window and its page were closed");
            #[cfg(lean_tray)]
            crate::lean_tray::settle(&owner, crate::lean_tray::Occasion::Window);
        });
    });
}

fn stop_what_the_page_started() {
    crate::system::logger::end_log_streams();
    crate::system::diagnostics::set_profiler_enabled(false);
}

fn needed(app: &AppHandle) -> bool {
    BUSY.load(Ordering::Acquire)
        || crate::update_restart::has_unsaved_text()
        || crate::system::local_model_download_running(app)
}

pub(crate) fn drawn() {
    DRAWN.store(true, Ordering::Release);
}

#[tauri::command]
pub(crate) fn page_memory() -> BTreeMap<String, serde_json::Value> {
    lock(&KEPT).clone()
}

#[tauri::command]
pub(crate) fn keep_page_memory(key: String, value: serde_json::Value) {
    if value.is_null() {
        lock(&KEPT).remove(&key);
    } else {
        lock(&KEPT).insert(key, value);
    }
}

#[tauri::command]
pub(crate) fn set_page_busy(busy: bool) {
    BUSY.store(busy, Ordering::Release);
}

#[tauri::command]
pub(crate) fn page_listening(app: AppHandle) -> Missed {
    let waiting = {
        let mut waiting = lock(&WAITING);
        LISTENING.store(true, Ordering::Release);
        std::mem::take(&mut *waiting)
    };
    for (event, payload) in waiting {
        let _ = app.emit(&event, payload);
    }
    std::mem::take(&mut *lock(&MISSED))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measuring_ends_with_the_page_unless_it_was_told_to_go_on() {
        use crate::system::diagnostics::{set_profiler_enabled, set_profiling_recording, should_sample_resources, TEST_LOCK};
        let _guard = TEST_LOCK.lock().unwrap_or_else(|error| error.into_inner());
        set_profiler_enabled(true);
        stop_what_the_page_started();
        assert!(!should_sample_resources());

        set_profiler_enabled(true);
        set_profiling_recording(true);
        stop_what_the_page_started();
        assert!(should_sample_resources());
        set_profiling_recording(false);
    }

    #[test]
    fn a_window_asked_for_during_a_restart_waits_for_the_next_copy() {
        let mut stage = Stage { opening: false, leaving: false, wanted: false };
        assert!(stage.open());
        assert!(!stage.open(), "it is opening already");
        assert!(!stage.wanted);
        let mut stage = Stage { opening: false, leaving: true, wanted: false };
        assert!(!stage.open());
        assert!(stage.wanted && !stage.opening);
    }

    #[test]
    fn a_window_returns_only_to_a_monitor_that_still_shows_it() {
        let frame = Frame { size: [1320, 860], at: [2000, 100], maximized: false };
        let (left, right) = (tauri::PhysicalPosition::new(0, 0), tauri::PhysicalPosition::new(1920, 0));
        let size = tauri::PhysicalSize::new(1920, 1080);
        assert!(!is_on(frame, left, size));
        assert!(is_on(frame, right, size));
        assert!(is_on(Frame { at: [-1200, 0], ..frame }, left, size));
        assert!(!is_on(Frame { at: [-1320, 0], ..frame }, left, size));
        assert!(!is_on(Frame { at: [0, -40], ..frame }, left, size));
    }

    #[test]
    fn page_memory_drops_a_key_that_is_set_to_nothing() {
        keep_page_memory("test-key".into(), serde_json::json!({"page": "insights"}));
        assert_eq!(page_memory()["test-key"]["page"], "insights");
        keep_page_memory("test-key".into(), serde_json::Value::Null);
        assert!(!page_memory().contains_key("test-key"));
    }
}
