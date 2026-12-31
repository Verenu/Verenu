//! Lets apps that run inside a Chromium browser reach Verenu's native messaging host.
//! Nothing is written until the user adds an app's ID in Settings > Integrations.
use crate::{
    data::store,
    native_host::{is_app_origin, HOST_NAME},
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
};
use tauri::AppHandle;

#[derive(Clone, Copy, PartialEq)]
enum Platform {
    Linux,
    MacOs,
    Windows,
}

struct Browser {
    id: &'static str,
    name: &'static str,
    linux: &'static str,
    macos: &'static str,
    windows: &'static str,
    /// Brave and Vivaldi read Chrome's registry key; they have none of their own.
    registry: &'static str,
}

const BROWSERS: &[Browser] = &[
    Browser { id: "chrome", name: "Google Chrome", linux: "google-chrome", macos: "Google/Chrome", windows: "Google/Chrome/User Data", registry: r"Google\Chrome" },
    Browser { id: "chrome-beta", name: "Google Chrome Beta", linux: "google-chrome-beta", macos: "Google/Chrome Beta", windows: "Google/Chrome Beta/User Data", registry: r"Google\Chrome" },
    Browser { id: "chrome-dev", name: "Google Chrome Dev", linux: "google-chrome-unstable", macos: "Google/Chrome Dev", windows: "Google/Chrome Dev/User Data", registry: r"Google\Chrome" },
    Browser { id: "chromium", name: "Chromium", linux: "chromium", macos: "Chromium", windows: "Chromium/User Data", registry: "Chromium" },
    Browser { id: "brave", name: "Brave", linux: "BraveSoftware/Brave-Browser", macos: "BraveSoftware/Brave-Browser", windows: "BraveSoftware/Brave-Browser/User Data", registry: r"Google\Chrome" },
    Browser { id: "edge", name: "Microsoft Edge", linux: "microsoft-edge", macos: "Microsoft Edge", windows: "Microsoft/Edge/User Data", registry: r"Microsoft\Edge" },
    Browser { id: "vivaldi", name: "Vivaldi", linux: "vivaldi", macos: "Vivaldi", windows: "Vivaldi/User Data", registry: r"Google\Chrome" },
    Browser { id: ARDIA, name: "Ardia", linux: "ardia-gpui/Chromium", macos: "com.ardia.browser/Chromium", windows: "Ardia/User Data", registry: "Chromium" },
];
/// On Linux, Ardia keeps its profile in the data folder instead of the config folder.
const ARDIA: &str = "ardia";

/// Sandboxed packages cannot start a program on the host, so a manifest there
/// would fail without any message.
const FLATPAKS: &[(&str, &str, &str)] = &[
    ("chrome-flatpak", "Google Chrome (Flatpak)", "com.google.Chrome"),
    ("chrome-dev-flatpak", "Google Chrome Dev (Flatpak)", "com.google.ChromeDev"),
    ("chromium-flatpak", "Chromium (Flatpak)", "org.chromium.Chromium"),
    ("brave-flatpak", "Brave (Flatpak)", "com.brave.Browser"),
    ("edge-flatpak", "Microsoft Edge (Flatpak)", "com.microsoft.Edge"),
    ("vivaldi-flatpak", "Vivaldi (Flatpak)", "com.vivaldi.Vivaldi"),
    ("ardia-flatpak", "Ardia (Flatpak)", "dev.ardia.Ardia"),
];
const SNAPS: &[(&str, &str, &str)] = &[
    ("chromium-snap", "Chromium (Snap)", "chromium"),
    ("brave-snap", "Brave (Snap)", "brave"),
    ("vivaldi-snap", "Vivaldi (Snap)", "vivaldi"),
];

/// Keys are relative to `HKEY_CURRENT_USER`; the value is the key's default.
trait Registry {
    fn get(&self, key: &str) -> Option<String>;
    fn set(&self, key: &str, value: &str) -> io::Result<()>;
    fn remove(&self, key: &str) -> io::Result<()>;
}

