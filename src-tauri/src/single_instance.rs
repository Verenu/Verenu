use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::Foundation::{HANDLE, WAIT_ABANDONED_0, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, OpenEventW, OpenMutexW, ResetEvent, SetEvent, WaitForSingleObject,
    EVENT_MODIFY_STATE, MUTEX_MODIFY_STATE,
};

const MUTEX_NAME: &str = "Local\\Verenu.SingleInstance.v1";
const EVENT_NAME: &str = "Local\\Verenu.SingleInstance.Takeover.v1";
/// How often a waiting launch repeats its request to take over.
const REPEAT_MS: u32 = 500;

/// Exists for as long as an update is being installed.
const INSTALLING_NAME: &str = "Local\\Verenu.Installing.v1";
/// Set by a launch that came during the install.
const OPEN_AFTER_NAME: &str = "Local\\Verenu.OpenAfterInstall.v1";

pub(crate) struct Guard {
    mutex: OwnedHandle,
    _event: OwnedHandle,
}

impl Drop for Guard {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::System::Threading::ReleaseMutex(HANDLE(
                self.mutex.as_raw_handle(),
            ));
        }
    }
}

pub(crate) fn acquire() -> Guard {
    acquire_named(MUTEX_NAME, EVENT_NAME)
}

fn acquire_named(mutex_name: &str, event_name: &str) -> Guard {
    let mutex_name = wide(mutex_name);
    let event_name = wide(event_name);

    let event = unsafe {
        CreateEventW(None, false, false, PCWSTR(event_name.as_ptr()))
            .expect("failed to create Verenu takeover event")
    };
    let event = unsafe { OwnedHandle::from_raw_handle(event.0) };
    let mutex = unsafe {
        CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr()))
            .expect("failed to create Verenu single-instance mutex")
    };
    let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let mutex = unsafe { OwnedHandle::from_raw_handle(mutex.0) };

    if already_exists {
        // Repeated often, so a launch that is still waiting takes over while
        // the one before it starts, not when it is already in use.
        let result = loop {
            unsafe {
                let _ = SetEvent(HANDLE(event.as_raw_handle()));
            }
            let result = unsafe { WaitForSingleObject(HANDLE(mutex.as_raw_handle()), REPEAT_MS) };
            if result != WAIT_TIMEOUT {
                break result;
            }
        };
        if result != WAIT_OBJECT_0 && result != WAIT_ABANDONED_0 {
            panic!("failed waiting for the previous Verenu instance to exit");
        }
        // Requests meant for the previous process would end this one.
        unsafe {
            let _ = ResetEvent(HANDLE(event.as_raw_handle()));
        }
    }
    Guard {
        mutex,
        _event: event,
    }
}

fn event(name: &str, manual: bool) -> windows::core::Result<OwnedHandle> {
    let name = wide(name);
    unsafe { CreateEventW(None, manual, false, PCWSTR(name.as_ptr())).map(|event| OwnedHandle::from_raw_handle(event.0)) }
}

fn wait(event: &OwnedHandle, milliseconds: u32) -> bool {
    unsafe { WaitForSingleObject(HANDLE(event.as_raw_handle()), milliseconds) == WAIT_OBJECT_0 }
}

/// Held by the closing app until the helper has announced the install itself,
/// so no launch can slip in between the two.
pub(crate) struct InstallHandover(OwnedHandle);

impl InstallHandover {
    pub(crate) fn begin() -> Option<Self> {
        event(INSTALLING_NAME, true).ok().map(Self)
    }

    pub(crate) fn wait_for_helper(&self) {
        if !wait(&self.0, 10_000) {
            log::warn!("the update helper did not report back");
        }
    }
}

/// Held by the helper while setup replaces the program.
pub(crate) struct Install {
    installing: Option<OwnedHandle>,
    open_after: Option<OwnedHandle>,
}

