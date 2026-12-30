//! Keeps one Verenu running per user on Linux and macOS, and hands the
//! arguments of a second launch to it. Windows uses `single_instance`.
//!
//! An advisory lock on a file decides which process is the running one. The
//! system releases it when the process ends, however it ends, so a crash never
//! leaves Verenu locked out. The lock holder owns the socket next to the file.
//! Both live in a directory only this user can enter, and each side checks the
//! other's user ID as well.
use std::fs::{DirBuilder, File, OpenOptions, Permissions, TryLockError};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
#[cfg(target_os = "linux")]
use std::os::fd::OwnedFd;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Manager, RunEvent};

/// The app identifier in `tauri.conf.json`. Released versions use this directory too.
const IDENTIFIER: &str = "com.verenu.app";
const LOCK_FILE: &str = "instance.lock";
const SOCKET_FILE: &str = "instance.sock";
const ACCEPTED: u8 = 1;
const MAX_MESSAGE: u64 = 4 * 1024 * 1024;
/// A client that connects and then says nothing must not hold up the next one.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(2);
const REPLY_TIMEOUT: Duration = Duration::from_secs(10);
/// Covers a running Verenu that is still starting or already quitting.
const HANDOFF_DEADLINE: Duration = Duration::from_secs(15);
const RETRY_INTERVAL: Duration = Duration::from_millis(25);

enum Launch {
    /// This process is the running Verenu.
    Primary(Primary),
    /// The running Verenu has the arguments.
    HandedOver,
    /// Verenu is running but does not answer. A second copy would fight it for
    /// the microphone and shortcuts.
    Unanswered,
}

pub(crate) struct Primary {
    listener: UnixListener,
    socket: PathBuf,
    lock: File,
}

/// Dropping it, or calling `release`, lets the next launch take over.
struct Running {
    socket: PathBuf,
    lock: Mutex<Option<File>>,
    stopped: Arc<AtomicBool>,
    /// Held from the moment a launch is read until Verenu has acted on it. Says whether
    /// launches are turned away for now, which makes them try again.
    #[cfg(target_os = "linux")]
    paused: Arc<Mutex<bool>>,
    /// For `keep`. Weak, so a launch is refused and not left waiting once nobody answers.
    #[cfg(target_os = "linux")]
    listener: std::sync::Weak<UnixListener>,
}

impl Running {
    fn release(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        let lock = self.lock.lock().unwrap_or_else(|err| err.into_inner()).take();
        // Remove the socket while the lock still keeps the next owner's away.
        if lock.is_some() {
            let _ = std::fs::remove_file(&self.socket);
        }
    }

    /// False while a launch is still being worked on.
    #[cfg(target_os = "linux")]
    fn pause(&self, pause: bool) -> bool {
        match self.paused.try_lock() {
            Ok(mut paused) => {
                *paused = pause;
                true
            }
            Err(_) => false,
        }
    }

    /// Gives nothing up. A launch from now on waits at the socket for whoever continues
    /// with these two files.
    #[cfg(target_os = "linux")]
    fn keep(&self) -> io::Result<[OwnedFd; 2]> {
        let listener = self.listener.upgrade().ok_or(io::ErrorKind::NotConnected)?.try_clone()?;
        let lock = self.lock.lock().unwrap_or_else(|err| err.into_inner()).take().ok_or(io::ErrorKind::NotFound)?;
        Ok([lock.into(), listener.into()])
    }
}

/// Turns launches away until the next copy of this process answers. They try again by
/// themselves. False if one is still being worked on.
#[cfg(target_os = "linux")]
pub(crate) fn pause(app: &AppHandle) -> bool {
    app.try_state::<Running>().is_none_or(|running| running.pause(true))
}