struct Places {
    platform: Platform,
    /// Holds each browser's profile directory.
    profiles: PathBuf,
    /// The user's data folder on Linux. Only Ardia keeps its profile there.
    linux_data: PathBuf,
    data: PathBuf,
    flatpak: Vec<PathBuf>,
    snap: Vec<PathBuf>,
    registry: Box<dyn Registry>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct BrowserStatus {
    id: &'static str,
    name: &'static str,
    detected: bool,
    registered: bool,
    supported: bool,
}

#[derive(Serialize)]
pub struct BrowserApps {
    /// Browser IDs of the apps that may start the host.
    apps: Vec<String>,
    browsers: Vec<BrowserStatus>,
}

const MAX_APPS: usize = 32;

fn origin(id: &str) -> String {
    format!("chrome-extension://{id}/")
}

fn parse_id(input: &str) -> Option<String> {
    let input = input.trim();
    let id = input.strip_prefix("chrome-extension://").unwrap_or(input).trim_end_matches('/');
    is_app_origin(&origin(id)).then(|| id.to_owned())
}

/// Trims the IDs and drops repeats.
fn parse_ids(inputs: &[String]) -> Result<Vec<String>, String> {
    let mut ids = Vec::new();
    for input in inputs {
        let id = parse_id(input).ok_or("That is not an app ID. An ID has 32 letters from a to p.")?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.len() > MAX_APPS {
        return Err(format!("You can add up to {MAX_APPS} browser apps."));
    }
    Ok(ids)
}

fn manifest(host: &Path, apps: &[String]) -> Result<Vec<u8>, String> {
    let host = host.to_str().ok_or("Verenu is installed in a folder whose name a browser cannot read.")?;
    let mut contents = serde_json::to_vec_pretty(&json!({
        "name": HOST_NAME,
        "description": "Lets apps you added in Verenu ask to use its dictation",
        "path": host,
        "type": "stdio",
        "allowed_origins": apps.iter().map(|id| origin(id)).collect::<Vec<_>>(),
    }))
    .map_err(|error| error.to_string())?;
    contents.push(b'\n');
    Ok(contents)
}

fn is_our_manifest(contents: &[u8]) -> bool {
    let Ok(Value::Object(manifest)) = serde_json::from_slice(contents) else {
        return false;
    };
    manifest.len() == 5
        && manifest.contains_key("description")
        && manifest.contains_key("path")
        && manifest.get("name") == Some(&json!(HOST_NAME))
        && manifest.get("type") == Some(&json!("stdio"))
        && manifest.get("allowed_origins").and_then(Value::as_array).is_some_and(|origins| {
            !origins.is_empty() && origins.iter().all(|origin| origin.as_str().is_some_and(is_app_origin))
        })
}

enum Existing {
    Missing,
    Ours(Vec<u8>),
    Foreign,
}

fn inspect(path: &Path) -> Existing {
    match std::fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Existing::Missing,
        Ok(metadata) if metadata.is_file() => {}
        _ => return Existing::Foreign,
    }
    match std::fs::read(path) {
        Ok(contents) if is_our_manifest(&contents) => Existing::Ours(contents),
        _ => Existing::Foreign,
    }
}

fn write_manifest(path: &Path, contents: &[u8]) -> Result<(), String> {
    match inspect(path) {
        Existing::Ours(current) if current == contents => return Ok(()),
        Existing::Foreign => return Err("Another program's file is in the way, so Verenu left it alone.".into()),
        _ => {}
    }
    let directory = path.parent().ok_or("Missing browser folder")?;
    std::fs::create_dir_all(directory).map_err(|error| error.to_string())?;
    let temporary = directory.join(format!(".{HOST_NAME}-{}.tmp", uuid::Uuid::new_v4()));
    let result = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .and_then(|mut file| file.write_all(contents))
        .and_then(|()| std::fs::rename(&temporary, path));
    if result.is_err() {
        let _ = std::fs::remove_file(temporary);
    }
    result.map_err(|error| error.to_string())
}

fn remove_manifest(path: &Path) -> Result<(), String> {
    match inspect(path) {
        Existing::Ours(_) => std::fs::remove_file(path).map_err(|error| error.to_string()),
        _ => Ok(()),
    }
}

impl Places {
    fn profile(&self, browser: &Browser) -> PathBuf {
        if self.platform == Platform::Linux && browser.id == ARDIA {
            // Ardia stays with a profile from its first Linux versions if there is one.
            let earlier = self.profiles.join("ardia");
            let used = std::fs::symlink_metadata(earlier.join("Local State")).is_ok_and(|state| state.is_file());
            return if used { earlier } else { self.linux_data.join(browser.linux) };
        }
        self.profiles.join(match self.platform {
            Platform::Linux => browser.linux,
            Platform::MacOs => browser.macos,
            Platform::Windows => browser.windows,
        })
    }

