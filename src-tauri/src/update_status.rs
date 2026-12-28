//! Changes the database for a new version before the app itself starts, and
//! shows a small page when that takes a moment or fails.
//!
//! The page is an app of its own: no main window, tray, shortcuts or
//! dictation, because all of those need the database. When the change is done
//! the process starts again as the normal app.
use crate::data::{db, db_upgrade, store};
use crate::relaunch;
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{Manager, State};

const LABEL: &str = "update";
const TITLE: &str = "Updating Verenu";
/// A change that finishes within this time never opens a window.
const QUIET: Duration = Duration::from_millis(900);
/// Once the page is up it stays long enough to read.
const SHOWN_FOR: Duration = Duration::from_millis(1600);
/// How long the finished state stays before the app opens.
const DONE_FOR: Duration = Duration::from_millis(900);
/// The page asks to be shown when it is ready. Show it anyway after this.
const PAGE_DEADLINE: Duration = Duration::from_secs(8);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Stage {
    Working,
    Done,
    Failed,
    Restored,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    stage: Stage,
    progress: Option<db_upgrade::Progress>,
    /// The last start was cut off, so this one carries on.
    interrupted: bool,
    failure: Option<db_upgrade::Failure>,
    version: String,
    /// The AppImage this update replaced is still there to go back to.
    can_open_previous: bool,
}

struct Shared {
    snapshot: Mutex<Snapshot>,
    shown_at: Mutex<Option<Instant>>,
    done_at: Mutex<Option<Instant>>,
    path: PathBuf,
}

impl Shared {
    fn update(&self, change: impl FnOnce(&mut Snapshot)) {
        change(&mut self.snapshot.lock().unwrap_or_else(|error| error.into_inner()));
    }

    fn stage(&self) -> Stage {
        self.snapshot.lock().unwrap_or_else(|error| error.into_inner()).stage
    }

    fn finish(&self, result: Result<(), db_upgrade::Failure>) {
        if result.is_ok() {
            *self.done_at.lock().unwrap_or_else(|error| error.into_inner()) = Some(Instant::now());
        }
        self.update(|snapshot| match result {
            Ok(()) => snapshot.stage = Stage::Done,
            Err(failure) => {
                snapshot.stage = Stage::Failed;
                snapshot.failure = Some(failure);
            }
        });
    }
}

type Work = Arc<Shared>;

/// Returns the opened database when the change was quick, or `None` when there
/// was nothing to do. Does not return when the page was needed.
pub(crate) fn prepare_database(instance: impl Sized) -> Option<db::Db> {
    let folder = crate::app_data_dir();
    // While data is being deleted there is no database to open.
    if !matches!(crate::legal_deletion::marker_path(&folder).try_exists(), Ok(false)) {
        return None;
    }
    let path = crate::app_db_path();
    let need = db_upgrade::inspect(&path);
    if need == db_upgrade::Need::Nothing {
        return None;
    }
    let work = Arc::new(Shared {
        snapshot: Mutex::new(Snapshot {
            stage: Stage::Working,
            progress: None,
            interrupted: matches!(need, db_upgrade::Need::Change { interrupted: true, .. }),
            failure: None,
            version: crate::api::updater::current_package_version(),
            can_open_previous: previous_appimage().is_some(),
        }),
        shown_at: Mutex::new(None),
        done_at: Mutex::new(None),
        path,
    });
    match need {
        db_upgrade::Need::Newer => work.finish(Err(db_upgrade::newer())),
        db_upgrade::Need::Unreadable(detail) => work.finish(Err(db_upgrade::unreadable(&work.path, detail))),
        _ => {
            log::info!("changing the database for this version");
            let (sender, receiver) = mpsc::sync_channel(1);
            start(&work, Some(sender));
            if let Ok(Some(opened)) = receiver.recv_timeout(QUIET) {
                return Some(opened);
            }
        }
    }
    show_page(work);
    drop(instance);
    std::process::exit(0);
}