impl Install {
    pub(crate) fn announce() -> Self {
        let install = Self { installing: event(INSTALLING_NAME, true).ok(), open_after: event(OPEN_AFTER_NAME, true).ok() };
        if let Some(installing) = &install.installing {
            unsafe {
                let _ = SetEvent(HANDLE(installing.as_raw_handle()));
            }
        }
        install
    }

    /// From here on Verenu can start again.
    pub(crate) fn allow_launches(&mut self) {
        self.installing = None;
    }

    pub(crate) fn launches_are_allowed(&self) -> bool {
        self.installing.is_none()
    }

    /// Someone tried to open Verenu meanwhile. The short wait covers a launch
    /// that saw the install just before it ended.
    pub(crate) fn launch_was_asked_for(&self) -> bool {
        self.open_after.as_ref().is_some_and(|event| wait(event, 500))
    }
}

/// True when a Verenu process is running.
pub(crate) fn is_held() -> bool {
    let name = wide(MUTEX_NAME);
    unsafe { OpenMutexW(MUTEX_MODIFY_STATE, false, PCWSTR(name.as_ptr())).map(|mutex| drop(OwnedHandle::from_raw_handle(mutex.0))).is_ok() }
}

/// True when an update is being installed. The helper then opens Verenu as
/// soon as it is done, and this launch has to end.
pub(crate) fn open_after_install() -> bool {
    let installing = wide(INSTALLING_NAME);
    let open_after = wide(OPEN_AFTER_NAME);
    unsafe {
        let Ok(installing) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(installing.as_ptr())) else { return false };
        let _installing = OwnedHandle::from_raw_handle(installing.0);
        let Ok(open_after) = OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(open_after.as_ptr())) else { return false };
        let open_after = OwnedHandle::from_raw_handle(open_after.0);
        SetEvent(HANDLE(open_after.as_raw_handle())).is_ok()
    }
}

pub(crate) fn listen_for_takeover(app: &tauri::AppHandle) {
    let event_name = wide(EVENT_NAME);
    let app = app.clone();
    std::thread::spawn(move || {
        let event = unsafe {
            match CreateEventW(None, false, false, PCWSTR(event_name.as_ptr())) {
                Ok(event) => event,
                Err(_) => return,
            }
        };
        let result = unsafe { WaitForSingleObject(event, u32::MAX) };
        unsafe {
            let _ = CloseHandle(event);
        }
        if result == WAIT_OBJECT_0 {
            crate::relaunch::taken_over();
            app.exit(0);
        }
    });
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_waiting_launch_repeats_its_request_and_does_not_keep_it() {
        // Not the real names, which would end a Verenu open on this computer.
        let names = ["Mutex", "Takeover"].map(|name| format!("Local\\Verenu.Test.{name}.{}", std::process::id()));
        let running = acquire_named(&names[0], &names[1]);
        let request = event(&names[1], false).unwrap();
        let (started, has_started) = std::sync::mpsc::channel();
        let (finish, may_finish) = std::sync::mpsc::channel::<()>();
        let waiting = std::thread::spawn(move || {
            let guard = acquire_named(&names[0], &names[1]);
            started.send(()).unwrap();
            let _ = may_finish.recv();
            drop(guard);
        });
        assert!(wait(&request, 5_000));
        assert!(wait(&request, 5_000));
        drop(running);
        has_started.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(!wait(&request, 0));
        finish.send(()).unwrap();
        waiting.join().unwrap();
    }

    #[test]
    fn a_launch_during_an_install_ends_and_is_made_up_for() {
        assert!(!open_after_install());
        let handover = InstallHandover::begin().unwrap();
        let mut install = Install::announce();
        handover.wait_for_helper();
        assert!(wait(&handover.0, 0));
        drop(handover);
        assert!(!install.launch_was_asked_for());
        assert!(open_after_install());
        install.allow_launches();
        assert!(!open_after_install());
        assert!(install.launch_was_asked_for());
    }
}