    fn manifest_path(&self, browser: &Browser) -> PathBuf {
        let directory = match self.platform {
            Platform::Windows => self.data.clone(),
            _ => self.profile(browser).join("NativeMessagingHosts"),
        };
        directory.join(format!("{HOST_NAME}.json"))
    }

    fn registry_key(&self, browser: &Browser) -> Option<String> {
        (self.platform == Platform::Windows)
            .then(|| format!(r"Software\{}\NativeMessagingHosts\{HOST_NAME}", browser.registry))
    }

    /// A key that points at a missing file is left over from an older install.
    fn is_our_key(&self, target: &str) -> bool {
        !matches!(inspect(Path::new(target)), Existing::Foreign)
    }

    fn registered(&self, browser: &Browser, contents: Option<&[u8]>) -> bool {
        let path = self.manifest_path(browser);
        let key_matches = self
            .registry_key(browser)
            .is_none_or(|key| self.registry.get(&key).is_some_and(|value| Path::new(&value) == path));
        key_matches && matches!((inspect(&path), contents), (Existing::Ours(current), Some(wanted)) if current == wanted)
    }

    fn status(&self, host: Option<&Path>, apps: &[String]) -> Vec<BrowserStatus> {
        let contents = host.filter(|_| !apps.is_empty()).and_then(|host| manifest(host, apps).ok());
        let mut browsers: Vec<_> = BROWSERS
            .iter()
            .map(|browser| {
                let detected = self.profile(browser).is_dir();
                BrowserStatus {
                    id: browser.id,
                    name: browser.name,
                    detected,
                    registered: detected && self.registered(browser, contents.as_deref()),
                    supported: true,
                }
            })
            .collect();
        for (roots, packages) in [(&self.flatpak, FLATPAKS), (&self.snap, SNAPS)] {
            for (id, name, package) in packages {
                if roots.iter().any(|root| root.join(package).exists()) {
                    browsers.push(BrowserStatus { id, name, detected: true, registered: false, supported: false });
                }
            }
        }
        browsers
    }

    /// Sets up every browser it finds and reports the ones that failed.
    fn register(&self, host: &Path, apps: &[String]) -> Result<(), String> {
        let contents = manifest(host, apps)?;
        report(BROWSERS.iter().filter(|browser| self.profile(browser).is_dir()).map(|browser| {
            let path = self.manifest_path(browser);
            let result = write_manifest(&path, &contents).and_then(|()| {
                let Some(key) = self.registry_key(browser) else {
                    return Ok(());
                };
                let target = path.to_str().ok_or("The Verenu data folder has a name a browser cannot read.")?;
                match self.registry.get(&key) {
                    Some(value) if value == target => Ok(()),
                    Some(value) if !self.is_our_key(&value) => Err("Another program already uses this browser entry.".into()),
                    _ => self.registry.set(&key, target).map_err(|error| error.to_string()),
                }
            });
            (browser.name, result)
        }))
    }

    fn unregister(&self) -> Result<(), String> {
        let keys = report(BROWSERS.iter().map(|browser| {
            let result = match self.registry_key(browser) {
                Some(key) if self.registry.get(&key).is_some_and(|value| self.is_our_key(&value)) => {
                    self.registry.remove(&key).map_err(|error| error.to_string())
                }
                _ => Ok(()),
            };
            (browser.name, result)
        }));
        // A key that stays must not keep a manifest that still lets apps in.
        report(BROWSERS.iter().map(|browser| (browser.name, remove_manifest(&self.manifest_path(browser))))).and(keys)
    }
}

fn report(results: impl Iterator<Item = (&'static str, Result<(), String>)>) -> Result<(), String> {
    let failures: Vec<_> = results
        .filter_map(|(name, result)| result.err().map(|error| format!("{name}: {error}")))
        .collect();
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join(" "))
    }
}

