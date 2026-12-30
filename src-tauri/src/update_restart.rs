//! Restarts Verenu into an installed update: waits until nothing would be
//! lost, remembers how the window was, and brings it back that way.
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

const FILE: &str = "update-restart.json";
const EVENT: &str = "verenu:update-restart";
const CHECK_EVERY: Duration = Duration::from_millis(250);
/// A paste can still be giving the clipboard back after the dictation ended.
const SETTLE: Duration = Duration::from_millis(1500);
/// Long enough to read "Restarting" and see it is on purpose.
const ANNOUNCE: Duration = Duration::from_millis(900);
/// After this long the desktop has moved on, so the window comes back quietly.
const FOCUS_VALID: i64 = 30;
const WINDOW_VALID: i64 = 60 * 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Phase {
    #[default]
    None,
    Dictation,
    Download,
    Unsaved,
    Restarting,
}

#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct Status {
    phase: Phase,
    version: String,
}

static STATUS: Mutex<Status> = Mutex::new(Status { phase: Phase::None, version: String::new() });
static UNSAVED: AtomicBool = AtomicBool::new(false);
static CONFIRMED: AtomicBool = AtomicBool::new(false);
static NOT_INSTALLED: Mutex<Option<String>> = Mutex::new(None);
static WINDOW: Mutex<Option<WindowState>> = Mutex::new(None);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct WindowState {
    pub hidden: bool,
    pub focused: bool,
    pub minimized: bool,
    pub maximized: bool,
    pub workspace: Option<i32>,
    /// x, y, width, height. Desktop pixels on Hyprland, physical ones elsewhere.
    pub area: Option<[i32; 4]>,
    saved_at: i64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Marker {
    version: String,
    window: WindowState,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

fn set_phase(app: &AppHandle, phase: Phase) {
    let status = {
        let mut status = lock(&STATUS);
        if status.phase == phase {
            return;
        }
        status.phase = phase;
        status.clone()
    };
    log::info!("update restart: {phase:?}");
    let _ = app.emit(EVENT, status);
}

/// What has to finish first. Dictation always does; the rest can be overruled.
fn waiting_for(app: &AppHandle, last_busy: &mut Option<Instant>) -> Option<Phase> {
    if crate::pipeline::is_dictating(app) {
        *last_busy = Some(Instant::now());
        return Some(Phase::Dictation);
    }
    if last_busy.is_some_and(|at| at.elapsed() < SETTLE) {
        return Some(Phase::Dictation);
    }
    if CONFIRMED.load(Ordering::Acquire) {
        return None;
    }
    if UNSAVED.load(Ordering::Acquire) {
        return Some(Phase::Unsaved);
    }
    if crate::system::local_model_download_running(app) {
        return Some(Phase::Download);
    }
    None
}

/// Restarts as soon as nothing would be lost. `version` is the installed one.
pub(crate) fn schedule(app: &AppHandle, version: String) {
    static RUNNING: AtomicBool = AtomicBool::new(false);
    lock(&STATUS).version = version.clone();
    if RUNNING.swap(true, Ordering::AcqRel) {
        return;
    }
    CONFIRMED.store(false, Ordering::Release);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // A dictation that ended just before the install finished may still paste.
        let mut last_busy = Some(Instant::now());
        let mut asked = false;
        loop {
            if let Some(phase) = waiting_for(&app, &mut last_busy) {
                if phase != Phase::Dictation || crate::pipeline::is_dictating(&app) {
                    set_phase(&app, phase);
                }
                if phase == Phase::Unsaved && !asked && crate::main_window::is_hidden(&app) {
                    asked = true;
                    crate::system::notify::notify_update_waiting(&app);
                }
                tokio::time::sleep(CHECK_EVERY).await;
                continue;
            }
            // From here no dictation can start, so none can be cut off.
            if !crate::pipeline::hold_new_dictations(&app) {
                continue;
            }
            set_phase(&app, Phase::Restarting);
            tokio::time::sleep(ANNOUNCE).await;
            if UNSAVED.load(Ordering::Acquire) && !CONFIRMED.load(Ordering::Acquire) {
                crate::pipeline::allow_new_dictations(&app);
                continue;
            }
            let window = tokio::task::spawn_blocking({
                let app = app.clone();
                move || window_state(&app)
            })
            .await
            .unwrap_or_default();
            let quiet = !window.focused;
            let version = lock(&STATUS).version.clone();
            if let Err(error) = write_marker(&Marker { version, window }) {
                log::warn!("update restart: could not remember the window: {error}");
            }
            crate::relaunch::request(&app, quiet);
            return;
        }
    });
}

#[tauri::command]
pub(crate) fn get_update_restart() -> Status {
    lock(&STATUS).clone()
}

/// The page reports whether something typed in it would be lost.
#[tauri::command]
pub(crate) fn set_unsaved_text(unsaved: bool) {
    UNSAVED.store(unsaved, Ordering::Release);
}

