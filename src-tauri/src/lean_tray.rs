//! Gives back the memory of a closed window.
//!
//! A web page leaves a lot behind in the process that showed it: the browser engine
//! with its hundred libraries, its caches, and a network process. None of it can be
//! unloaded again. So once the window is closed and Verenu has nothing to do, it turns
//! into a fresh copy of itself (`exec`) that goes straight to the tray and never loads
//! the engine. The next window loads it, as at any start.
//!
//! The same happens after dictations, once the user has left the computer alone for a
//! while. The engine that detects speech leaves thousands of small blocks all over the
//! heap, which keep the memory between them from going back to the system.
//!
//! What only lives in memory travels along in an unnamed file that is never on disk.
use serde::{Deserialize, Serialize};
use std::os::fd::{FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::AppHandle;

#[cfg_attr(target_os = "linux", path = "lean_tray/linux.rs")]
#[cfg_attr(target_os = "macos", path = "lean_tray/macos.rs")]
mod system;

const VARIABLE: &str = "VERENU_LEAN_TRAY";
/// What left memory behind.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Occasion {
    /// A page and its engine, close to 200 MB.
    Window,
    /// The speech detector's engine and the audio, about 15 MB in many small gaps.
    Dictation,
}

impl Occasion {
    /// Nothing may happen for this long. A window that opens again soon keeps its engine,
    /// and dictations often come in groups.
    fn quiet(self) -> Duration {
        Duration::from_secs(if self == Self::Window { 12 } else { 120 })
    }

    /// The shortcuts do not work while the next copy starts, for about half a second. So
    /// it starts when nobody has used the keyboard or mouse for this long. After every
    /// group of dictations that has to be a real break, or a shortcut would get lost now
    /// and then.
    fn pause(self) -> Duration {
        Duration::from_secs(if self == Self::Window { 5 } else { 60 })
    }
}

const CHECK_EVERY: Duration = Duration::from_secs(2);

/// What the next copy continues with.
#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Luggage {
    window: crate::main_window::Kept,
    /// The user asked for the window while the copy before was ending.
    open_window: bool,
    checks: crate::background_checks::Kept,
    access: Vec<crate::app_access::Kept>,
    agents: Option<crate::agent_api::Kept>,
    diagnostics: crate::system::diagnostics::Kept,
    dictations: Vec<crate::system::dictation_records::DictationRecord>,
    models: Vec<crate::model_performance::ModelPerformance>,
    only_wav: Vec<String>,
    sensitivity: u8,
}

/// The lock and the socket that make this the one running Verenu.
static INSTANCE: Mutex<Option<[OwnedFd; 2]>> = Mutex::new(None);
static ARRIVED: OnceLock<Mutex<Luggage>> = OnceLock::new();
static PACKED: AtomicI32 = AtomicI32::new(-1);

/// Whether this copy continues an earlier one, so it is not a launch.
pub(crate) fn is_continuation() -> bool {
    ARRIVED.get().is_some()
}

/// Whether the process is about to turn into its next copy.
pub(crate) fn is_leaving() -> bool {
    PACKED.load(Ordering::Acquire) >= 0
}

/// Whether a recording ran in this copy.
static RECORDED: AtomicBool = AtomicBool::new(false);

pub(crate) fn recorded() {
    RECORDED.store(true, Ordering::Release);
}

/// Called regularly while nothing goes on.
pub(crate) fn after_dictations(app: &AppHandle) {
    if RECORDED.load(Ordering::Acquire) && crate::main_window::page_is_gone(app) {
        settle(app, Occasion::Dictation);
    }
}

