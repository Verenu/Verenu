use anyhow::{anyhow, Context, Result};
use chrono::Datelike;
use rcgen::{CertificateParams, KeyPair, PKCS_ECDSA_P256_SHA256};
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};

use super::failure::{Failure, Reason};
use super::secrets::{self, StoredKey};

const CERT_FILE: &str = "sync-identity.der";
const CERT_YEARS: i64 = 10;

#[derive(Debug, Clone)]
pub struct DeviceIdentity {
    pub uuid: String,
    pub name: String,
    cert_der: CertificateDer<'static>,
    key_der: Vec<u8>,
}

impl DeviceIdentity {
    pub fn cert_der(&self) -> &CertificateDer<'static> {
        &self.cert_der
    }

    #[cfg(test)]
    pub fn cert_fingerprint(&self) -> String {
        fingerprint_of(self.cert_der.as_ref())
    }

    pub fn tls_key(&self) -> PrivatePkcs8KeyDer<'static> {
        PrivatePkcs8KeyDer::from(self.key_der.clone())
    }
}

pub fn fingerprint_of(der: &[u8]) -> String {
    let hash = Sha256::digest(der);
    let mut hex = String::with_capacity(hash.len() * 2);
    for byte in hash {
        use std::fmt::Write;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Why there is no identity to work with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// The key may well be there. It is never replaced.
    Unreadable { denied: bool, detail: String },
    /// The key is gone, and paired devices only trust the lost one.
    Gone,
}

impl Trouble {
    pub fn into_error(self) -> anyhow::Error {
        match self {
            Self::Unreadable { detail, .. } => Failure::new(Reason::KeyUnreadable, format!("this device's sync key cannot be read ({detail})")),
            Self::Gone => Failure::new(Reason::KeyMissing, "this device's sync key is gone, so paired devices no longer recognize it"),
        }.into()
    }
}

/// Reads this device's identity. A new one is only made when there is none, and `may_create`
/// is false while other devices are paired, because each of them trusts exactly the old one.
///
/// The certificate never expires here: devices compare its fingerprint and ignore its dates,
/// so a renewed one would only break every pair.
pub fn load_or_create(
    app_data_dir: &std::path::Path,
    known_uuid: Option<String>,
    may_create: bool,
) -> Result<std::result::Result<DeviceIdentity, Trouble>> {
    load_or_create_from(app_data_dir, known_uuid, may_create, secrets::load_identity_keys(app_data_dir))
}

fn load_or_create_from(
    app_data_dir: &std::path::Path,
    known_uuid: Option<String>,
    may_create: bool,
    keys: [StoredKey; 2],
) -> Result<std::result::Result<DeviceIdentity, Trouble>> {
    std::fs::create_dir_all(app_data_dir).ok();
    let cert_path = app_data_dir.join(CERT_FILE);
    let cert = match std::fs::read(&cert_path) {
        Ok(cert) => Some(cert),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Ok(Err(Trouble::Unreadable { denied: false, detail: format!("certificate file: {:?}", error.kind()) })),
    };

    if let Some(cert) = cert {
        let fitting = keys.iter().find_map(|key| match key {
            StoredKey::Found(key) if belongs_together(&cert, key) => Some(key.clone()),
            _ => None,
        });
        if let Some(key_der) = fitting {
            return Ok(Ok(DeviceIdentity {
                uuid: known_uuid.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                name: default_device_name(),
                cert_der: CertificateDer::from(cert),
                key_der,
            }));
        }
    }
    for key in keys {
        if let StoredKey::Unreadable { denied, detail } = key { return Ok(Err(Trouble::Unreadable { denied, detail })); }
    }
    if !may_create { return Ok(Err(Trouble::Gone)); }

    let identity = create_identity(known_uuid)?;
    secrets::store_identity_key(app_data_dir, &identity.key_der)
        .map_err(|e| anyhow!("failed to store sync identity key: {e}"))?;
    std::fs::write(&cert_path, identity.cert_der.as_ref())
        .with_context(|| "failed to write sync certificate")?;
    Ok(Ok(identity))
}

/// Whether this is the key that the certificate was made with.
fn belongs_together(cert_der: &[u8], key_der: &[u8]) -> bool {
    KeyPair::from_pkcs8_der_and_sign_algo(&PrivatePkcs8KeyDer::from(key_der.to_vec()), &PKCS_ECDSA_P256_SHA256).is_ok_and(|key| {
        let public = key.public_key_raw();
        cert_der.windows(public.len()).any(|part| part == public)
    })
}

fn create_identity(known_uuid: Option<String>) -> Result<DeviceIdentity> {
    let key_pair = KeyPair::generate().context("failed to generate sync key pair")?;
    let uuid = known_uuid.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let mut params =
        CertificateParams::new(vec![uuid.clone()]).context("failed to build certificate params")?;
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "Verenu Sync");
    params
        .distinguished_name
        .push(rcgen::DnType::OrganizationName, "Verenu");
    let now = chrono::Utc::now();
    let this_year = now.year() as i64;
    let month = now.month() as u8;
    params.not_before = rcgen::date_time_ymd((this_year - 1) as i32, month, 1);
    params.not_after = rcgen::date_time_ymd((this_year - 1 + CERT_YEARS) as i32, month, 1);
    let cert = params
        .self_signed(&key_pair)
        .context("failed to self-sign sync certificate")?;
    Ok(DeviceIdentity {
        uuid,
        name: default_device_name(),
        cert_der: cert.der().clone(),
        key_der: key_pair.serialize_der(),
    })
}

#[cfg(test)]
pub(crate) fn generate_for_tests() -> DeviceIdentity {
    create_identity(None).expect("test identity")
}