/// The user chose to restart without saving or finishing a download.
#[tauri::command]
pub(crate) fn restart_for_update() {
    CONFIRMED.store(true, Ordering::Release);
}

/// The version an update should have brought, when this is still another one.
#[tauri::command]
pub(crate) fn get_failed_update() -> Option<String> {
    let failed = lock(&NOT_INSTALLED).clone();
    if failed.is_some() {
        forget();
    }
    failed
}

/// An installed update restarts Verenu by itself.
#[cfg(target_os = "linux")]
pub(crate) fn is_pending() -> bool {
    lock(&STATUS).phase != Phase::None || !lock(&STATUS).version.is_empty()
}

/// The user has read it, so the next page does not show it again.
#[tauri::command]
pub(crate) fn dismiss_failed_update() {
    *lock(&NOT_INSTALLED) = None;
}

pub(crate) fn has_unsaved_text() -> bool {
    UNSAVED.load(Ordering::Acquire)
}

fn window_state(app: &AppHandle) -> WindowState {
    let saved_at = chrono::Utc::now().timestamp();
    let Some(window) = app.get_webview_window("main") else {
        return WindowState { hidden: true, saved_at, ..Default::default() };
    };
    let mut state = WindowState {
        hidden: !window.is_visible().unwrap_or(true),
        focused: window.is_focused().unwrap_or(false),
        minimized: window.is_minimized().unwrap_or(false),
        maximized: window.is_maximized().unwrap_or(false),
        saved_at,
        ..Default::default()
    };
    if state.hidden {
        return state;
    }
    #[cfg(target_os = "linux")]
    if let Some(shown) = crate::core::hyprland::main_window() {
        state.workspace = Some(shown.workspace.id);
        state.area = shown.floating.then_some([shown.at[0], shown.at[1], shown.size[0], shown.size[1]]);
        return state;
    }
    if let (Ok(at), Ok(size)) = (window.outer_position(), window.inner_size()) {
        if size.width > 0 && size.height > 0 {
            state.area = Some([at.x, at.y, size.width as i32, size.height as i32]);
        }
    }
    state
}

fn marker_path() -> std::path::PathBuf {
    crate::app_data_dir().join(FILE)
}

fn write_marker(marker: &Marker) -> Result<(), String> {
    let path = marker_path();
    let staged = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec(marker).map_err(|error| error.to_string())?;
    std::fs::write(&staged, bytes).and_then(|()| std::fs::rename(&staged, &path)).map_err(|error| error.to_string())
}

fn parse_marker(bytes: &[u8], current: &str, now: i64) -> (Option<WindowState>, Option<String>) {
    let Ok(marker) = serde_json::from_slice::<Marker>(bytes) else { return (None, None) };
    let failed = (!crate::api::updater::same_version(&marker.version, current)).then_some(marker.version);
    let mut window = marker.window;
    let age = now - window.saved_at;
    if !(0..WINDOW_VALID).contains(&age) {
        return (None, failed);
    }
    window.focused &= age < FOCUS_VALID;
    (Some(window), failed)
}

/// Whether this start follows an update of a window the user was not using.
/// Leaves the note in place for the start that shows the main window.
pub(crate) fn should_start_quietly() -> bool {
    let Ok(bytes) = std::fs::read(marker_path()) else { return false };
    parse_marker(&bytes, "", chrono::Utc::now().timestamp()).0.is_some_and(|window| window.hidden || !window.focused)
}

/// For an update that goes in without the usual restart. If it did not, the
/// next start can say so. The user opens Verenu then, so it opens normally.
#[cfg(windows)]
pub(crate) fn note_pending_install() {
    let version = lock(&STATUS).version.clone();
    if let Err(error) = write_marker(&Marker { version, window: WindowState::default() }) {
        log::warn!("update restart: could not leave a note: {error}");
    }
}

/// The user opened Verenu while the update went in, so the next start shows
/// the window as usual, even if it was hidden before.
#[cfg(windows)]
pub(crate) fn open_normally() {
    let Some(marker) = std::fs::read(marker_path()).ok().and_then(|bytes| without_window(&bytes)) else { return };
    let _ = write_marker(&marker);
}

fn without_window(bytes: &[u8]) -> Option<Marker> {
    let marker = serde_json::from_slice::<Marker>(bytes).ok()?;
    Some(Marker { window: WindowState::default(), ..marker })
}

/// Drops the note, so the next start is an ordinary one.
pub(crate) fn forget() {
    let _ = std::fs::remove_file(marker_path());
}

/// Reads the note the previous version left. A failed update stays noted until
/// the page has asked for it, as another launch may take over before that.
pub(crate) fn take_marker() {
    let path = marker_path();
    let Ok(bytes) = std::fs::read(&path) else { return };
    let current = crate::api::updater::current_package_version();
    let (window, failed) = parse_marker(&bytes, &current, chrono::Utc::now().timestamp());
    let kept = failed.as_ref().and_then(|_| without_window(&bytes)).is_some_and(|marker| write_marker(&marker).is_ok());
    if !kept {
        let _ = std::fs::remove_file(&path);
    }
    if let Some(version) = &failed {
        log::warn!("update to {version} did not install; still running {current}");
    }
    *lock(&WINDOW) = window;
    *lock(&NOT_INSTALLED) = failed;
}

