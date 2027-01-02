//! Where a login lies between two starts: the secret store of the system, and nowhere else.
//!
//! API keys have their own code for this. It turns every failure into an empty key, and it may ask
//! the user to unlock the store. Here a store that is locked or gone has to stay different from
//! one without a login, so that nobody gets signed out because their keyring is locked.

use super::secret::{Login, Secret};

/// Why the store did not do what it should.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StoreProblem {
    Missing,
    /// Windows and Android do not report this.
    #[cfg_attr(any(windows, target_os = "android"), allow(dead_code))]
    Locked,
    /// It is locked and found nothing. It may leave out what is locked, so that means nothing.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Hidden,
    Failed,
}

/// A secret store. None of these may ever wait for somebody to unlock it. They block, so they
/// never run on a thread that drives other work.
pub(crate) trait Store: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<Secret>, StoreProblem>;
    fn put(&self, name: &str, value: &Secret) -> Result<(), StoreProblem>;
    /// Nothing there is fine too.
    fn delete(&self, name: &str) -> Result<(), StoreProblem>;
}

/// The place of one login in a store.
pub(crate) struct Vault { store: Box<dyn Store>, name: String }

/// What lies in the store.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Kept { Nothing, Login(Login),
    /// Something else, from a broken write or a newer version. It can only be removed.
    Unreadable }

pub(crate) const NAME: &str = "github_login";

impl Vault {
    pub fn new(store: Box<dyn Store>, name: impl Into<String>) -> Self { Self { store, name: name.into() } }

    /// Saves, reads, and deletes something without meaning, so a login is only asked for when it
    /// can be kept.
    pub fn check(&self) -> Result<(), StoreProblem> {
        let (name, value) = (format!("{}_check", self.name), Secret::new(uuid::Uuid::new_v4().to_string()));
        let kept = self.store.put(&name, &value).and_then(|()| self.store.get(&name));
        let removed = self.delete(&name);
        if kept?.as_ref() != Some(&value) { return Err(StoreProblem::Failed); }
        removed
    }

    pub fn read(&self) -> Result<Kept, StoreProblem> {
        Ok(match self.store.get(&self.name)? {
            None => Kept::Nothing,
            Some(record) => Login::from_record(&record).map_or(Kept::Unreadable, Kept::Login),
        })
    }

    pub fn write(&self, login: &Login) -> Result<(), StoreProblem> {
        let record = login.to_record();
        self.store.put(&self.name, &record)?;
        if self.store.get(&self.name)?.as_ref() == Some(&record) { Ok(()) } else { Err(StoreProblem::Failed) }
    }

    /// Succeeds only when nothing is left.
    pub fn remove(&self) -> Result<(), StoreProblem> { self.delete(&self.name) }

    fn delete(&self, name: &str) -> Result<(), StoreProblem> {
        self.store.delete(name)?;
        // `delete` has said already if it could not look.
        match self.store.get(name) { Ok(None) | Err(StoreProblem::Hidden) => Ok(()), Ok(Some(_)) => Err(StoreProblem::Failed), Err(problem) => Err(problem) }
    }
}

/// Only in memory, for dev sessions and tests. It can also play a store that does not work.
#[cfg(any(test, feature = "dev-session"))]
#[derive(Clone, Default)]
pub(crate) struct MemoryStore(std::sync::Arc<std::sync::Mutex<Memory>>);

#[cfg(any(test, feature = "dev-session"))]
#[derive(Default)]
pub(crate) struct Memory {
    pub items: std::collections::BTreeMap<String, Secret>,
    pub broken: Option<StoreProblem>,
    /// Only saving fails.
    pub full: bool,
}

#[cfg(any(test, feature = "dev-session"))]
impl MemoryStore {
    pub fn lock(&self) -> std::sync::MutexGuard<'_, Memory> { self.0.lock().unwrap_or_else(|error| error.into_inner()) }
    fn open(&self) -> Result<std::sync::MutexGuard<'_, Memory>, StoreProblem> { let memory = self.lock(); memory.broken.map_or(Ok(()), Err).map(|()| memory) }
}

