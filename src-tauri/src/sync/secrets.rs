#[cfg(target_os = "windows")]
const WIN_TARGET: &str = "verenu.sync.identity";
#[cfg(target_os = "macos")]
const MAC_SERVICE: &str = "com.verenu.app";
#[cfg(target_os = "macos")]
const MAC_ACCOUNT: &str = "sync.identity";
const FALLBACK_FILE: &str = "sync-identity.key";

/// A key that is not there and one that cannot be read are different things: only the first
/// may be replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredKey {
    Found(Vec<u8>),
    Missing,
    /// `denied` when someone has to agree first, so asking again by itself is no use.
    Unreadable { denied: bool, detail: String },
}

/// What a Keychain error says about the key.
#[cfg(any(test, target_os = "macos"))]
fn keychain_error(code: i32) -> StoredKey {
    match code {
        // errSecItemNotFound
        -25300 => StoredKey::Missing,
        // errSecUserCanceled and errSecAuthFailed: someone chose Deny, or Cancel.
        code => StoredKey::Unreadable { denied: matches!(code, -128 | -25293), detail: format!("Keychain error {code}") },
    }
}

/// What a Windows Credential Manager error says about the key.
#[cfg(any(test, target_os = "windows"))]
fn credential_error(code: u32) -> StoredKey {
    match code {
        // ERROR_NOT_FOUND
        0x8007_0490 => StoredKey::Missing,
        code => StoredKey::Unreadable { denied: false, detail: format!("Credential Manager error {code:#x}") },
    }
}

pub fn store_identity_key(app_data_dir: &std::path::Path, key_der: &[u8]) -> Result<(), String> {
    #[cfg(all(target_os = "windows", not(test)))]
    {
        win_store::store(WIN_TARGET, app_data_dir, key_der)
    }
    #[cfg(all(target_os = "macos", not(test)))]
    {
        mac_store::store(MAC_SERVICE, MAC_ACCOUNT, app_data_dir, key_der)
    }
    #[cfg(any(test, not(any(target_os = "windows", target_os = "macos"))))]
    {
        store_fallback(app_data_dir, key_der)
    }
}

/// The key in the system's store, and the one in the file that is used without such a store.
pub fn load_identity_keys(app_data_dir: &std::path::Path) -> [StoredKey; 2] {
    #[cfg(all(target_os = "windows", not(test)))]
    let system = win_store::load(WIN_TARGET);
    #[cfg(all(target_os = "macos", not(test)))]
    let system = mac_store::load(MAC_SERVICE, MAC_ACCOUNT);
    #[cfg(any(test, not(any(target_os = "windows", target_os = "macos"))))]
    let system = StoredKey::Missing;
    [system, load_fallback(app_data_dir)]
}

#[allow(dead_code)]
pub fn delete_identity_key(app_data_dir: &std::path::Path) -> Result<(), String> {
    #[cfg(all(target_os = "windows", not(test)))]
    win_store::delete(WIN_TARGET)?;
    #[cfg(all(target_os = "macos", not(test)))]
    mac_store::delete(MAC_SERVICE, MAC_ACCOUNT)?;
    match std::fs::remove_file(fallback_path(app_data_dir)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("sync identity removal failed: {error}")),
    }
}

fn fallback_path(app_data_dir: &std::path::Path) -> std::path::PathBuf {
    app_data_dir.join(FALLBACK_FILE)
}

fn store_fallback(app_data_dir: &std::path::Path, key_der: &[u8]) -> Result<(), String> {
    std::fs::create_dir_all(app_data_dir)
        .map_err(|e| format!("fallback key directory failed: {e}"))?;
    let path = fallback_path(app_data_dir);
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        use std::os::unix::fs::PermissionsExt;

        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true).mode(0o600);
        let mut file = options
            .open(&path)
            .map_err(|e| format!("fallback key open failed: {e}"))?;
        file.write_all(key_der)
            .map_err(|e| format!("fallback key write failed: {e}"))?;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("fallback key permission update failed: {e}"))?;
    }
    #[cfg(not(unix))]
    std::fs::write(&path, key_der).map_err(|e| format!("fallback key write failed: {e}"))?;
    Ok(())
}

fn load_fallback(app_data_dir: &std::path::Path) -> StoredKey {
    match std::fs::read(fallback_path(app_data_dir)) {
        Ok(key) => StoredKey::Found(key),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => StoredKey::Missing,
        Err(error) => StoredKey::Unreadable { denied: false, detail: format!("key file: {:?}", error.kind()) },
    }
}

#[cfg(target_os = "windows")]
mod win_store {
    #![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