/// The program a browser should start. An AppImage runs from a temporary mount,
/// so its own file is used. `APPIMAGE` can also be inherited from another app,
/// which `mounted` rules out.
fn host_executable(
    executable: &Path,
    image: Option<&Path>,
    appdir: Option<&Path>,
    mounted: impl Fn(&Path) -> bool,
) -> Result<PathBuf, String> {
    if executable.components().any(|part| part.as_os_str() == "AppTranslocation") {
        return Err("Move Verenu to the Applications folder and open it again first.".into());
    }
    match appdir.filter(|appdir| executable.starts_with(appdir) && mounted(appdir)) {
        Some(_) => image
            .filter(|image| image.is_absolute())
            .map(Path::to_owned)
            .ok_or_else(|| "Verenu could not find its AppImage file.".into()),
        None => Ok(executable.to_owned()),
    }
}

#[cfg(unix)]
fn is_appimage_mount(appdir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let device = |path: &Path| std::fs::metadata(path).map(|metadata| metadata.dev()).ok();
    appdir.file_name().is_some_and(|name| name.to_string_lossy().starts_with("appimage_extracted_"))
        || appdir.parent().is_some_and(|parent| device(parent) != device(appdir))
}

#[cfg(not(unix))]
fn is_appimage_mount(_appdir: &Path) -> bool {
    false
}

fn current_host() -> Result<PathBuf, String> {
    let restart = "Verenu was updated. Restart it and try again.";
    let mut executable = std::env::current_exe().map_err(|error| error.to_string())?;
    if !executable.is_file() {
        // Linux marks the path of a program that was replaced while it runs.
        let replaced = executable.to_str().and_then(|path| path.strip_suffix(" (deleted)")).ok_or(restart)?;
        executable = PathBuf::from(replaced);
        if !executable.is_file() {
            return Err(restart.into());
        }
    }
    let variable = |name| std::env::var_os(name).map(PathBuf::from);
    host_executable(&executable, variable("APPIMAGE").as_deref(), variable("APPDIR").as_deref(), is_appimage_mount)
}

fn current_places() -> Result<Places, String> {
    let platform = if cfg!(windows) {
        Platform::Windows
    } else if cfg!(target_os = "macos") {
        Platform::MacOs
    } else {
        Platform::Linux
    };
    let data = crate::app_data_dir();
    if crate::is_dev_session() {
        let root = data.join("browser-apps");
        return Ok(Places {
            platform,
            profiles: root.join("profiles"),
            linux_data: root.join("linux-data"),
            flatpak: vec![root.join("flatpak")],
            snap: vec![root.join("snap")],
            data: root,
            registry: Box::new(NoRegistry),
        });
    }
    let folder = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    let home = folder("HOME");
    let linux_data = folder("XDG_DATA_HOME").or_else(|| home.as_ref().map(|home| home.join(".local/share")));
    let (profiles, flatpak, snap) = match platform {
        Platform::Windows => (folder("LOCALAPPDATA"), vec![], vec![]),
        Platform::MacOs => (home.map(|home| home.join("Library/Application Support")), vec![], vec![]),
        Platform::Linux => (
            folder("XDG_CONFIG_HOME").or_else(|| home.as_ref().map(|home| home.join(".config"))),
            home.iter()
                .map(|home| home.join(".local/share/flatpak/app"))
                .chain([PathBuf::from("/var/lib/flatpak/app")])
                .collect(),
            vec!["/snap".into(), "/var/lib/snapd/snap".into()],
        ),
    };
    Ok(Places {
        platform,
        profiles: profiles.ok_or("Verenu could not find your browser folders.")?,
        linux_data: linux_data.unwrap_or_default(),
        data,
        flatpak,
        snap,
        #[cfg(windows)]
        registry: Box::new(UserRegistry),
        #[cfg(not(windows))]
        registry: Box::new(NoRegistry),
    })
}

struct NoRegistry;

impl Registry for NoRegistry {
    fn get(&self, _key: &str) -> Option<String> {
        None
    }
    fn set(&self, _key: &str, _value: &str) -> io::Result<()> {
        Ok(())
    }
    fn remove(&self, _key: &str) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(windows)]
struct UserRegistry;