#[cfg(any(test, feature = "dev-session"))]
impl Store for MemoryStore {
    fn get(&self, name: &str) -> Result<Option<Secret>, StoreProblem> { Ok(self.open()?.items.get(name).cloned()) }
    fn put(&self, name: &str, value: &Secret) -> Result<(), StoreProblem> {
        let mut memory = self.open()?;
        if memory.full { return Err(StoreProblem::Failed); }
        memory.items.insert(name.to_owned(), value.clone());
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), StoreProblem> { self.open()?.items.remove(name); Ok(()) }
}

/// The store of this system.
pub(crate) fn system_store(app: &tauri::AppHandle) -> Box<dyn Store> {
    #[cfg(target_os = "android")]
    { Box::new(android::Keystore(app.clone())) }
    #[cfg(not(target_os = "android"))]
    { let _ = app; Box::new(system::SystemStore) }
}

#[cfg(target_os = "linux")]
pub(super) mod system {
    use super::{Secret, Store, StoreProblem};
    use secret_service::{EncryptionType, Error, SecretService};
    use std::{collections::HashMap, future::Future, time::Duration};

    pub(crate) struct SystemStore;

    const SERVICE: &str = "com.verenu.app";

    fn attributes(name: &str) -> HashMap<&str, &str> { HashMap::from([("service", SERVICE), ("username", name)]) }

    fn problem(error: Error) -> StoreProblem {
        match error {
            Error::Unavailable | Error::NoResult => StoreProblem::Missing,
            Error::Locked | Error::Prompt | Error::PromptDisconnected => StoreProblem::Locked,
            _ => StoreProblem::Failed,
        }
    }

    /// Without a bus or a secret service, the error depends on what exactly is not there.
    async fn connect(encryption: EncryptionType) -> Result<SecretService<'static>, Error> { SecretService::connect(encryption).await.map_err(|_| Error::Unavailable) }

    /// Runs on a thread of its own, because zbus must not share the runtime of the app.
    fn run<T: Send + 'static>(work: impl Future<Output = Result<T, Error>> + Send + 'static) -> Result<T, StoreProblem> {
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|_| StoreProblem::Failed)?;
            runtime.block_on(async { tokio::time::timeout(Duration::from_secs(10), work).await }).map_err(|_| StoreProblem::Failed)?.map_err(problem)
        }).join().map_err(|_| StoreProblem::Failed)?
    }

    /// KeePassXC leaves locked databases out of a search, unlike GNOME Keyring. Only the default
    /// one counts, where a login is saved: another app's may stay locked forever.
    async fn is_hiding(service: &SecretService<'_>) -> Result<bool, Error> {
        match service.get_default_collection().await {
            Ok(collection) => collection.is_locked().await,
            Err(Error::NoResult) => Ok(false),
            Err(error) => Err(error),
        }
    }

    impl Store for SystemStore {
        fn get(&self, name: &str) -> Result<Option<Secret>, StoreProblem> {
            let name = name.to_owned();
            let bytes = run(async move {
                let service = connect(EncryptionType::Dh).await?;
                let items = service.search_items(attributes(&name)).await?;
                match items.unlocked.first() {
                    Some(item) => item.get_secret().await.map(|bytes| Ok(Some(zeroize::Zeroizing::new(bytes)))),
                    None if !items.locked.is_empty() => Err(Error::Locked),
                    None => Ok(if is_hiding(&service).await? { Err(StoreProblem::Hidden) } else { Ok(None) }),
                }
            })??;
            // Something that is no text is not a login. It reads as one that cannot be used.
            Ok(bytes.map(|bytes| Secret::new(std::str::from_utf8(&bytes).unwrap_or_default().to_owned())))
        }

        fn put(&self, name: &str, value: &Secret) -> Result<(), StoreProblem> {
            let (name, value) = (name.to_owned(), value.clone());
            run(async move {
                let service = connect(EncryptionType::Dh).await?;
                // A new account can have a secret service and no keyring in it yet.
                let collection = service.get_default_collection().await.map_err(|_| Error::Unavailable)?;
                // Saving into a locked one would ask for the password.
                if collection.is_locked().await.map_err(|_| Error::Unavailable)? { return Err(Error::Locked); }
                collection.create_item("Verenu GitHub sign-in", attributes(&name), value.expose().as_bytes(), true, "text/plain").await.map(|_| ())
            })
        }

        fn delete(&self, name: &str) -> Result<(), StoreProblem> {
            let name = name.to_owned();
            run(async move {
                let service = connect(EncryptionType::Plain).await?;
                let items = service.search_items(attributes(&name)).await?;
                if !items.locked.is_empty() { return Err(Error::Locked); }
                if items.unlocked.is_empty() && is_hiding(&service).await? { return Ok(Err(StoreProblem::Hidden)); }
                for item in items.unlocked { item.delete().await?; }
                Ok(Ok(()))
            })?
        }
    }
}

