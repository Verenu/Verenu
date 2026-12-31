//! macOS: shared memory without a name carries the luggage.
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

/// Shared memory comes in whole pages and has no type to ask for, so it says itself what
/// it is and how long.
const MARK: &[u8; 8] = b"verenu-1";
const HEAD: usize = MARK.len() + size_of::<u64>();

/// The file this process was started from.
static STARTED: OnceLock<Option<(PathBuf, [u64; 2])>> = OnceLock::new();

fn identity(path: &PathBuf) -> Option<[u64; 2]> {
    std::fs::metadata(path).ok().map(|file| [file.dev(), file.ino()])
}

/// Runs first in every process.
pub(super) fn started() {
    let _ = STARTED.set(std::env::current_exe().ok().and_then(|path| identity(&path).map(|identity| (path, identity))));
}

/// Gives `work` the memory behind the file.
fn mapped<T>(file: RawFd, length: usize, access: i32, work: impl FnOnce(*mut u8) -> T) -> std::io::Result<T> {
    unsafe {
        let memory = libc::mmap(std::ptr::null_mut(), length, access, libc::MAP_SHARED, file, 0);
        if memory == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error());
        }
        let result = work(memory.cast());
        libc::munmap(memory, length);
        Ok(result)
    }
}

pub(super) fn store(text: &[u8]) -> std::io::Result<OwnedFd> {
    let name = std::ffi::CString::new(format!("/verenu-{:x}", uuid::Uuid::new_v4().as_u128() as u64)).expect("it has no zero byte");
    let length = HEAD + text.len();
    let file = unsafe {
        let number = libc::shm_open(name.as_ptr(), libc::O_CREAT | libc::O_EXCL | libc::O_RDWR, 0o600);
        if number < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let file = OwnedFd::from_raw_fd(number);
        // From here on only this file number leads to it.
        libc::shm_unlink(name.as_ptr());
        libc::fcntl(number, libc::F_SETFD, libc::FD_CLOEXEC);
        if libc::ftruncate(number, length as libc::off_t) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        file
    };
    mapped(file.as_raw_fd(), length, libc::PROT_READ | libc::PROT_WRITE, |memory| unsafe {
        std::ptr::copy_nonoverlapping(MARK.as_ptr(), memory, MARK.len());
        std::ptr::copy_nonoverlapping((text.len() as u64).to_le_bytes().as_ptr(), memory.add(MARK.len()), size_of::<u64>());
        std::ptr::copy_nonoverlapping(text.as_ptr(), memory.add(HEAD), text.len());
    })?;
    Ok(file)
}

/// Closes the file too. None if it is not from `store`, whatever a stray variable points to.
pub(super) fn load(number: RawFd) -> Option<std::io::Result<Vec<u8>>> {
    let mut status: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(number, &mut status) } != 0 || (status.st_size as usize) < HEAD {
        return None;
    }
    let size = status.st_size as usize;
    let text = mapped(number, size, libc::PROT_READ, |memory| {
        let all = unsafe { std::slice::from_raw_parts(memory, size) };
        let length = all.strip_prefix(MARK)?.first_chunk().map(|length| u64::from_le_bytes(*length) as usize)?;
        all.get(HEAD..HEAD.checked_add(length)?).map(<[u8]>::to_vec)
    });
    let text = text.transpose()?;
    drop(unsafe { OwnedFd::from_raw_fd(number) });
    Some(text)
}

/// The running program. None if an update has replaced it on disk: that must not start
/// behind the user's back.
pub(super) fn executable() -> Option<PathBuf> {
    let (path, started) = STARTED.get()?.as_ref()?;
    (identity(path)? == *started).then(|| path.clone())
}

/// macOS cannot start a program without its file.
pub(super) fn running() -> Option<PathBuf> {
    None
}

/// Closes everything with this copy, as libraries do not mark all their files.
pub(super) fn close_all_files() {
    let Ok(files) = std::fs::read_dir("/dev/fd") else { return };
    let numbers: Vec<RawFd> = files.flatten().filter_map(|file| file.file_name().to_str()?.parse().ok()).collect();
    for number in numbers.into_iter().filter(|number| *number > 2) {
        unsafe { libc::fcntl(number, libc::F_SETFD, libc::FD_CLOEXEC) };
    }
}

pub(super) fn prepare(_: &mut Command) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::IntoRawFd;

    #[test]
    fn luggage_arrives_whole_and_nothing_else_counts_as_luggage() {
        for text in [b"".to_vec(), b"{}".to_vec(), vec![b'x'; 300_000]] {
            let file = store(&text).unwrap();
            assert_eq!(load(file.into_raw_fd()).unwrap().unwrap(), text);
        }
        let stray = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
        assert!(load(stray.as_raw_fd()).is_none());
        assert!(load(-1).is_none());
    }

    #[test]
    fn a_program_that_an_update_replaced_does_not_start_again() {
        started();
        let (path, identity) = STARTED.get().unwrap().clone().unwrap();
        assert_eq!(executable(), Some(path.clone()));
        assert_ne!(Some([identity[0], identity[1] + 1]), super::identity(&path));
    }
}
