//! Replaces the running app with the installed one, after an update or a
//! database change.
//!
//! On Linux the process turns into the new version (`exec`), so there is never
//! a moment with two copies and nothing outside Verenu has to start it again.
//! macOS and Windows cannot do that: a small helper waits for this process to
//! end and then opens the app.
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::AppHandle;

static REQUESTED: AtomicBool = AtomicBool::new(false);
static KEEP_FOCUS_ELSEWHERE: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
static INSTALLER: std::sync::Mutex<Option<StagedInstaller>> = std::sync::Mutex::new(None);
#[cfg(windows)]
static TAKEN_OVER: AtomicBool = AtomicBool::new(false);

/// A checked installer in a folder of its own.
#[cfg(windows)]
pub(crate) struct StagedInstaller {
    pub path: std::path::PathBuf,
    pub sha256: String,
}

#[cfg(windows)]
impl StagedInstaller {
    pub(crate) fn discard(&self) {
        if let Some(folder) = self.path.parent() {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

/// Runs this installer once the app has closed. Windows cannot replace a
/// program that is running.
#[cfg(windows)]
pub(crate) fn install_after_exit(installer: StagedInstaller) {
    if let Some(older) = INSTALLER.lock().unwrap_or_else(|error| error.into_inner()).replace(installer) {
        older.discard();
    }
}

/// For a restart that starts the app itself, which must not meet the installer.
#[cfg(windows)]
pub(crate) fn discard_installer() {
    if let Some(installer) = INSTALLER.lock().unwrap_or_else(|error| error.into_inner()).take() {
        installer.discard();
    }
}

#[cfg(windows)]
pub(crate) fn installer_is_waiting() -> bool {
    INSTALLER.lock().unwrap_or_else(|error| error.into_inner()).is_some()
}

/// Another launch is already waiting for this process to end. It would be
/// running while the installer replaces it, so the update has to wait.
#[cfg(windows)]
pub(crate) fn taken_over() {
    TAKEN_OVER.store(true, Ordering::Release);
}

/// The app closes in another way than the restart, such as Quit in the tray.
/// The update still goes in then, unless something else needs the program.
#[cfg(windows)]
fn install_after_quit() {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
    let Some(installer) = INSTALLER.lock().unwrap_or_else(|error| error.into_inner()).take() else { return };
    // If it does not go in, the next start says so and offers it again.
    crate::update_restart::note_pending_install();
    if TAKEN_OVER.load(Ordering::Acquire) || unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) } != 0 {
        installer.discard();
    } else if let Err(error) = crate::commands::spawn_update_helper(&installer, false) {
        log::error!("could not start the installer: {error}");
    }
    log::logger().flush();
}

/// Quits through the normal shutdown, then starts the installed version.
pub(crate) fn request(app: &AppHandle, keep_focus_elsewhere: bool) {
    KEEP_FOCUS_ELSEWHERE.store(keep_focus_elsewhere, Ordering::Release);
    REQUESTED.store(true, Ordering::Release);
    app.exit(0);
}

/// The last thing the exit handler does. On Linux it does not return when a
/// restart was requested.
pub(crate) fn finish(app: &AppHandle) {
    if !REQUESTED.swap(false, Ordering::AcqRel) {
        #[cfg(windows)]
        install_after_quit();
        return;
    }
    #[cfg(target_os = "linux")]
    {
        app.cleanup_before_exit();
        let error = linux::become_installed_version();
        log::error!("could not start the installed version: {error}");
    }
    #[cfg(target_os = "macos")]
    {
        let background = KEEP_FOCUS_ELSEWHERE.load(Ordering::Acquire);
        match crate::commands::open_bundle_after_exit(background) {
            Ok(true) => {}
            Ok(false) => app.restart(),
            Err(error) => log::error!("could not start the installed version: {error}"),
        }
    }
    #[cfg(windows)]
    {
        let _ = app;
        let installer = INSTALLER.lock().unwrap_or_else(|error| error.into_inner()).take();
        let result = match installer {
            Some(installer) => crate::commands::spawn_update_helper(&installer, true).or_else(|error| {
                log::error!("could not start the installer: {error}");
                crate::app_tray::spawn_relaunch(&[])
            }),
            None => crate::app_tray::spawn_relaunch(&[]),
        };
        if let Err(error) = result {
            log::error!("could not start the installed version: {error}");
        }
    }
    log::logger().flush();
}

/// Collects WebKit helpers of the version this process used to be. They end on
/// their own, but only their parent can clear them from the process list.
#[cfg(target_os = "linux")]
pub(crate) fn reap_previous_children() {
    linux::reap_previous_children();
}

/// For another way to `exec`: the next copy collects the children this one still has.
#[cfg(target_os = "linux")]
pub(crate) fn hand_over_children(command: &mut std::process::Command) {
    linux::hand_over_children(command);
}

#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::{OsStr, OsString};
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    use std::os::unix::process::CommandExt;
    use std::path::{Path, PathBuf};

    const CHILDREN: &str = "VERENU_PREVIOUS_CHILDREN";
    const PACKAGE_LAUNCHER: &str = "/usr/bin/verenu";