#[cfg(windows)]
pub(super) mod system {
    use super::{Secret, Store, StoreProblem};
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Security::Credentials::{CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC};
    use zeroize::{Zeroize, Zeroizing};

    pub(crate) struct SystemStore;

    /// ERROR_NOT_FOUND
    const NOT_FOUND: i32 = 0x8007_0490_u32 as i32;
    /// ERROR_NO_SUCH_LOGON_SESSION: this kind of login to Windows has no Credential Manager.
    const NO_SESSION: i32 = 0x8007_0520_u32 as i32;

    fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain(std::iter::once(0)).collect() }
    fn target(name: &str) -> Vec<u16> { wide(&format!("{name}.verenu")) }
    fn problem(error: windows::core::Error) -> StoreProblem { if error.code().0 == NO_SESSION { StoreProblem::Missing } else { StoreProblem::Failed } }

    impl Store for SystemStore {
        fn get(&self, name: &str) -> Result<Option<Secret>, StoreProblem> {
            let target = target(name);
            let mut found: *mut CREDENTIALW = std::ptr::null_mut();
            // SAFETY: `target` ends with a zero and outlives the call. `found` is only read after success.
            match unsafe { CredReadW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, Some(0), &mut found) } {
                Err(error) if error.code().0 == NOT_FOUND => return Ok(None),
                Err(error) => return Err(problem(error)),
                Ok(()) if found.is_null() => return Err(StoreProblem::Failed),
                Ok(()) => {}
            }
            // SAFETY: Windows filled in `found`. It is wiped and freed once, after the last use.
            let text = unsafe {
                let credential = &*found;
                let text = if credential.CredentialBlob.is_null() { String::new() } else {
                    let blob = std::slice::from_raw_parts_mut(credential.CredentialBlob, credential.CredentialBlobSize as usize);
                    let text = std::str::from_utf8(blob).unwrap_or_default().to_owned();
                    blob.zeroize();
                    text
                };
                CredFree(found as *const _);
                text
            };
            Ok(Some(Secret::new(text)))
        }

        fn put(&self, name: &str, value: &Secret) -> Result<(), StoreProblem> {
            let (mut target, mut user) = (target(name), wide(name));
            let mut blob = Zeroizing::new(value.expose().as_bytes().to_vec());
            let credential = CREDENTIALW {
                Type: CRED_TYPE_GENERIC,
                TargetName: PWSTR(target.as_mut_ptr()),
                CredentialBlobSize: u32::try_from(blob.len()).map_err(|_| StoreProblem::Failed)?,
                CredentialBlob: blob.as_mut_ptr(),
                // Stays on this computer.
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                UserName: PWSTR(user.as_mut_ptr()),
                ..Default::default()
            };
            // SAFETY: everything `credential` points to lives until after the call.
            unsafe { CredWriteW(&credential, 0) }.map_err(problem)
        }

        fn delete(&self, name: &str) -> Result<(), StoreProblem> {
            let target = target(name);
            // SAFETY: `target` ends with a zero and outlives the call.
            match unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, Some(0)) } {
                Err(error) if error.code().0 != NOT_FOUND => Err(problem(error)),
                _ => Ok(()),
            }
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) mod system {
    use super::{Secret, Store, StoreProblem};
    use security_framework::{base::Error, os::macos::keychain::SecKeychain, passwords::{delete_generic_password, get_generic_password, set_generic_password}};

    pub(crate) struct SystemStore;

    const SERVICE: &str = "com.verenu.app";
    /// errSecItemNotFound
    const NOT_FOUND: i32 = -25300;

    /// Without this, a locked Keychain opens a dialog and waits for the password. It counts for the
    /// whole process, so it only lasts as long as the one call.
    fn quietly<T>(work: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|error| error.into_inner());
        let _quiet = SecKeychain::disable_user_interaction()?;
        work()
    }

    fn problem(error: Error) -> StoreProblem {
        match error.code() {
            // errSecUserCanceled, errSecAuthFailed, errSecInteractionNotAllowed
            -128 | -25293 | -25308 => StoreProblem::Locked,
            // errSecNotAvailable, errSecNoSuchKeychain, errSecNoDefaultKeychain, errSecMissingEntitlement
            -25291 | -25294 | -25307 | -34018 => StoreProblem::Missing,
            _ => StoreProblem::Failed,
        }
    }

    impl Store for SystemStore {
        fn get(&self, name: &str) -> Result<Option<Secret>, StoreProblem> {
            match quietly(|| get_generic_password(SERVICE, name)) {
                Ok(bytes) => Ok(Some(Secret::new(std::str::from_utf8(&zeroize::Zeroizing::new(bytes)).unwrap_or_default().to_owned()))),
                Err(error) if error.code() == NOT_FOUND => Ok(None),
                Err(error) => Err(problem(error)),
            }
        }

        fn put(&self, name: &str, value: &Secret) -> Result<(), StoreProblem> { quietly(|| set_generic_password(SERVICE, name, value.expose().as_bytes())).map_err(problem) }

        fn delete(&self, name: &str) -> Result<(), StoreProblem> {
            match quietly(|| delete_generic_password(SERVICE, name)) {
                Err(error) if error.code() != NOT_FOUND => Err(problem(error)),
                _ => Ok(()),
            }
        }
    }
}