#[cfg(windows)]
mod user_registry {
    use super::{io, Registry, UserRegistry};
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyW, RegDeleteKeyW, RegGetValueW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, REG_SZ,
        RRF_RT_REG_SZ,
    };

    impl Registry for UserRegistry {
        fn get(&self, key: &str) -> Option<String> {
            let key = HSTRING::from(key);
            let mut size = 0u32;
            unsafe {
                RegGetValueW(HKEY_CURRENT_USER, &key, PCWSTR::null(), RRF_RT_REG_SZ, None, None, Some(&mut size)).ok().ok()?;
                let mut value = vec![0u16; (size as usize).div_ceil(2)];
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    &key,
                    PCWSTR::null(),
                    RRF_RT_REG_SZ,
                    None,
                    Some(value.as_mut_ptr().cast()),
                    Some(&mut size),
                )
                .ok()
                .ok()?;
                value.truncate((size as usize / 2).saturating_sub(1));
                String::from_utf16(&value).ok()
            }
        }

        fn set(&self, key: &str, value: &str) -> io::Result<()> {
            let bytes: Vec<u8> = value.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
            unsafe {
                let mut handle = HKEY::default();
                RegCreateKeyW(HKEY_CURRENT_USER, &HSTRING::from(key), &mut handle).ok()?;
                let result = RegSetValueExW(handle, PCWSTR::null(), None, REG_SZ, Some(&bytes)).ok();
                let _ = RegCloseKey(handle);
                Ok(result?)
            }
        }

        fn remove(&self, key: &str) -> io::Result<()> {
            unsafe { Ok(RegDeleteKeyW(HKEY_CURRENT_USER, &HSTRING::from(key)).ok()?) }
        }
    }
}

fn saved_apps(settings: &store::SettingsHandle) -> Vec<String> {
    let saved = settings.get(store::BROWSER_APPS);
    let ids = saved.as_ref().and_then(Value::as_array).into_iter().flatten();
    ids.filter_map(|id| parse_id(id.as_str()?)).take(MAX_APPS).collect()
}

fn current_status(settings: &store::SettingsHandle) -> Result<BrowserApps, String> {
    let apps = saved_apps(settings);
    let browsers = current_places()?.status(current_host().ok().as_deref(), &apps);
    Ok(BrowserApps { apps, browsers })
}

#[tauri::command]
pub async fn browser_apps_status(app: AppHandle) -> Result<BrowserApps, String> {
    let settings = store::settings_handle(&app)?;
    tauri::async_runtime::spawn_blocking(move || current_status(&settings))
        .await
        .map_err(|_| "Could not check your browsers.".to_string())?
}

/// Replaces the whole list. It is saved even when one browser fails, so
/// `browser_apps_status` shows which browsers still need attention.
#[tauri::command]
pub async fn browser_apps_set(app: AppHandle, apps: Vec<String>) -> Result<BrowserApps, String> {
    let settings = store::settings_handle(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let apps = parse_ids(&apps)?;
        let places = current_places()?;
        let host = if apps.is_empty() { None } else { Some(current_host()?) };
        settings.save_value(store::BROWSER_APPS, json!(apps))?;
        match host {
            Some(host) => places.register(&host, &apps),
            None => places.unregister(),
        }?;
        current_status(&settings)
    })
    .await
    .map_err(|_| "Could not change the browser apps.".to_string())?
}

/// Follows an update, a moved app or a newly installed browser, and finishes a
/// removal that failed. Debug builds share the data directory with the installed
/// app and must not take it over.
pub(crate) fn refresh_at_startup(settings: &store::SettingsHandle) {
    let apps = saved_apps(settings);
    if cfg!(debug_assertions) || crate::is_dev_session() {
        return;
    }
    if apps.is_empty() {
        return forget();
    }
    let result = current_places().and_then(|places| places.register(&current_host()?, &apps));
    if let Err(error) = result {
        log::warn!("Browser apps could not be refreshed: {error}");
    }
}

pub(crate) fn forget() {
    if let Err(error) = current_places().and_then(|places| places.unregister()) {
        log::warn!("Browser apps could not be removed: {error}");
    }
}

#[cfg(test)]
#[path = "browser_apps_tests.rs"]
mod tests;