/// Reads what the copy before left. Runs before any thread starts.
pub(crate) fn arrive() {
    system::started();
    let Some(value) = std::env::var_os(VARIABLE) else { return };
    std::env::remove_var(VARIABLE);
    let mut numbers = value.to_str().unwrap_or_default().split(',').map_while(|value| value.parse::<RawFd>().ok()).filter(|number| *number > 2);
    let Some(number) = numbers.next() else { return };
    let Some(text) = system::load(number) else { return };
    if let (Some(lock), Some(listener)) = (numbers.next(), numbers.next()) {
        // A program started from here must not hold on to them.
        let files = [lock, listener].map(|number| unsafe {
            libc::fcntl(number, libc::F_SETFD, libc::FD_CLOEXEC);
            OwnedFd::from_raw_fd(number)
        });
        *INSTANCE.lock().unwrap_or_else(|error| error.into_inner()) = Some(files);
    }
    let luggage: Luggage = match text.map_err(|error| error.to_string()).and_then(|text| serde_json::from_slice(&text).map_err(|error| error.to_string())) {
        Ok(luggage) => luggage,
        Err(error) => {
            eprintln!("Verenu could not read what the copy before left: {error}");
            Luggage::default()
        }
    };
    // Nor may it hold on to the port for other apps, which only starts to be served later.
    if let Some(agents) = &luggage.agents {
        agents.keep_from_children();
    }
    let _ = ARRIVED.set(Mutex::new(luggage));
}

fn take<T: Default>(part: impl FnOnce(&mut Luggage) -> &mut T) -> T {
    ARRIVED.get().map(|luggage| std::mem::take(part(&mut luggage.lock().unwrap_or_else(|error| error.into_inner())))).unwrap_or_default()
}

/// Puts back what belongs to modules that need nothing else.
pub(crate) fn unpack(state: &crate::pipeline::SharedState) {
    if !is_continuation() {
        return;
    }
    crate::main_window::restore_kept(take(|luggage| &mut luggage.window));
    crate::background_checks::restore_kept(take(|luggage| &mut luggage.checks));
    crate::system::diagnostics::restore_kept(take(|luggage| &mut luggage.diagnostics));
    take(|luggage| &mut luggage.dictations).into_iter().for_each(crate::system::dictation_records::push);
    crate::model_performance::restore(take(|luggage| &mut luggage.models));
    crate::api::upload::restore_only_wav(take(|luggage| &mut luggage.only_wav));
    if let Ok(mut state) = state.lock() {
        state.adaptive_sensitivity_level = take(|luggage| &mut luggage.sensitivity);
    }
}

/// Whether the user is waiting for the window. Only true once.
pub(crate) fn opens_window() -> bool {
    take(|luggage| &mut luggage.open_window)
}

/// Apps that may use Verenu for a while only.
pub(crate) fn access() -> Vec<crate::app_access::Kept> {
    take(|luggage| &mut luggage.access)
}

/// The same address and secret as before, so apps that dictate through Verenu see no change.
pub(crate) fn agents() -> Option<crate::agent_api::Kept> {
    take(|luggage| &mut luggage.agents)
}

pub(crate) fn instance() -> Option<[OwnedFd; 2]> {
    INSTANCE.lock().unwrap_or_else(|error| error.into_inner()).take()
}

/// Called when a window and its page are gone, and now and then after a dictation.
pub(crate) fn settle(app: &AppHandle, occasion: Occasion) {
    /// The newest wait, and whether it still goes on.
    static TURN: AtomicU64 = AtomicU64::new(0);
    static WAITING: AtomicBool = AtomicBool::new(false);
    if crate::is_dev_session() {
        return;
    }
    // A closed window does not wait for the long break after a dictation.
    if WAITING.swap(true, Ordering::AcqRel) && occasion == Occasion::Dictation {
        return;
    }
    let turn = TURN.fetch_add(1, Ordering::AcqRel) + 1;
    let is_newest = move || TURN.load(Ordering::Acquire) == turn;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut quiet = Duration::ZERO;
        loop {
            tokio::time::sleep(CHECK_EVERY).await;
            if !is_newest() {
                return;
            }
            // The next window starts this again when it closes.
            if !crate::main_window::page_is_gone(&app) || system::executable().is_none() {
                break;
            }
            quiet = if nothing_would_be_lost(&app) { quiet + CHECK_EVERY } else { Duration::ZERO };
            if quiet < occasion.quiet() {
                continue;
            }
            let owner = app.clone();
            let paused = tokio::task::spawn_blocking(move || {
                let goes_on = || is_newest() && crate::main_window::page_is_gone(&owner);
                crate::core::input_activity::wait_for_pause(occasion.pause(), goes_on)
            });
            let paused = paused.await.unwrap_or(false);
            if !is_newest() {
                return;
            }
            // Where nobody can tell, only the memory of a window is worth the risk.
            if occasion == Occasion::Dictation && !paused {
                quiet = Duration::ZERO;
                continue;
            }
            match depart(&app) {
                Ok(true) => return,
                Ok(false) => quiet = Duration::ZERO,
                Err(error) => {
                    log::warn!("Verenu stays as it is, with the memory of its window: {error}");
                    break;
                }
            }
        }
        // A newer wait may have begun just now.
        if is_newest() {
            WAITING.store(false, Ordering::Release);
        }
    });
}