pub fn default_device_name() -> String {
    hostname_raw()
        .unwrap_or_else(|| "This device".to_string())
        .trim()
        .chars()
        .take(60)
        .collect()
}

#[cfg(target_os = "windows")]
fn hostname_raw() -> Option<String> {
    std::env::var("COMPUTERNAME")
        .ok()
        .filter(|s| !s.trim().is_empty())
}

#[cfg(not(target_os = "windows"))]
fn hostname_raw() -> Option<String> {
    let mut buf = [0u8; 256];
    if unsafe { libc::gethostname(buf.as_mut_ptr() as *mut libc::c_char, buf.len()) } != 0 {
        return None;
    }
    *buf.last_mut()? = 0;
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8(buf[..end].to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(std::path::PathBuf);
    impl Folder {
        fn new() -> Self { Self(std::env::temp_dir().join(format!("verenu-sync-identity-{}", uuid::Uuid::new_v4()))) }
        fn load(&self, may_create: bool) -> std::result::Result<DeviceIdentity, Trouble> { load_or_create(&self.0, Some("me".into()), may_create).unwrap() }
        /// As if the key were in the system's store, which answers `key`.
        fn load_with(&self, key: StoredKey, may_create: bool) -> std::result::Result<DeviceIdentity, Trouble> {
            load_or_create_from(&self.0, Some("me".into()), may_create, [key, StoredKey::Missing]).unwrap()
        }
        fn files(&self) -> Vec<(std::ffi::OsString, Vec<u8>)> {
            let mut files: Vec<_> = std::fs::read_dir(&self.0).unwrap().map(|file| { let file = file.unwrap(); (file.file_name(), std::fs::read(file.path()).unwrap_or_default()) }).collect();
            files.sort();
            files
        }
    }
    impl Drop for Folder { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    #[test]
    fn identity_survives_restart() {
        let folder = Folder::new();
        let first = folder.load(true).unwrap();
        let restarted = folder.load(false).unwrap();
        assert_eq!((first.uuid.as_str(), first.cert_fingerprint()), ("me", restarted.cert_fingerprint()));
    }

    /// The Keychain refuses after an update that is signed differently, or while it is locked.
    #[test]
    fn a_key_that_cannot_be_read_is_never_replaced() {
        let folder = Folder::new();
        let first = folder.load(true).unwrap();
        std::fs::remove_file(folder.0.join("sync-identity.key")).unwrap();
        let before = folder.files();
        for denied in [true, false] {
            for may_create in [true, false] {
                let locked = folder.load_with(StoredKey::Unreadable { denied, detail: "locked".into() }, may_create);
                assert_eq!(locked.unwrap_err(), Trouble::Unreadable { denied, detail: "locked".into() });
                assert_eq!(folder.files(), before, "nothing was written");
            }
        }
        let unlocked = folder.load_with(StoredKey::Found(first.key_der.clone()), false).unwrap();
        assert_eq!(unlocked.cert_fingerprint(), first.cert_fingerprint());
    }

    #[cfg(unix)]
    #[test]
    fn a_key_file_that_cannot_be_read_is_never_replaced() {
        use std::os::unix::fs::PermissionsExt;
        let folder = Folder::new();
        let first = folder.load(true).unwrap();
        let key = folder.0.join("sync-identity.key");
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o200)).unwrap();
        // Permissions do not stop an administrator, so there is nothing to see as one.
        if std::fs::read(&key).is_err() { assert!(matches!(folder.load(true), Err(Trouble::Unreadable { .. }))); }
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(folder.load(false).unwrap().cert_fingerprint(), first.cert_fingerprint());
    }

    #[test]
    fn a_lost_key_is_only_replaced_after_asking_when_devices_are_paired() {
        let folder = Folder::new();
        let first = folder.load(true).unwrap();
        std::fs::remove_file(folder.0.join("sync-identity.key")).unwrap();
        let before = folder.files();
        assert_eq!(folder.load(false).unwrap_err(), Trouble::Gone);
        assert_eq!(folder.files(), before);
        let second = folder.load(true).unwrap();
        assert_eq!(second.uuid, first.uuid, "it is still the same device");
        assert_ne!(second.cert_fingerprint(), first.cert_fingerprint());
    }

    #[test]
    fn a_certificate_that_is_gone_or_belongs_to_another_key_counts_as_lost() {
        let (folder, other) = (Folder::new(), Folder::new());
        folder.load(true).unwrap();
        let stranger = other.load(true).unwrap();
        assert_eq!(folder.load_with(StoredKey::Found(stranger.key_der.clone()), false).map(|_| ()).err(), Some(Trouble::Gone));
        assert_eq!(folder.load_with(StoredKey::Found(b"damaged".to_vec()), false).map(|_| ()).err(), Some(Trouble::Gone));
        // The file next to it has the right key, so an old or damaged entry does not matter.
        let keys = [StoredKey::Unreadable { denied: true, detail: String::new() }, secrets::load_identity_keys(&folder.0)[1].clone()];
        assert!(load_or_create_from(&folder.0, None, false, keys).unwrap().is_ok());
        std::fs::remove_file(folder.0.join(CERT_FILE)).unwrap();
        assert_eq!(folder.load(false).map(|_| ()).err(), Some(Trouble::Gone));
    }

    #[test]
    fn neither_age_nor_the_clock_changes_the_identity() {
        let folder = Folder::new();
        let first = folder.load(true).unwrap();
        let now = std::time::SystemTime::now();
        let day = std::time::Duration::from_secs(86_400);
        for changed in [now + day, now - day * 365 * 20] {
            std::fs::File::options().write(true).open(folder.0.join(CERT_FILE)).unwrap().set_modified(changed).unwrap();
            assert_eq!(folder.load(true).unwrap().cert_fingerprint(), first.cert_fingerprint());
        }
    }
}