/// Runs the change on its own thread. `quick` gets the open database if it is
/// still waiting; otherwise the database is closed for the next start.
fn start(work: &Work, quick: Option<mpsc::SyncSender<Option<db::Db>>>) {
    let shared = work.clone();
    let reporter = work.clone();
    std::thread::spawn(move || {
        let result = db_upgrade::run(&shared.path, move |progress| reporter.update(|snapshot| snapshot.progress = Some(progress)));
        match result {
            Ok(opened) => {
                // Nobody waits any more once the page is up. Close it first, so
                // the next start finds the journal already put away.
                if let Some(Err(mpsc::SendError(unused))) = quick.map(|quick| quick.send(Some(opened))) {
                    drop(unused);
                }
                shared.finish(Ok(()));
            }
            Err(failure) => {
                shared.finish(Err(failure));
                if let Some(quick) = quick {
                    let _ = quick.send(None);
                }
            }
        }
    });
}

fn previous_appimage() -> Option<(PathBuf, PathBuf)> {
    #[cfg(target_os = "linux")]
    if let crate::system::linux_updater::Installation::AppImage { image } = crate::system::linux_updater::installation() {
        let mut previous = image.as_os_str().to_owned();
        previous.push(".previous");
        let previous = PathBuf::from(previous);
        return previous.is_file().then_some((image, previous));
    }
    None
}

#[tauri::command]
fn update_status(work: State<'_, Work>) -> Snapshot {
    work.snapshot.lock().unwrap_or_else(|error| error.into_inner()).clone()
}

#[tauri::command]
fn update_status_ready(window: tauri::WebviewWindow, work: State<'_, Work>) {
    reveal(&window, &work);
}

#[tauri::command]
fn update_status_retry(work: State<'_, Work>) {
    {
        let mut snapshot = work.snapshot.lock().unwrap_or_else(|error| error.into_inner());
        if !matches!(snapshot.stage, Stage::Failed | Stage::Restored) {
            return;
        }
        snapshot.stage = Stage::Working;
        snapshot.progress = None;
        snapshot.failure = None;
        snapshot.interrupted = false;
    }
    start(work.inner(), None);
}

#[tauri::command]
async fn update_status_restore(work: State<'_, Work>) -> Result<(), String> {
    if work.stage() != Stage::Failed {
        return Ok(());
    }
    let path = work.path.clone();
    tokio::task::spawn_blocking(move || db_upgrade::restore(&path)).await.map_err(|error| error.to_string())??;
    work.update(|snapshot| {
        snapshot.stage = Stage::Restored;
        snapshot.failure = None;
    });
    Ok(())
}

/// Keeps the damaged database on disk and starts with an empty one.
#[tauri::command]
async fn update_status_start_empty(app: tauri::AppHandle, work: State<'_, Work>) -> Result<(), String> {
    let damaged = {
        let snapshot = work.snapshot.lock().unwrap_or_else(|error| error.into_inner());
        snapshot.stage == Stage::Failed && snapshot.failure.as_ref().is_some_and(db_upgrade::Failure::is_damage)
    };
    if !damaged {
        return Err("This is only for data that cannot be read.".into());
    }
    let path = work.path.clone();
    tokio::task::spawn_blocking(move || db_upgrade::set_damaged_aside(&path)).await.map_err(|error| error.to_string())??;
    relaunch::request(&app, false);
    Ok(())
}

/// Puts the previous AppImage back in place and starts it.
#[tauri::command]
fn update_status_open_previous(app: tauri::AppHandle, work: State<'_, Work>) -> Result<(), String> {
    if work.stage() != Stage::Restored {
        return Err("The data has to be restored first.".into());
    }
    let (image, previous) = previous_appimage().ok_or("The previous version is no longer there.")?;
    std::fs::rename(previous, image).map_err(|error| format!("Could not put the previous version back: {error}"))?;
    // Going back was a choice, so the older version must not call it a failure.
    crate::update_restart::forget();
    relaunch::request(&app, false);
    Ok(())
}