/// Ends this copy, unless something began in the meantime. From here on nothing that the
/// user or another program starts is taken on and then forgotten: it waits for the next copy.
fn depart(app: &AppHandle) -> std::io::Result<bool> {
    // An update can have replaced the program while Verenu waited for a quiet moment.
    if system::executable().is_none() {
        return Ok(false);
    }
    type Hold = (fn(&AppHandle) -> bool, fn(&AppHandle));
    let holds: [Hold; 6] = [
        (crate::instance_handoff::pause, crate::instance_handoff::resume),
        (crate::main_window::leave, crate::main_window::stay),
        (|_| crate::media::sound::refuse_remote_mutes(), |_| crate::media::sound::allow_remote_mutes()),
        (crate::agent_api::stop_asking, crate::agent_api::ask_again),
        (|app| nothing_would_be_lost(app) && crate::pipeline::hold_new_dictations(app), crate::pipeline::allow_new_dictations),
        (hold_pairing, |app| { sync(app).inspect(|sync| sync.allow_pairing()); }),
    ];
    let held = holds.iter().take_while(|(hold, _)| hold(app)).count();
    let packed = if held == holds.len() { pack(app, false).map(Some) } else { Ok(None) };
    if let Ok(Some(file)) = packed {
        PACKED.store(file.into_raw_fd(), Ordering::Release);
        app.exit(0);
        return Ok(true);
    }
    holds[..held].iter().rev().for_each(|(_, release)| release(app));
    packed.map(|_| false)
}

fn sync(app: &AppHandle) -> Option<tauri::State<'_, crate::sync::SyncManager>> {
    tauri::Manager::try_state(app)
}

fn hold_pairing(app: &AppHandle) -> bool {
    sync(app).is_none_or(|sync| sync.hold_pairing())
}

fn nothing_would_be_lost(app: &AppHandle) -> bool {
    crate::pipeline::rests(app)
        // The web pill needs the engine too.
        && !crate::pipeline::pill_is_page(app)
        && !crate::update_restart::is_pending()
        && !crate::system::local_model_download_running(app)
        && !crate::system::local_model_loaded(app)
        && !crate::app_dictation::has_sessions(app)
        && !sync(app).is_some_and(|sync| sync.is_pairing() || sync.is_catching_up())
        && !crate::app_access::store(app).is_ok_and(|access| access.has_undeleted())
        && !crate::api::auto_learn::is_watching()
        // A login from GitHub may be on its way, or not saved yet.
        && !tauri::Manager::try_state::<std::sync::Arc<crate::github_login::Desk>>(app).is_some_and(|desk| desk.is_busy())
        // The next dictation may continue the text of the last one.
        && crate::core::input_activity::since_last_paste() != crate::core::input_activity::SinceLastPaste::Quiet
        && !crate::system::diagnostics::should_sample_resources()
}

/// `last` if this copy ends right after it.
fn pack(app: &AppHandle, last: bool) -> std::io::Result<OwnedFd> {
    use tauri::Manager;
    // Both stay locked if this is the last time, so they come last, and in the order in
    // which everybody else takes them.
    let shared = || {
        let agents = crate::agent_api::kept(app, last);
        let access = crate::app_access::store(app).map(|access| if last { access.kept_for_good() } else { access.kept() });
        (agents, access.unwrap_or_default())
    };
    let mut luggage = Luggage {
        window: crate::main_window::kept(),
        open_window: crate::main_window::is_wanted(),
        checks: crate::background_checks::kept(),
        diagnostics: crate::system::diagnostics::kept(),
        dictations: crate::system::dictation_records::recent().into_iter().rev().collect(),
        models: crate::model_performance::snapshot(),
        only_wav: crate::api::upload::only_wav(),
        sensitivity: app.state::<crate::pipeline::SharedState>().lock().map(|state| state.adaptive_sensitivity_level).unwrap_or_default(),
        ..Luggage::default()
    };
    (luggage.agents, luggage.access) = shared();
    system::store(&serde_json::to_vec(&luggage)?)
}