#[cfg(target_os = "linux")]
pub(crate) fn resume(app: &AppHandle) {
    if let Some(running) = app.try_state::<Running>() {
        // Only `serve` can hold it, for as long as it takes to turn one launch away.
        while !running.pause(false) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

/// For a copy of this process that continues it: the lock and the socket.
#[cfg(target_os = "linux")]
pub(crate) fn keep(app: &AppHandle) -> Option<[OwnedFd; 2]> {
    app.try_state::<Running>()?.keep().map_err(|err| log::warn!("instance handoff: cannot be continued: {err}")).ok()
}

#[cfg(target_os = "linux")]
pub(crate) fn continue_with([lock, listener]: [OwnedFd; 2]) -> Primary {
    Primary { listener: listener.into(), socket: directory(IDENTIFIER).join(SOCKET_FILE), lock: lock.into() }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.release();
    }
}

fn effective_uid() -> u32 {
    unsafe { libc::geteuid() }
}

fn refused(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, reason)
}

/// Create the directory for this user only, or accept one that already is.
fn private_dir(path: &Path) -> io::Result<()> {
    match DirBuilder::new().mode(0o700).create(path) {
        Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err),
        _ => {}
    }
    // Not `metadata`: another user could have put a link here.
    let metadata = std::fs::symlink_metadata(path)?;
    if !metadata.is_dir() || metadata.uid() != effective_uid() || metadata.mode() & 0o077 != 0 {
        return Err(refused("the instance directory is not private to this user"));
    }
    Ok(())
}

fn peer_uid(stream: &UnixStream) -> io::Result<u32> {
    #[cfg(target_os = "linux")]
    {
        let mut credentials = libc::ucred { pid: 0, uid: 0, gid: 0 };
        let mut length = size_of::<libc::ucred>() as libc::socklen_t;
        let result = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut credentials).cast(),
                &mut length,
            )
        };
        if result == 0 { Ok(credentials.uid) } else { Err(io::Error::last_os_error()) }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let (mut uid, mut gid) = (0, 0);
        let result = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
        if result == 0 { Ok(uid) } else { Err(io::Error::last_os_error()) }
    }
}

fn check_peer(stream: &UnixStream, expected: u32) -> io::Result<()> {
    if peer_uid(stream)? == expected { Ok(()) } else { Err(refused("the other process belongs to another user")) }
}

fn launch(directory: &Path, arguments: &[String], deadline: Duration) -> io::Result<Launch> {
    private_dir(directory)?;
    let socket = directory.join(SOCKET_FILE);
    // Never removed: a deleted lock file would let two processes hold "the" lock.
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(directory.join(LOCK_FILE))?;
    let started = Instant::now();
    loop {
        match lock.try_lock() {
            Ok(()) => {
                // Only a lock holder may touch the socket, so this one is stale.
                match std::fs::remove_file(&socket) {
                    Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
                    _ => {}
                }
                let listener = UnixListener::bind(&socket)?;
                std::fs::set_permissions(&socket, Permissions::from_mode(0o600))?;
                return Ok(Launch::Primary(Primary { listener, socket, lock }));
            }
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(err)) => return Err(err),
        }
        // The holder may not be listening yet, or may be quitting. Then try for
        // the lock again instead of leaving the user without a window.
        match send(&socket, arguments) {
            Ok(()) => return Ok(Launch::HandedOver),
            Err(err) if err.kind() == io::ErrorKind::PermissionDenied => return Err(err),
            // It may still read the arguments later, so never send them twice.
            Err(err) if matches!(err.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Ok(Launch::Unanswered),
            Err(_) if started.elapsed() >= deadline => return Ok(Launch::Unanswered),
            Err(_) => std::thread::sleep(RETRY_INTERVAL),
        }
    }
}

fn send(socket: &Path, arguments: &[String]) -> io::Result<()> {
    let mut stream = UnixStream::connect(socket)?;
    check_peer(&stream, effective_uid())?;
    stream.set_write_timeout(Some(CLIENT_TIMEOUT))?;
    stream.set_read_timeout(Some(REPLY_TIMEOUT))?;
    stream.write_all(&serde_json::to_vec(arguments)?)?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut reply = [0];
    stream.read_exact(&mut reply)?;
    if reply[0] == ACCEPTED { Ok(()) } else { Err(io::ErrorKind::InvalidData.into()) }
}

