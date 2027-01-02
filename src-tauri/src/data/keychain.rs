//! The Keychain of macOS. Whether it may ask for a password is one switch for the whole process, so
//! every call goes through here: one that must stay quiet never silences another one.

use security_framework::{base::Error, os::macos::keychain::SecKeychain, passwords};
use std::sync::{RwLock, TryLockError};

static SWITCH: RwLock<()> = RwLock::new(());

fn may_ask<T>(work: impl FnOnce() -> T) -> T {
    let _shared = SWITCH.read().unwrap_or_else(|error| error.into_inner());
    work()
}

pub(crate) fn get_generic_password(service: &str, account: &str) -> Result<Vec<u8>, Error> { may_ask(|| passwords::get_generic_password(service, account)) }
pub(crate) fn set_generic_password(service: &str, account: &str, password: &[u8]) -> Result<(), Error> { may_ask(|| passwords::set_generic_password(service, account, password)) }
pub(crate) fn delete_generic_password(service: &str, account: &str) -> Result<(), Error> { may_ask(|| passwords::delete_generic_password(service, account)) }

/// Without this, a locked Keychain opens a dialog and waits for the password. `work` is one call.
pub(crate) fn quietly<T>(work: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    // Never in line for the lock, because that would hold up everybody else behind an open dialog.
    for _ in 0..100 {
        let _alone = match SWITCH.try_write() {
            Ok(alone) => alone,
            Err(TryLockError::Poisoned(error)) => error.into_inner(),
            Err(TryLockError::WouldBlock) => { std::thread::sleep(std::time::Duration::from_millis(20)); continue; }
        };
        let _quiet = SecKeychain::disable_user_interaction()?;
        return work();
    }
    // errSecInteractionNotAllowed: somebody is being asked for the password right now.
    Err(Error::from_code(-25308))
}