#[cfg(windows)]
pub(crate) fn starts_without_focus() -> bool {
    lock(&WINDOW).as_ref().is_some_and(|window| window.hidden || !window.focused)
}

/// Shows the main window at launch, or brings it back as it was before an update.
pub(crate) fn show_after_start(app: &AppHandle) {
    let Some(state) = lock(&WINDOW).take() else {
        crate::show_main_window(app);
        return;
    };
    if state.hidden || crate::is_dev_session() {
        log::info!("update restart: staying in the tray");
        crate::main_window::retire(app);
        return;
    }
    let Some(window) = app.get_webview_window("main") else { return };
    #[cfg(target_os = "linux")]
    if state.workspace.is_some() && crate::core::hyprland::session_available() {
        crate::core::hyprland::show_where_it_was(&window, &state);
        return;
    }
    if state.maximized {
        if state.focused {
            window.maximize().ok();
        }
    } else if let Some([x, y, width, height]) = state.area {
        // A monitor may be gone since.
        let reachable = window.available_monitors().is_ok_and(|monitors| {
            monitors.iter().any(|monitor| {
                let (at, size) = (monitor.position(), monitor.size());
                x + width > at.x && x < at.x + size.width as i32 && y >= at.y && y < at.y + size.height as i32
            })
        });
        window.set_size(tauri::PhysicalSize::new(width.max(1) as u32, height.max(1) as u32)).ok();
        if reachable {
            window.set_position(tauri::PhysicalPosition::new(x, y)).ok();
        }
    }
    if state.focused {
        crate::show_main_window(app);
        return;
    }
    show_without_focus(&window);
    if state.minimized {
        window.minimize().ok();
    } else if state.maximized {
        maximize_without_focus(&window);
    }
}

/// Windows always activates a window it maximizes.
fn maximize_without_focus(window: &tauri::WebviewWindow) {
    #[cfg(windows)]
    let used_before = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    window.maximize().ok();
    #[cfg(windows)]
    {
        // Answered by the window's own thread, so it has been maximized by now.
        let _ = window.is_maximized();
        if !used_before.is_invalid() {
            let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(used_before) };
        }
    }
}

/// On Windows the window has to be created with `focused(false)` for this.
pub(crate) fn show_without_focus(window: &tauri::WebviewWindow) {
    // Without this a Mac shows no Dock icon until the window is clicked.
    #[cfg(target_os = "macos")]
    crate::system::mac_app::set_regular_activation_policy_on_main_thread(window.app_handle());
    window.show().ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(version: &str, window: WindowState) -> Vec<u8> {
        serde_json::to_vec(&Marker { version: version.into(), window }).unwrap()
    }

    #[test]
    fn a_successful_update_restores_the_window_it_left() {
        let window = WindowState { focused: true, workspace: Some(3), saved_at: 1000, ..Default::default() };
        assert_eq!(parse_marker(&marker("0.22.0", window.clone()), "0.22.0", 1010), (Some(window), None));
    }

    #[test]
    fn focus_is_not_taken_back_after_a_long_restart() {
        let window = WindowState { focused: true, saved_at: 1000, ..Default::default() };
        let (window, _) = parse_marker(&marker("0.22.0", window), "0.22.0", 1000 + FOCUS_VALID);
        assert!(!window.unwrap().focused);
    }

    #[test]
    fn a_version_that_did_not_change_is_reported() {
        let window = WindowState { hidden: true, saved_at: 1000, ..Default::default() };
        let (window, failed) = parse_marker(&marker("0.22.0", window), "0.21.0", 1010);
        assert!(window.unwrap().hidden);
        assert_eq!(failed.as_deref(), Some("0.22.0"));
    }

    #[test]
    fn opening_verenu_by_hand_drops_the_window_but_not_the_version() {
        let window = WindowState { hidden: true, saved_at: 1000, ..Default::default() };
        let opened = serde_json::to_vec(&without_window(&marker("0.22.0", window)).unwrap()).unwrap();
        assert_eq!(parse_marker(&opened, "0.22.0", 1_800_000_000), (None, None));
        assert_eq!(parse_marker(&opened, "0.21.0", 1_800_000_000), (None, Some("0.22.0".into())));
    }

    #[test]
    fn an_old_or_broken_note_changes_nothing() {
        let window = WindowState { hidden: true, saved_at: 1000, ..Default::default() };
        assert_eq!(parse_marker(&marker("0.22.0", window), "0.22.0", 1000 + WINDOW_VALID), (None, None));
        assert_eq!(parse_marker(b"{", "0.22.0", 1000), (None, None));
    }
}