fn receive(stream: &UnixStream, uid: u32) -> io::Result<Vec<String>> {
    check_peer(stream, uid)?;
    // macOS hands accepted sockets the listener's blocking mode; be explicit.
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(CLIENT_TIMEOUT))?;
    stream.set_write_timeout(Some(CLIENT_TIMEOUT))?;
    let mut message = Vec::new();
    stream.take(MAX_MESSAGE).read_to_end(&mut message)?;
    Ok(serde_json::from_slice(&message)?)
}

/// Answer later launches one at a time, which keeps shortcut presses in order.
fn serve(primary: Primary, uid: u32, on_launch: impl Fn(Vec<String>) + Send + 'static) -> io::Result<Running> {
    let Primary { listener, socket, lock } = primary;
    let listener = Arc::new(listener);
    let stopped = Arc::new(AtomicBool::new(false));
    let paused = Arc::new(Mutex::new(false));
    let running = Running {
        socket,
        lock: Mutex::new(Some(lock)),
        stopped: stopped.clone(),
        #[cfg(target_os = "linux")]
        paused: paused.clone(),
        #[cfg(target_os = "linux")]
        listener: Arc::downgrade(&listener),
    };
    std::thread::Builder::new().name("instance-handoff".into()).spawn(move || {
        for stream in listener.incoming() {
            // Without a reply the other process tries for the lock instead.
            if stopped.load(Ordering::SeqCst) {
                break;
            }
            let paused = paused.lock().unwrap_or_else(|err| err.into_inner());
            if *paused {
                continue;
            }
            let result = stream.and_then(|mut stream| {
                let arguments = receive(&stream, uid)?;
                stream.write_all(&[ACCEPTED])?;
                Ok(arguments)
            });
            match result {
                Ok(arguments) => on_launch(arguments),
                Err(err) => {
                    log::debug!("instance handoff: ignored a connection: {err}");
                    // Running out of file descriptors would otherwise spin here.
                    std::thread::sleep(RETRY_INTERVAL);
                }
            }
        }
    })?;
    Ok(running)
}

/// A per-user directory that does not depend on how Verenu was started.
fn directory(identifier: &str) -> PathBuf {
    let name = format!("{identifier}.instance");
    #[cfg(target_os = "linux")]
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|dir| dir.is_absolute() && dir.is_dir()) {
        return runtime.join(name);
    }
    // Unlike the temporary directory, macOS does not clear this one by age.
    #[cfg(target_os = "macos")]
    {
        let mut buffer = [0u8; libc::PATH_MAX as usize];
        let length = unsafe { libc::confstr(libc::_CS_DARWIN_USER_CACHE_DIR, buffer.as_mut_ptr().cast(), buffer.len()) };
        if (2..=buffer.len()).contains(&length) {
            use std::os::unix::ffi::OsStrExt;
            return Path::new(std::ffi::OsStr::from_bytes(&buffer[..length - 1])).join(name);
        }
    }
    Path::new("/tmp").join(format!("{name}-{}", effective_uid()))
}

/// Makes this process the running Verenu, or hands its arguments to the one
/// that is and ends. Comes before anything opens the database.
pub(crate) fn claim() -> Option<Primary> {
    #[cfg(target_os = "linux")]
    if let Some(files) = crate::lean_tray::instance() {
        return Some(continue_with(files));
    }
    let arguments: Vec<String> = std::env::args_os().map(|arg| arg.to_string_lossy().into_owned()).collect();
    match launch(&directory(IDENTIFIER), &arguments, HANDOFF_DEADLINE) {
        Ok(Launch::Primary(primary)) => Some(primary),
        Ok(Launch::HandedOver) => std::process::exit(0),
        Ok(Launch::Unanswered) => {
            log::warn!("instance handoff: Verenu is already running but does not answer");
            log::logger().flush();
            std::process::exit(0);
        }
        // Dictation matters more than a second window, so still start.
        Err(err) => {
            log::warn!("instance handoff: starting without it: {err}");
            None
        }
    }
}