    use super::{credential_error, store_fallback, StoredKey};
    use std::path::Path;
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    };

    fn encode(bytes: &[u8]) -> Vec<u16> {
        let mut out = Vec::with_capacity(bytes.len() * 2);
        for b in bytes {
            let hex = format!("{b:02x}");
            out.push(hex.as_bytes()[0] as u16);
            out.push(hex.as_bytes()[1] as u16);
        }
        out
    }

    fn decode(blob: &[u8]) -> Option<Vec<u8>> {
        let text: Vec<u16> = blob
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16(&text)
            .ok()?
            .as_bytes()
            .chunks(2)
            .map(|c| u8::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok())
            .collect()
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn delete(target: &str) -> Result<(), String> {
        let target = wide(target);
        match unsafe { CredDeleteW(PCWSTR(target.as_ptr()), CRED_TYPE_GENERIC, Some(0)) } {
            Ok(()) => Ok(()),
            Err(error) if error.code().0 == 0x80070490_u32 as i32 => Ok(()),
            Err(error) => Err(format!("sync identity removal failed: {error}")),
        }
    }

    pub fn store(target: &str, app_data_dir: &Path, key_der: &[u8]) -> Result<(), String> {
        let mut blob = encode(key_der);
        let mut target_wide = wide(target);
        let mut cred: CREDENTIALW = unsafe { std::mem::zeroed() };
        cred.Type = CRED_TYPE_GENERIC;
        cred.TargetName = PWSTR(target_wide.as_mut_ptr());
        cred.CredentialBlobSize = (blob.len() * 2) as u32;
        cred.CredentialBlob = blob.as_mut_ptr().cast();
        cred.Persist = CRED_PERSIST_LOCAL_MACHINE;
        let result = unsafe { CredWriteW(&cred, 0) };
        if result.is_err() {
            log::warn!("sync: CredWriteW failed; storing identity key in app data fallback");
            return store_fallback(app_data_dir, key_der);
        }
        Ok(())
    }

    pub fn load(target: &str) -> StoredKey {
        let target_wide = wide(target);
        let mut p_cred: *mut CREDENTIALW = std::ptr::null_mut();
        let result = unsafe {
            CredReadW(
                PCWSTR(target_wide.as_ptr()),
                CRED_TYPE_GENERIC,
                Some(0),
                &mut p_cred,
            )
        };
        if let Err(error) = result {
            return credential_error(error.code().0 as u32);
        }
        unsafe {
            let Some(credential) = p_cred.as_ref() else {
                return StoredKey::Unreadable { denied: false, detail: "Credential Manager returned nothing".into() };
            };
            let size = credential.CredentialBlobSize as usize;
            let blob = if size == 0 || credential.CredentialBlob.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(credential.CredentialBlob, size).to_vec()
            };
            CredFree(p_cred.cast());
            // Damaged text is no key. The caller sees that it does not fit the certificate.
            StoredKey::Found(decode(&blob).unwrap_or_default())
        }
    }
}

#[cfg(target_os = "macos")]
mod mac_store {
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };
    use std::path::Path;

    pub fn delete(service: &str, account: &str) -> Result<(), String> {
        match delete_generic_password(service, account) {
            Ok(()) => Ok(()),
            Err(error) if error.code() == -25300 => Ok(()),
            Err(error) => Err(format!("sync identity removal failed: {error}")),
        }
    }

    pub fn store(
        service: &str,
        account: &str,
        app_data_dir: &Path,
        key_der: &[u8],
    ) -> Result<(), String> {
        // An item that cannot be written stays. It may be a key that only cannot be read now.
        if let Err(err) = set_generic_password(service, account, key_der) {
            log::warn!("sync: Keychain write failed; using app data fallback: {err}");
            return super::store_fallback(app_data_dir, key_der);
        }
        Ok(())
    }

    pub fn load(service: &str, account: &str) -> super::StoredKey {
        match get_generic_password(service, account) {
            Ok(bytes) => super::StoredKey::Found(bytes),
            Err(error) => super::keychain_error(error.code()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_key_that_is_not_there_counts_as_missing() {
        assert_eq!(keychain_error(-25300), StoredKey::Missing);
        // Locked, no window to ask in, a damaged entry.
        for code in [-25308, -25307, -34018, -67030] { assert!(matches!(keychain_error(code), StoredKey::Unreadable { denied: false, .. }), "{code}"); }
        for code in [-128, -25293] { assert!(matches!(keychain_error(code), StoredKey::Unreadable { denied: true, .. }), "{code}"); }
        assert_eq!(credential_error(0x8007_0490), StoredKey::Missing);
        // No logon session, access denied.
        for code in [0x8007_0520, 0x8007_0005] { assert!(matches!(credential_error(code), StoredKey::Unreadable { .. }), "{code:#x}"); }
    }
}
