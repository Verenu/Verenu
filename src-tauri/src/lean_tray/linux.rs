//! Linux: a `memfd` carries the luggage, and `/proc` knows the running program.
use std::fs::File;
use std::io::{Read, Seek, Write};
use std::os::fd::{FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// The pipe and the folder that an AppImage's launcher left open in this process. It takes
/// the program away again as soon as they are closed.
static MOUNT: OnceLock<Vec<(RawFd, PathBuf)>> = OnceLock::new();

/// What this process was started with and holds the folder of the AppImage in place.
fn mount(folder: &Path) -> Vec<(RawFd, PathBuf)> {
    let Ok(files) = std::fs::read_dir("/proc/self/fd") else { return Vec::new() };
    files
        .flatten()
        .filter_map(|file| {
            let number: RawFd = file.file_name().to_str()?.parse().ok()?;
            let target = std::fs::read_link(file.path()).ok()?;
            let given = number > 2 && unsafe { libc::fcntl(number, libc::F_GETFD) } == 0;
            (given && (target.starts_with(folder) || target.to_string_lossy().starts_with("pipe:"))).then_some((number, target))
        })
        .collect()
}

/// Lets the next copy have them too, unless a number belongs to something else by now.
fn pass_on(mount: &[(RawFd, PathBuf)]) {
    for (number, target) in mount {
        if std::fs::read_link(format!("/proc/self/fd/{number}")).is_ok_and(|now| now == *target) {
            unsafe { libc::fcntl(*number, libc::F_SETFD, 0) };
        }
    }
}

/// Runs first in every process.
pub(super) fn started() {
    if let Some(folder) = std::env::var_os("APPDIR").filter(|folder| !folder.is_empty()) {
        let _ = MOUNT.set(mount(Path::new(&folder)));
    }
}

pub(super) fn store(text: &[u8]) -> std::io::Result<OwnedFd> {
    let number = unsafe { libc::memfd_create(c"verenu".as_ptr(), libc::MFD_CLOEXEC) };
    if number < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut file = unsafe { File::from_raw_fd(number) };
    file.write_all(text)?;
    file.rewind()?;
    Ok(file.into())
}

/// Closes the file too. None if it is not from `store`, whatever a stray variable points to.
pub(super) fn load(number: RawFd) -> Option<std::io::Result<Vec<u8>>> {
    let is_ours = std::fs::read_link(format!("/proc/self/fd/{number}")).is_ok_and(|path| path.to_string_lossy().starts_with("/memfd:verenu"));
    is_ours.then(|| {
        let mut text = Vec::new();
        unsafe { File::from_raw_fd(number) }.read_to_end(&mut text).map(|_| text)
    })
}

/// The running program. None if an update has replaced it on disk: that must not start
/// behind the user's back.
pub(super) fn executable() -> Option<PathBuf> {
    std::fs::read_link("/proc/self/exe").ok().filter(|path| path.is_file())
}

/// The running program even without a file on disk. Only its name in the process list is
/// then a different one.
pub(super) fn running() -> Option<PathBuf> {
    Some("/proc/self/exe".into())
}

/// Closes everything with this copy, as libraries do not mark all their files. This thread
/// gets a list of files of its own, so a program that another thread starts right now does
/// not get what is meant for the next copy.
pub(super) fn close_all_files() {
    let close = |how: libc::c_uint| unsafe { libc::syscall(libc::SYS_close_range, 3u32, u32::MAX, how) };
    if close(libc::CLOSE_RANGE_UNSHARE | libc::CLOSE_RANGE_CLOEXEC) != 0 {
        // Older kernels cannot do both at once, and some sandboxes do not allow this one.
        unsafe { libc::unshare(libc::CLONE_FILES) };
        close(libc::CLOSE_RANGE_CLOEXEC);
    }
    pass_on(MOUNT.get().map(Vec::as_slice).unwrap_or_default());
}

pub(super) fn prepare(command: &mut Command) {
    crate::relaunch::hand_over_children(command);
    crate::system::plain_theme::ask_for(command);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_threads_do_not_pass_on_what_the_next_copy_gets() {
        use std::os::fd::AsRawFd;
        let flags = |number| unsafe { libc::fcntl(number, libc::F_GETFD) };
        let file = File::open("/dev/null").unwrap();
        let number = file.as_raw_fd();
        let given = std::thread::spawn(move || {
            close_all_files();
            unsafe { libc::fcntl(number, libc::F_SETFD, 0) };
            flags(number)
        });
        assert_eq!((given.join().unwrap(), flags(number)), (0, libc::FD_CLOEXEC));
    }

    #[test]
    fn what_keeps_an_appimage_mounted_is_passed_on() {
        use std::os::fd::AsRawFd;
        let flags = |number| unsafe { libc::fcntl(number, libc::F_GETFD) };
        let folder = std::env::temp_dir().join(format!("verenu-mount-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (given, own) = (File::open(&folder).unwrap(), File::open(&folder).unwrap());
        // As the launcher of an AppImage leaves it. Rust closes its own files on `exec`.
        unsafe { libc::fcntl(given.as_raw_fd(), libc::F_SETFD, 0) };
        let mut found = mount(&folder);
        found.retain(|(_, target)| *target == folder);
        assert_eq!(found, [(given.as_raw_fd(), folder.clone())]);

        unsafe { libc::fcntl(given.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
        pass_on(&[found[0].clone(), (own.as_raw_fd(), "/somewhere/else".into())]);
        assert_eq!((flags(given.as_raw_fd()), flags(own.as_raw_fd())), (0, libc::FD_CLOEXEC));
        std::fs::remove_dir(&folder).unwrap();
    }
}