/// Answers later launches once the app is up, and lets the next one take over on exit.
pub(crate) fn init(primary: Option<Primary>, on_launch: impl Fn(&AppHandle, Vec<String>) + Send + 'static) -> TauriPlugin<tauri::Wry> {
    Builder::new("instance-handoff")
        .setup(move |app, _| {
            let Some(primary) = primary else { return Ok(()) };
            let owner = app.clone();
            let served = serve(primary, effective_uid(), move |arguments| {
                // Lets the callback use Tokio, as it could under the plugin.
                let runtime = tauri::async_runtime::handle();
                let _context = runtime.inner().enter();
                on_launch(&owner, arguments);
            });
            match served {
                Ok(running) => {
                    app.manage(running);
                }
                Err(err) => log::warn!("instance handoff: later launches will not reach this one: {err}"),
            }
            Ok(())
        })
        .on_event(|app, event| {
            // The next copy of this process is the running Verenu without a break.
            #[cfg(target_os = "linux")]
            if crate::lean_tray::is_leaving() {
                return;
            }
            if let (RunEvent::Exit, Some(running)) = (event, app.try_state::<Running>()) {
                running.release();
            }
        })
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::Barrier;

    const DEADLINE: Duration = Duration::from_secs(10);

    #[test]
    fn the_directory_follows_the_app_identifier() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(config["identifier"], IDENTIFIER);
    }

    /// Short, because macOS limits socket paths to 104 bytes.
    struct TestDir(PathBuf);

    impl TestDir {
        fn new(name: &str) -> Self {
            let path = PathBuf::from(format!("/tmp/verenu-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn arguments(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    fn primary(directory: &Path) -> Primary {
        match launch(directory, &[], DEADLINE).unwrap() {
            Launch::Primary(primary) => primary,
            _ => panic!("expected to become the running Verenu"),
        }
    }

    fn start(directory: &Path) -> (Running, Receiver<Vec<String>>) {
        let (sender, received) = channel();
        let running = serve(primary(directory), effective_uid(), move |arguments| {
            let _ = sender.send(arguments);
        })
        .unwrap();
        (running, received)
    }

    #[test]
    fn second_launch_hands_over_its_exact_arguments_in_order() {
        let directory = TestDir::new("arguments");
        let (_running, received) = start(&directory.0);
        for sent in [
            arguments(&["verenu", "--verenu-hotkey-release"]),
            arguments(&["verenu", "", "two words", "line\nbreak", "nul\0byte", "Zażółć 🎤"]),
            arguments(&["verenu", &"x".repeat(1024 * 1024)]),
        ] {
            assert!(matches!(launch(&directory.0, &sent, DEADLINE).unwrap(), Launch::HandedOver));
            assert_eq!(received.recv_timeout(DEADLINE).unwrap(), sent);
        }
    }

    #[test]
    fn crashed_verenu_does_not_block_the_next_start() {
        let directory = TestDir::new("crash");
        // A crash closes the lock and the socket but leaves both files behind.
        drop(primary(&directory.0));
        assert!(directory.0.join(SOCKET_FILE).exists());
        let (_running, received) = start(&directory.0);
        assert!(matches!(launch(&directory.0, &arguments(&["again"]), DEADLINE).unwrap(), Launch::HandedOver));
        assert_eq!(received.recv_timeout(DEADLINE).unwrap(), ["again"]);
    }

    /// Plays the running Verenu for the test below, which starts it.
    #[test]
    fn child_process() {
        let Some(directory) = std::env::var_os("VERENU_HANDOFF_TEST_DIR") else { return };
        let (_running, received) = start(Path::new(&directory));
        println!("\nchild: running");
        for arguments in received {
            println!("\nchild: {}", arguments.join(" "));
        }
    }

    #[test]
    fn killed_process_hands_over_until_it_dies_and_then_is_replaced() {
        use std::io::{BufRead, BufReader};
        let directory = TestDir::new("process");
        let name = format!("{}::child_process", module_path!().split_once("::").unwrap().1);
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &name, "--nocapture"])
            .env("VERENU_HANDOFF_TEST_DIR", &directory.0)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap())
            .lines()
            .map(Result::unwrap)
            .filter(|line| line.starts_with("child: "));
        assert_eq!(lines.next().unwrap(), "child: running");
        let sent = arguments(&["verenu", "--flag"]);
        assert!(matches!(launch(&directory.0, &sent, DEADLINE).unwrap(), Launch::HandedOver));
        assert_eq!(lines.next().unwrap(), "child: verenu --flag");

        child.kill().unwrap();
        child.wait().unwrap();
        assert!(directory.0.join(SOCKET_FILE).exists());
        assert!(matches!(launch(&directory.0, &sent, DEADLINE).unwrap(), Launch::Primary(_)));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_restart_waits_for_the_launch_that_was_accepted() {
        let directory = TestDir::new("pause");
        let (entered, inside) = channel();
        let (finish, finished) = channel::<()>();
        let running = serve(primary(&directory.0), effective_uid(), move |_| {
            entered.send(()).unwrap();
            let _ = finished.recv();
        })
        .unwrap();
        assert!(matches!(launch(&directory.0, &arguments(&["first"]), DEADLINE).unwrap(), Launch::HandedOver));
        inside.recv_timeout(DEADLINE).unwrap();
        assert!(!running.pause(true), "it is still being worked on");
        finish.send(()).unwrap();
        while !running.pause(true) {
            std::thread::sleep(Duration::from_millis(1));
        }
        // The restart did not happen after all.
        let path = directory.0.clone();
        let second = std::thread::spawn(move || launch(&path, &arguments(&["second"]), DEADLINE).unwrap());
        std::thread::sleep(RETRY_INTERVAL * 4);
        assert!(!second.is_finished() && inside.try_recv().is_err());
        while !running.pause(false) {}
        assert!(matches!(second.join().unwrap(), Launch::HandedOver));
        inside.recv_timeout(DEADLINE).unwrap();
        finish.send(()).unwrap();
    }

    #[test]
    fn simultaneous_launches_leave_exactly_one_running() {
        const LAUNCHES: usize = 12;
        for round in 0..20 {
            let directory = TestDir::new(&format!("race{round}"));
            let barrier = Arc::new(Barrier::new(LAUNCHES));
            let (sender, received) = channel();
            let threads: Vec<_> = (0..LAUNCHES)
                .map(|index| {
                    let (path, barrier, sender) = (directory.0.clone(), barrier.clone(), sender.clone());
                    std::thread::spawn(move || {
                        barrier.wait();
                        match launch(&path, &[index.to_string()], DEADLINE).unwrap() {
                            Launch::Primary(primary) => {
                                // Starting up takes a moment; the others must wait for it.
                                std::thread::sleep(Duration::from_millis(20));
                                Some(serve(primary, effective_uid(), move |arguments| {
                                    let _ = sender.send(arguments);
                                }).unwrap())
                            }
                            Launch::HandedOver => None,
                            Launch::Unanswered => panic!("a launch was lost"),
                        }
                    })
                })
                .collect();
            let running: Vec<_> = threads.into_iter().filter_map(|thread| thread.join().unwrap()).collect();
            assert_eq!(running.len(), 1);
            let handed_over: std::collections::HashSet<_> =
                (1..LAUNCHES).map(|_| received.recv_timeout(DEADLINE).unwrap()).collect();
            assert_eq!(handed_over.len(), LAUNCHES - 1);
        }
    }

    #[test]
    fn launch_during_quit_takes_over() {
        let directory = TestDir::new("quit");
        let (running, received) = start(&directory.0);
        // Quitting has begun, but the lock is still held.
        running.stopped.store(true, Ordering::SeqCst);
        let path = directory.0.clone();
        let next = std::thread::spawn(move || launch(&path, &arguments(&["next"]), DEADLINE).unwrap());
        std::thread::sleep(Duration::from_millis(200));
        assert!(!next.is_finished());
        running.release();
        assert!(matches!(next.join().unwrap(), Launch::Primary(_)));
        assert!(received.try_recv().is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn launch_during_a_restart_in_place_reaches_the_next_copy() {
        let directory = TestDir::new("keep");
        let (running, received) = start(&directory.0);
        assert!(running.pause(true));
        let files = running.keep().unwrap();
        let path = directory.0.clone();
        let next = std::thread::spawn(move || launch(&path, &arguments(&["next"]), DEADLINE).unwrap());
        std::thread::sleep(Duration::from_millis(200));
        assert!(!next.is_finished());
        // The old copy is gone, with everything but the two files.
        let socket = running.socket.clone();
        drop(running);
        let [lock, listener] = files;
        let (sender, continued) = channel();
        let primary = Primary { listener: listener.into(), socket, lock: lock.into() };
        let _running = serve(primary, effective_uid(), move |arguments| {
            let _ = sender.send(arguments);
        })
        .unwrap();
        assert!(matches!(next.join().unwrap(), Launch::HandedOver));
        assert_eq!(continued.recv_timeout(DEADLINE).unwrap(), ["next"]);
        assert!(received.try_recv().is_err());
    }

    #[test]
    fn running_verenu_that_never_listens_does_not_get_a_rival() {
        let directory = TestDir::new("hung");
        private_dir(&directory.0).unwrap();
        let lock = File::create(directory.0.join(LOCK_FILE)).unwrap();
        lock.try_lock().unwrap();
        assert!(matches!(launch(&directory.0, &[], Duration::from_millis(200)).unwrap(), Launch::Unanswered));
    }

    #[test]
    fn silent_and_invalid_clients_do_not_stop_later_launches() {
        let directory = TestDir::new("invalid");
        let (_running, received) = start(&directory.0);
        let socket = directory.0.join(SOCKET_FILE);
        let _silent = UnixStream::connect(&socket).unwrap();
        UnixStream::connect(&socket).unwrap().write_all(b"not json").unwrap();
        assert!(matches!(launch(&directory.0, &arguments(&["valid"]), DEADLINE).unwrap(), Launch::HandedOver));
        assert_eq!(received.recv_timeout(DEADLINE).unwrap(), ["valid"]);
        assert!(received.try_recv().is_err());
    }

    #[test]
    fn another_user_is_refused() {
        let directory = TestDir::new("user");
        let (sender, received) = channel();
        // Expect some other user, so this process plays the stranger.
        let _running = serve(primary(&directory.0), effective_uid() + 1, move |arguments| {
            let _ = sender.send(arguments);
        })
        .unwrap();
        assert!(send(&directory.0.join(SOCKET_FILE), &arguments(&["intruder"])).is_err());
        assert!(received.recv_timeout(Duration::from_millis(200)).is_err());

        let (left, _right) = UnixStream::pair().unwrap();
        assert!(check_peer(&left, effective_uid()).is_ok());
        assert_eq!(check_peer(&left, effective_uid() + 1).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn only_a_directory_private_to_this_user_is_used() {
        let directory = TestDir::new("private");
        drop(primary(&directory.0));
        assert_eq!(std::fs::metadata(&directory.0).unwrap().mode() & 0o777, 0o700);
        for file in [LOCK_FILE, SOCKET_FILE] {
            assert_eq!(std::fs::metadata(directory.0.join(file)).unwrap().mode() & 0o777, 0o600);
        }

        std::fs::set_permissions(&directory.0, Permissions::from_mode(0o755)).unwrap();
        assert!(launch(&directory.0, &[], DEADLINE).is_err());

        std::fs::set_permissions(&directory.0, Permissions::from_mode(0o700)).unwrap();
        let link = TestDir::new("link");
        std::os::unix::fs::symlink(&directory.0, &link.0).unwrap();
        assert!(launch(&link.0, &[], DEADLINE).is_err());
        std::fs::remove_file(&link.0).unwrap();
    }

    #[test]
    fn the_real_directory_works_and_fits_a_socket_path() {
        let directory = directory(&format!("com.verenu.test{}", std::process::id()));
        let result = launch(&directory, &[], DEADLINE);
        let _ = std::fs::remove_dir_all(&directory);
        assert!(matches!(result.unwrap(), Launch::Primary(_)));
        assert!(directory.join(SOCKET_FILE).as_os_str().len() < 100, "{directory:?}");
    }
}