#[cfg(not(any(windows, target_os = "macos", target_os = "android", target_os = "linux")))]
pub(super) mod system {
    use super::{Secret, Store, StoreProblem};
    pub(crate) struct SystemStore;
    impl Store for SystemStore {
        fn get(&self, _name: &str) -> Result<Option<Secret>, StoreProblem> { Err(StoreProblem::Missing) }
        fn put(&self, _name: &str, _value: &Secret) -> Result<(), StoreProblem> { Err(StoreProblem::Missing) }
        fn delete(&self, _name: &str) -> Result<(), StoreProblem> { Err(StoreProblem::Missing) }
    }
}

/// Goes from Rust straight to `VerenuSecurityPlugin`. The web page and the local bridge, which API
/// keys pass through, never see this.
#[cfg(target_os = "android")]
mod android {
    use super::{Secret, Store, StoreProblem};

    pub(super) struct Keystore(pub tauri::AppHandle);

    impl Store for Keystore {
        fn get(&self, name: &str) -> Result<Option<Secret>, StoreProblem> {
            crate::android::security_plugin::read_github_login(&self.0, name).map_err(|_| StoreProblem::Missing)
        }
        fn put(&self, name: &str, value: &Secret) -> Result<(), StoreProblem> {
            crate::android::security_plugin::save_github_login(&self.0, name, value.expose()).map_err(|_| StoreProblem::Missing)
        }
        fn delete(&self, name: &str) -> Result<(), StoreProblem> {
            crate::android::security_plugin::delete_github_login(&self.0, name).map_err(|_| StoreProblem::Missing)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login() -> Login { Login { account: 42, access: Secret::new("gho_synthetic-access".into()), access_until: 1_900_000_000, refresh: Secret::new("ghr_synthetic-refresh".into()) } }

    fn round_trip(vault: &Vault) {
        vault.check().unwrap();
        assert_eq!(vault.read().unwrap(), Kept::Nothing);
        vault.write(&login()).unwrap();
        assert_eq!(vault.read().unwrap(), Kept::Login(login()));
        let next = Login { access: Secret::new("gho_next".into()), ..login() };
        vault.write(&next).unwrap();
        assert_eq!(vault.read().unwrap(), Kept::Login(next));
        vault.remove().unwrap();
        vault.remove().unwrap();
        assert_eq!(vault.read().unwrap(), Kept::Nothing);
    }

    #[test]
    fn a_login_is_kept_replaced_and_removed() {
        let store = MemoryStore::default();
        round_trip(&Vault::new(Box::new(store.clone()), NAME));
        assert!(store.lock().items.is_empty(), "the check leaves nothing behind");
    }

    #[test]
    fn a_store_that_does_not_work_is_not_an_empty_one() {
        let store = MemoryStore::default();
        let vault = Vault::new(Box::new(store.clone()), NAME);
        vault.write(&login()).unwrap();
        for problem in [StoreProblem::Missing, StoreProblem::Locked, StoreProblem::Hidden, StoreProblem::Failed] {
            store.lock().broken = Some(problem);
            assert_eq!(vault.check(), Err(problem));
            assert_eq!(vault.read(), Err(problem));
            assert_eq!(vault.write(&login()), Err(problem));
            assert_eq!(vault.remove(), Err(problem));
        }
        store.lock().broken = None;
        assert_eq!(vault.read().unwrap(), Kept::Login(login()), "nothing was deleted");
        store.lock().items.insert(NAME.into(), Secret::new("something else".into()));
        assert_eq!(vault.read().unwrap(), Kept::Unreadable);
    }

    /// A store that says yes and does nothing.
    struct Liar(MemoryStore);
    impl Store for Liar {
        fn get(&self, name: &str) -> Result<Option<Secret>, StoreProblem> { self.0.get(name) }
        fn put(&self, _name: &str, _value: &Secret) -> Result<(), StoreProblem> { Ok(()) }
        fn delete(&self, _name: &str) -> Result<(), StoreProblem> { Ok(()) }
    }

    #[test]
    fn saving_and_removing_are_checked() {
        let store = MemoryStore::default();
        let vault = Vault::new(Box::new(Liar(store.clone())), NAME);
        assert_eq!(vault.check(), Err(StoreProblem::Failed));
        assert_eq!(vault.write(&login()), Err(StoreProblem::Failed));
        store.put(NAME, &login().to_record()).unwrap();
        assert_eq!(vault.remove(), Err(StoreProblem::Failed));
    }

    /// The real store of this computer, with a made-up login under a name of its own.
    /// `scripts/test-secret-service.sh` runs it, and the two below, without touching the
    /// keyring of the user.
    #[cfg(not(target_os = "android"))]
    #[test]
    #[ignore = "Writes and removes a made-up login in the secret store of this computer"]
    fn system_store_round_trip() {
        let vault = Vault::new(Box::new(system::SystemStore), format!("github_login_test_{}", uuid::Uuid::new_v4()));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| round_trip(&vault)));
        vault.remove().expect("nothing is left in the real store");
        result.unwrap();
    }

    /// It must answer at once, and nothing may ask for a password.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "Needs a secret service whose default collection is locked"]
    fn a_locked_system_store_says_so_without_asking() {
        let vault = Vault::new(Box::new(system::SystemStore), format!("github_login_test_{}", uuid::Uuid::new_v4()));
        let started = std::time::Instant::now();
        assert_eq!(vault.check(), Err(StoreProblem::Locked));
        // Nothing found in a locked store is no proof that there is no login.
        assert_eq!(vault.read(), Err(StoreProblem::Hidden));
        assert_eq!(vault.remove(), Err(StoreProblem::Hidden));
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "Needs a session without a secret service"]
    fn no_system_store_says_so() {
        let vault = Vault::new(Box::new(system::SystemStore), format!("github_login_test_{}", uuid::Uuid::new_v4()));
        assert_eq!(vault.check(), Err(StoreProblem::Missing));
    }
}