/// The last thing the exit handler does. Returns only if it did not work.
pub(crate) fn leave(app: &AppHandle) {
    let packed = PACKED.load(Ordering::Acquire);
    if packed < 0 {
        return;
    }
    // Something may have changed since, such as a wish for the window. What was packed before
    // can hold access that was taken away since, so without this the next copy starts anew.
    let mut files = Vec::new();
    match pack(app, true) {
        Ok(file) => {
            files.push(file.into_raw_fd());
            files.extend(crate::instance_handoff::keep(app).into_iter().flatten().map(IntoRawFd::into_raw_fd));
        }
        Err(error) => log::error!("Verenu starts anew, nothing could be kept: {error}"),
    }
    let entrance = crate::agent_api::kept_listener(app).filter(|_| !files.is_empty());
    system::close_all_files();
    for file in files.iter().chain(&entrance) {
        unsafe { libc::fcntl(*file, libc::F_SETFD, 0) };
    }
    let error = become_next(system::executable(), &files);
    log::error!("could not turn into a fresh copy: {error}");
}

/// An update can take the program away at the last moment. On Linux the one that runs can
/// always start again.
fn become_next(program: Option<PathBuf>, files: &[RawFd]) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    let start = |program: PathBuf| {
        let mut arguments = std::env::args_os();
        let mut command = std::process::Command::new(program);
        if let Some(name) = arguments.next() {
            command.arg0(name);
        }
        command.args(arguments).env(VARIABLE, files.iter().map(ToString::to_string).collect::<Vec<_>>().join(","));
        if crate::agent_api::token_is_revoked() {
            command.env_remove(crate::agent_api::TOKEN);
        }
        system::prepare(&mut command);
        command.exec()
    };
    let error = program.map_or_else(|| std::io::ErrorKind::NotFound.into(), start);
    let Some(program) = system::running() else { return error };
    log::warn!("could not start the program on disk again: {error}");
    start(program)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs in a process of its own, started by the test below.
    #[test]
    fn child_process() {
        match std::env::var_os("VERENU_LEAN_TEST") {
            Some(port) if port.to_str().is_some_and(|port| port.starts_with("port ")) => {
                let port = port.to_str().unwrap()[5..].parse().unwrap();
                arrive();
                println!("\nchild: closes the port {}", unsafe { libc::fcntl(port, libc::F_GETFD) } == libc::FD_CLOEXEC);
            }
            Some(_) if std::env::var_os(VARIABLE).is_some() => println!("\nchild: arrived with {}", std::env::var(VARIABLE).unwrap()),
            Some(_) => panic!("{}", become_next(Some("/nonexistent/verenu".into()), &[7, 8])),
            None => {}
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_program_that_is_gone_from_disk_still_starts_again() {
        let name = format!("{}::child_process", module_path!().split_once("::").unwrap().1);
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name, "--nocapture"])
            .env("VERENU_LEAN_TEST", "1")
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&output.stdout).contains("child: arrived with 7,8"), "{output:?}");
    }

    #[test]
    fn programs_started_early_do_not_get_the_port() {
        use std::os::fd::AsRawFd;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.as_raw_fd();
        let agents = serde_json::json!({ "port": 1, "instance": "", "secret": "", "denied": [], "listener": port });
        let luggage = system::store(serde_json::json!({ "agents": agents }).to_string().as_bytes()).unwrap();
        // Both reach the next copy, like in `become_next`.
        for number in [port, luggage.as_raw_fd()] {
            unsafe { libc::fcntl(number, libc::F_SETFD, 0) };
        }
        let name = format!("{}::child_process", module_path!().split_once("::").unwrap().1);
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name, "--nocapture"])
            .env("VERENU_LEAN_TEST", format!("port {port}"))
            .env(VARIABLE, luggage.as_raw_fd().to_string())
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&output.stdout).contains("child: closes the port true"), "{output:?}");
    }

    #[test]
    fn missing_parts_do_not_cost_the_others() {
        let luggage: Luggage = serde_json::from_str(r#"{"sensitivity":3,"only_wav":["groq/x"]}"#).unwrap();
        assert_eq!(luggage.sensitivity, 3);
        assert_eq!(luggage.only_wav, ["groq/x"]);
        assert!(luggage.agents.is_none());
    }
}