#[tauri::command]
fn update_status_quit(app: tauri::AppHandle, work: State<'_, Work>) {
    if work.stage() != Stage::Working {
        app.exit(0);
    }
}

fn reveal(window: &tauri::WebviewWindow, work: &Work) {
    {
        let mut shown_at = work.shown_at.lock().unwrap_or_else(|error| error.into_inner());
        if shown_at.is_some() || work.stage() == Stage::Done {
            return;
        }
        *shown_at = Some(Instant::now());
    }
    if !crate::update_restart::should_start_quietly() {
        window.show().ok();
        window.set_focus().ok();
        return;
    }
    #[cfg(target_os = "linux")]
    if crate::core::hyprland::session_available() {
        crate::core::hyprland::hold_quiet_window(TITLE, None);
        window.show().ok();
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(2));
            crate::core::hyprland::release_quiet_window();
        });
        return;
    }
    crate::update_restart::show_without_focus(window);
}

/// When to leave the page, given when it was shown and when the work ended.
fn may_leave(shown_at: Option<Instant>, done_at: Option<Instant>, now: Instant) -> bool {
    done_at.is_some_and(|done| shown_at.is_none_or(|shown| now >= (shown + SHOWN_FOR).max(done + DONE_FOR)))
}

fn show_page(work: Work) {
    let mut context = crate::app_context();
    context.config_mut().app.windows.clear();
    let setup_work = work.clone();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .manage(work.clone())
        .setup(move |app| {
            // For the theme. A page with default colors is better than none.
            if let Ok(settings) = store::SettingsHandle::open(app.handle()) {
                app.manage(settings);
            }
            let window = tauri::WebviewWindowBuilder::new(app, LABEL, tauri::WebviewUrl::App("update.html".into()))
                .title(TITLE)
                .inner_size(480.0, 400.0)
                .resizable(false)
                .maximizable(false)
                .decorations(false)
                .center()
                .visible(false)
                .focused(!cfg!(windows) || !crate::update_restart::should_start_quietly())
                .build()?;
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                let started = Instant::now();
                loop {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    let shown_at = *setup_work.shown_at.lock().unwrap_or_else(|error| error.into_inner());
                    let done_at = *setup_work.done_at.lock().unwrap_or_else(|error| error.into_inner());
                    if may_leave(shown_at, done_at, Instant::now()) {
                        let quiet = crate::update_restart::should_start_quietly();
                        relaunch::request(&handle, quiet);
                        return;
                    }
                    if shown_at.is_none() && started.elapsed() > PAGE_DEADLINE {
                        reveal(&window, &setup_work);
                    }
                }
            });
            Ok(())
        })
        .on_window_event(move |_, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if work.stage() == Stage::Working {
                    api.prevent_close();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            update_status,
            update_status_ready,
            update_status_retry,
            update_status_restore,
            update_status_start_empty,
            update_status_open_previous,
            update_status_quit,
            crate::commands::get_setting,
            crate::system::omarchy_theme::get_omarchy_theme,
        ])
        .build(context);
    match app {
        Ok(app) => app.run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                relaunch::finish(app);
            }
        }),
        Err(error) => crate::fatal_startup_error(&format!("could not show the update page: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_nobody_saw_is_left_at_once() {
        let now = Instant::now();
        assert!(may_leave(None, Some(now), now));
        assert!(!may_leave(None, None, now));
    }

    #[test]
    fn a_visible_page_never_flashes() {
        let now = Instant::now();
        assert!(!may_leave(Some(now), Some(now), now + SHOWN_FOR - Duration::from_millis(1)));
        assert!(may_leave(Some(now), Some(now), now + SHOWN_FOR));
        let late = now + Duration::from_secs(60);
        assert!(!may_leave(Some(now), Some(late), late));
        assert!(may_leave(Some(now), Some(late), late + DONE_FOR));
    }
}