    pub(super) fn become_installed_version() -> std::io::Error {
        use crate::system::linux_updater::{installation, running_executable, Installation};
        let target = match installation() {
            Installation::Arch { .. } if Path::new(PACKAGE_LAUNCHER).is_file() => PathBuf::from(PACKAGE_LAUNCHER),
            Installation::AppImage { image } => image,
            Installation::Arch { executable } => executable,
            Installation::Manual => match running_executable() {
                Ok(executable) => executable,
                Err(error) => return error,
            },
        };
        log::info!("restarting into the installed version");
        log::logger().flush();
        let environment = std::fs::read("/proc/self/environ").unwrap_or_default();
        let mut command = std::process::Command::new(target);
        command.env_clear().envs(clean_environment(&environment)).env(CHILDREN, children().join(","));
        // Libraries can leave files and sockets open without close-on-exec. An
        // old AppImage stays mounted for as long as one of them survives.
        unsafe { libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, libc::CLOSE_RANGE_CLOEXEC) };
        command.exec()
    }

    /// The environment this process was started with, without what the AppImage
    /// launcher added. That launcher runs again and would add it twice, and the
    /// paths of an old AppImage no longer exist.
    fn clean_environment(environment: &[u8]) -> Vec<(OsString, OsString)> {
        let variables: Vec<(&[u8], &[u8])> = environment
            .split(|byte| *byte == 0)
            .filter_map(|entry| {
                let at = entry.iter().position(|byte| *byte == b'=')?;
                Some((&entry[..at], &entry[at + 1..]))
            })
            .collect();
        let bundle = variables.iter().find(|(name, _)| *name == b"APPDIR").map(|(_, value)| *value).filter(|value| !value.is_empty());
        variables
            .iter()
            .filter(|(name, _)| ![&b"APPDIR"[..], b"APPIMAGE", b"ARGV0", b"OWD", CHILDREN.as_bytes()].contains(name))
            .filter_map(|(name, value)| {
                let mut value = value.to_vec();
                if let Some(bundle) = bundle.filter(|bundle| value.windows(bundle.len()).any(|part| part == *bundle)) {
                    let mut kept: Vec<&[u8]> = Vec::new();
                    for part in value.split(|byte| *byte == b':') {
                        if !Path::new(OsStr::from_bytes(part)).starts_with(OsStr::from_bytes(bundle)) && !kept.contains(&part) {
                            kept.push(part);
                        }
                    }
                    let joined = kept.join(&b':');
                    if joined.is_empty() {
                        return None;
                    }
                    value = joined;
                }
                Some((OsString::from_vec(name.to_vec()), OsString::from_vec(value)))
            })
            .collect()
    }

    pub(super) fn hand_over_children(command: &mut std::process::Command) {
        command.env(CHILDREN, children().join(","));
    }

    fn children() -> Vec<String> {
        let Ok(threads) = std::fs::read_dir("/proc/self/task") else { return Vec::new() };
        threads
            .flatten()
            .filter_map(|thread| std::fs::read_to_string(thread.path().join("children")).ok())
            .flat_map(|list| list.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
            .collect()
    }

    pub(super) fn reap_previous_children() {
        let Some(list) = std::env::var_os(CHILDREN) else { return };
        // Safe here: this runs before the app starts any thread.
        std::env::remove_var(CHILDREN);
        let children: Vec<libc::pid_t> =
            list.to_string_lossy().split(',').filter_map(|pid| pid.parse().ok()).filter(|pid| *pid > 1).collect();
        if children.is_empty() {
            return;
        }
        std::thread::spawn(move || {
            for child in children {
                // Fails at once for a process that is not ours.
                unsafe { libc::waitpid(child, std::ptr::null_mut(), 0) };
            }
        });
    }

    #[cfg(test)]
    mod tests {
        use super::clean_environment;

        fn cleaned(entries: &[&str]) -> Vec<String> {
            clean_environment(entries.join("\0").as_bytes())
                .into_iter()
                .map(|(name, value)| format!("{}={}", name.to_string_lossy(), value.to_string_lossy()))
                .collect()
        }

        #[test]
        fn drops_what_the_old_bundle_added_and_keeps_the_rest() {
            assert_eq!(
                cleaned(&[
                    "HOME=/home/user",
                    "APPDIR=/tmp/.mount_Verenu1",
                    "APPIMAGE=/home/user/Verenu.AppImage",
                    "PATH=/tmp/.mount_Verenu1/usr/bin:/usr/bin",
                    "LD_LIBRARY_PATH=/tmp/.mount_Verenu1/usr/lib",
                    "XDG_DATA_DIRS=/tmp/.mount_Verenu1/usr/share:/usr/share:/usr/share:/opt/share",
                    "EQUALS=a=b",
                    "EMPTY=",
                ]),
                ["HOME=/home/user", "PATH=/usr/bin", "XDG_DATA_DIRS=/usr/share:/opt/share", "EQUALS=a=b", "EMPTY="]
            );
        }

        #[test]
        fn leaves_an_environment_without_a_bundle_alone() {
            assert_eq!(cleaned(&["PATH=/a:/b:/a", "HOME=/home/user"]), ["PATH=/a:/b:/a", "HOME=/home/user"]);
        }
    }
}
