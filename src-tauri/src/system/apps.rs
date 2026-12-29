use serde::{Deserialize, Serialize};
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct InstalledApp {
    pub name: String,
    pub exe: String,
    #[serde(default)]
    pub developer: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AppMapping {
    pub exe: String,
    pub profile: String,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup_intensity: Option<String>,
}

pub fn list_installed_apps() -> Vec<InstalledApp> {
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    return Vec::new();

    #[cfg(target_os = "linux")]
    return list_linux_desktop_apps();

    #[cfg(target_os = "macos")]
    {
        use std::collections::HashSet;

        let mut dirs = vec![
            std::path::PathBuf::from("/Applications"),
            std::path::PathBuf::from("/Applications/Utilities"),
            std::path::PathBuf::from("/System/Applications"),
            std::path::PathBuf::from("/System/Applications/Utilities"),
        ];
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(std::path::PathBuf::from(home).join("Applications"));
        }

        let mut apps: Vec<InstalledApp> = Vec::new();
        for dir in dirs {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("app") {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                let name = stem.to_string();
                let exe = format!("{}.app", name.to_lowercase());
                apps.push(InstalledApp {
                    name,
                    exe,
                    developer: mac_app_developer(&path),
                });
            }
        }

        let mut seen = HashSet::new();
        apps.retain(|a| seen.insert(a.exe.clone()));
        apps.sort_by_key(|app| app.name.to_lowercase());
        apps
    }

    #[cfg(windows)]
    {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
        let mut apps: Vec<InstalledApp> = Vec::new();
        for (root, path) in [
            (
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
            ),
            (
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
            ),
            (
                HKEY_CURRENT_USER,
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
            ),
        ] {
            apps.extend(scan_uninstall(root, path));
        }
        {
            let registry_exes: std::collections::HashSet<&str> =
                apps.iter().map(|a| a.exe.as_str()).collect();
            let to_add: Vec<_> = get_running_processes()
                .into_iter()
                .filter(|p| !registry_exes.contains(p.exe.as_str()))
                .collect();
            apps.extend(to_add);
        }
        let mut seen = std::collections::HashSet::new();
        apps.retain(|a| seen.insert(a.exe.clone()));
        apps.retain(is_user_facing_app);
        apps.sort_by_key(|app| app.name.to_lowercase());
        apps
    }
}

#[cfg(target_os = "linux")]
fn list_linux_desktop_apps() -> Vec<InstalledApp> {
    use std::collections::HashMap;

    let mut apps = HashMap::<String, InstalledApp>::new();
    for (_, app) in linux_desktop_entries() {
        apps.entry(app.exe.clone()).or_insert(app);
    }

    let mut apps: Vec<_> = apps.into_values().collect();
    apps.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.exe.cmp(&right.exe))
    });
    apps
}

/// Every visible desktop entry with its desktop ID, in XDG precedence order.
#[cfg(target_os = "linux")]
fn linux_desktop_entries() -> Vec<(String, InstalledApp)> {
    use std::path::PathBuf;

    let mut directories = Vec::new();
    if let Some(data_home) = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
    {
        directories.push(data_home.join("applications"));
        directories.push(data_home.join("flatpak/exports/share/applications"));
    }

    let data_dirs = std::env::var_os("XDG_DATA_DIRS")
        .map(|value| value.to_string_lossy().into_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    for directory in data_dirs.split(':').filter(|value| !value.is_empty()) {
        directories.push(PathBuf::from(directory).join("applications"));
    }
    directories.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));

    let mut found = Vec::new();
    for directory in directories {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("desktop") {
                continue;
            }
            let Some(desktop_id) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            let Ok(contents) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Some(app) = parse_linux_desktop_entry(&contents, desktop_id) else {
                continue;
            };
            found.push((desktop_id.to_string(), app));
        }
    }
    found
}

/// Flatpak IDs of common apps whose other installs use a short name. Kept so history from an
/// install that has since been removed still counts as the same app.
const KNOWN_ALIASES: &[(&str, &str)] = &[
    ("com.discordapp.discord", "discord"),
    ("com.slack.slack", "slack"),
    ("com.spotify.client", "spotify"),
    ("com.t3tools.t3code", "t3code"),
    ("md.obsidian.obsidian", "obsidian"),
    ("org.mozilla.firefox", "firefox"),
];

/// Lowercase app IDs that are another ID for the same app. A shared display name is not enough.
pub fn app_id_aliases() -> std::collections::HashMap<String, String> {
    #[cfg(target_os = "linux")]
    let entries = linux_desktop_entries();
    #[cfg(not(target_os = "linux"))]
    let entries = Vec::new();
    aliases_from(&entries)
}

/// A desktop entry ties its ID to a window class. It counts only when the ID also ends in that
/// class (`com.discordapp.Discord` and `discord`), so a generic class such as `electron` cannot
/// pull unrelated apps together, and only when everything using the class has the same name.
fn aliases_from(entries: &[(String, InstalledApp)]) -> std::collections::HashMap<String, String> {
    let mut aliases: std::collections::HashMap<String, String> = KNOWN_ALIASES
        .iter()
        .map(|(id, app)| (id.to_string(), app.to_string()))
        .collect();
    for (desktop_id, app) in entries {
        let id = desktop_id.to_lowercase();
        let mut parts = id.split('.');
        let tail = parts.next_back().unwrap_or_default();
        if parts.count() < 2 || tail != app.exe {
            continue;
        }
        let one_name = entries
            .iter()
            .filter(|(_, other)| other.exe == app.exe)
            .all(|(_, other)| other.name.eq_ignore_ascii_case(&app.name));
        if one_name {
            aliases.insert(id, app.exe.clone());
        }
    }
    aliases
}

#[cfg(target_os = "linux")]
fn parse_linux_desktop_entry(contents: &str, desktop_id: &str) -> Option<InstalledApp> {
    let mut name = None;
    let mut startup_wm_class = None;
    let mut entry_type = None;
    let mut hidden = false;
    let mut no_display = false;
    let mut in_desktop_entry = false;

    for line in contents.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_desktop_entry = line.eq_ignore_ascii_case("[Desktop Entry]");
            continue;
        }
        if !in_desktop_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "Name" => name = nonempty_metadata(value),
            "StartupWMClass" | "X-GNOME-WMClass" | "X-KDE-WMClass" => {
                if startup_wm_class.is_none() {
                    startup_wm_class = nonempty_metadata(value);
                }
            }
            "Type" => entry_type = Some(value),
            "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
            "NoDisplay" => no_display = value.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    if entry_type != Some("Application") || hidden || no_display {
        return None;
    }

    let name = name?;
    let exe = startup_wm_class
        .or_else(|| nonempty_metadata(desktop_id))
        ?
        .trim()
        .to_lowercase();
    (!exe.is_empty()).then_some(InstalledApp {
        name,
        exe,
        developer: None,
    })
}

#[cfg(windows)]
fn friendly_app_name(exe: &str, name: &str) -> String {
    if let Some(name) = known_app_name(exe) {
        return name.to_string();
    }

    let trimmed = name.trim();
    if !trimmed.is_empty() && trimmed.to_lowercase() != exe.trim_end_matches(".exe") {
        return trimmed.to_string();
    }

    let spaced = exe
        .trim_end_matches(".exe")
        .chars()
        .map(|ch| if ch == '_' || ch == '-' { ' ' } else { ch })
        .collect::<String>();
    title_case(&spaced)
}

#[cfg(windows)]
fn known_app_name(exe: &str) -> Option<&'static str> {
    match exe.to_lowercase().as_str() {
        "chrome.exe" => Some("Google Chrome"),
        "msedge.exe" => Some("Microsoft Edge"),
        "firefox.exe" => Some("Firefox"),
        "brave.exe" => Some("Brave"),
        "code.exe" => Some("Visual Studio Code"),
        "notion.exe" => Some("Notion"),
        "slack.exe" => Some("Slack"),
        "discord.exe" => Some("Discord"),
        "teams.exe" | "ms-teams.exe" => Some("Microsoft Teams"),
        "outlook.exe" => Some("Outlook"),
        "winword.exe" => Some("Microsoft Word"),
        "excel.exe" => Some("Microsoft Excel"),
        "powerpnt.exe" => Some("Microsoft PowerPoint"),
        "onenote.exe" => Some("OneNote"),
        "robloxplayerinstaller.exe" => Some("Roblox Player Installer"),
        "robloxplayerbeta.exe" => Some("Roblox"),
        _ => None,
    }
}

#[cfg(windows)]
fn title_case(value: &str) -> String {
    value
        .split_whitespace()
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str().to_lowercase()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(windows)]
fn is_user_facing_app(app: &InstalledApp) -> bool {
    let exe = app.exe.to_lowercase();
    let name = app.name.to_lowercase();

    const CLUTTER_EXES: &[&str] = &[
        "aggregatorhost.exe",
        "applicationframehost.exe",
        "audiodg.exe",
        "backgroundtaskhost.exe",
        "conhost.exe",
        "csrss.exe",
        "ctfmon.exe",
        "dllhost.exe",
        "dwm.exe",
        "fontdrvhost.exe",
        "lsass.exe",
        "verenu.exe",
        "registry",
        "runtimebroker.exe",
        "searchhost.exe",
        "securityhealthservice.exe",
        "securityhealthsystray.exe",
        "services.exe",
        "shellexperiencehost.exe",
        "sihost.exe",
        "smartscreen.exe",
        "smss.exe",
        "startmenuexperiencehost.exe",
        "svchost.exe",
        "system",
        "system idle process",
        "taskhostw.exe",
        "textinputhost.exe",
        "widgetservice.exe",
        "widgets.exe",
        "wininit.exe",
        "winlogon.exe",
        "winstore.app.exe",
    ];

    if CLUTTER_EXES.contains(&exe.as_str()) {
        return false;
    }

    const CLUTTER_NAME_PARTS: &[&str] = &[
        "microsoft edge update",
        "microsoft update",
        "search host",
        "service host",
        "shell experience host",
        "start menu experience host",
        "windows input experience",
        "windows security notification",
        "redistributable",
        "runtime library",
        ".net runtime",
        ".net sdk",
        ".net desktop runtime",
        ".net core",
        "visual c++",
        "visual studio installer",
        "webview2",
        "directx",
        " driver",
        " update",
        " updater",
    ];

    if CLUTTER_NAME_PARTS.iter().any(|part| name.contains(part)) {
        return false;
    }

    !looks_like_installer_junk(&name)
}

#[cfg(windows)]
fn looks_like_installer_junk(name: &str) -> bool {
    let mut run = 0usize;
    for ch in name.chars() {
        if ch.is_ascii_hexdigit() {
            run += 1;
            if run >= 16 {
                return true;
            }
        } else {
            run = 0;
        }
    }
    false
}

#[cfg(windows)]
pub(crate) fn parse_exe_from_icon(icon: &str) -> Option<String> {
    let s = icon.trim().trim_matches('"');
    let path_part = s.split(',').next()?.trim().trim_matches('"');
    if path_part.to_lowercase().ends_with(".exe") {
        std::path::Path::new(path_part)
            .file_name()?
            .to_str()
            .map(|s| s.to_lowercase())
    } else {
        None
    }
}

#[cfg(windows)]
pub(crate) unsafe fn reg_read_string(
    hkey: windows::Win32::System::Registry::HKEY,
    value: &str,
) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegGetValueW, RRF_RT_REG_SZ};
    let value_wide: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let mut size: u32 = 1024 * 2;
    let mut buf = vec![0u16; 1024];
    RegGetValueW(
        hkey,
        PCWSTR::null(),
        PCWSTR::from_raw(value_wide.as_ptr()),
        RRF_RT_REG_SZ,
        None,
        Some(buf.as_mut_ptr() as *mut _),
        Some(&mut size),
    )
    .ok()
    .ok()?;
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

#[cfg(windows)]
fn scan_uninstall(root: windows::Win32::System::Registry::HKEY, path: &str) -> Vec<InstalledApp> {
    use windows::core::{PCWSTR, PWSTR};
    use windows::Win32::System::Registry::{RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, KEY_READ};

    let mut apps = Vec::new();
    let path_wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut hbase = windows::Win32::System::Registry::HKEY::default();

    unsafe {
        if RegOpenKeyExW(
            root,
            PCWSTR::from_raw(path_wide.as_ptr()),
            None,
            KEY_READ,
            &mut hbase,
        )
        .is_err()
        {
            return apps;
        }

        let mut index = 0u32;
        loop {
            let mut name_buf = [0u16; 256];
            let mut name_len = 255u32;
            let r = RegEnumKeyExW(
                hbase,
                index,
                Some(PWSTR::from_raw(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                Some(PWSTR::null()),
                None,
                None,
            );
            if r.is_err() {
                break;
            }
            let subkey_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let subkey_wide: Vec<u16> = subkey_name
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let mut hsubkey = windows::Win32::System::Registry::HKEY::default();
            if RegOpenKeyExW(
                hbase,
                PCWSTR::from_raw(subkey_wide.as_ptr()),
                None,
                KEY_READ,
                &mut hsubkey,
            )
            .is_ok()
            {
                let display_name = reg_read_string(hsubkey, "DisplayName");
                let display_icon = reg_read_string(hsubkey, "DisplayIcon");
                if let (Some(name), Some(icon)) = (display_name, display_icon) {
                    if let Some(exe) = parse_exe_from_icon(&icon) {
                        let name = friendly_app_name(&exe, &name);
                        let publisher = reg_read_string(hsubkey, "Publisher")
                            .and_then(|value| nonempty_metadata(&value));
                        apps.push(InstalledApp {
                            name,
                            exe,
                            developer: publisher.map(|value| format!("windows-publisher:{value}")),
                        });
                    }
                }
                let _ = RegCloseKey(hsubkey).ok();
            }
            index += 1;
        }
        let _ = RegCloseKey(hbase).ok();
    }
    apps
}

#[cfg(windows)]
fn get_running_processes() -> Vec<InstalledApp> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let mut apps = Vec::new();
    unsafe {
        if let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap, &mut entry).is_ok() {
                loop {
                    let raw = &entry.szExeFile;
                    let end = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
                    let exe = String::from_utf16_lossy(&raw[..end]).to_lowercase();
                    if !exe.is_empty() && exe != "system idle process" && !exe.starts_with('[') {
                        let name =
                            friendly_app_name(&exe, exe.strip_suffix(".exe").unwrap_or(&exe));
                        let app = InstalledApp {
                            name,
                            exe,
                            developer: None,
                        };
                        if is_user_facing_app(&app) {
                            apps.push(app);
                        }
                    }
                    if Process32NextW(snap, &mut entry).is_err() {
                        break;
                    }
                }
            }
            CloseHandle(snap).ok();
        }
    }
    apps.sort_by(|a, b| a.exe.cmp(&b.exe));
    apps.dedup_by(|a, b| a.exe == b.exe);
    apps
}

fn nonempty_metadata(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

#[cfg(target_os = "macos")]
fn mac_app_developer(path: &std::path::Path) -> Option<String> {
    use core_foundation::bundle::CFBundle;
    use core_foundation::string::CFString;
    use core_foundation::url::CFURL;

    let url = CFURL::from_path(path, true)?;
    let bundle = CFBundle::new(url)?;
    let key = CFString::from_static_string("CFBundleIdentifier");
    bundle
        .info_dictionary()
        .find(key)
        .and_then(|value| value.downcast::<CFString>())
        .and_then(|value| nonempty_metadata(&value.to_string()))
        .map(|value| format!("mac-bundle:{value}"))
}

struct InstalledAppsCache {
    refreshed_at: Option<Instant>,
    apps: Arc<[InstalledApp]>,
    refreshing: bool,
}

struct InstalledAppsCacheCoordinator {
    state: Mutex<InstalledAppsCache>,
    refreshed: Condvar,
}

static INSTALLED_APPS_CACHE: OnceLock<InstalledAppsCacheCoordinator> = OnceLock::new();
const INSTALLED_APPS_CACHE_TTL: Duration = Duration::from_secs(15);
#[cfg(test)]
static CACHE_REFRESH_COUNT: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
static CACHE_TEST_LOCK: Mutex<()> = Mutex::new(());

fn installed_apps_cache() -> &'static InstalledAppsCacheCoordinator {
    INSTALLED_APPS_CACHE.get_or_init(|| InstalledAppsCacheCoordinator {
        state: Mutex::new(InstalledAppsCache {
            refreshed_at: None,
            apps: Arc::from(Vec::<InstalledApp>::new().into_boxed_slice()),
            refreshing: false,
        }),
        refreshed: Condvar::new(),
    })
}

pub fn list_installed_apps_cached_with_status() -> (Arc<[InstalledApp]>, bool) {
    let cache = installed_apps_cache();
    loop {
        let mut state = cache.state.lock().expect("installed-app cache lock");
        if state
            .refreshed_at
            .is_some_and(|at| at.elapsed() < INSTALLED_APPS_CACHE_TTL)
        {
            return (Arc::clone(&state.apps), false);
        }
        if state.refreshing {
            state = cache
                .refreshed
                .wait(state)
                .expect("installed-app cache wait");
            drop(state);
            continue;
        }

        state.refreshing = true;
        drop(state);

        #[cfg(test)]
        CACHE_REFRESH_COUNT.fetch_add(1, Ordering::SeqCst);
        let apps: Arc<[InstalledApp]> = Arc::from(list_installed_apps().into_boxed_slice());
        let mut state = cache.state.lock().expect("installed-app cache lock");
        state.apps = apps;
        state.refreshed_at = Some(Instant::now());
        state.refreshing = false;
        let result = Arc::clone(&state.apps);
        cache.refreshed.notify_all();
        return (result, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};

    fn reset_cache() {
        let cache = installed_apps_cache();
        let mut state = cache.state.lock().expect("cache lock");
        state.refreshed_at = None;
        state.apps = Arc::from(Vec::<InstalledApp>::new().into_boxed_slice());
        state.refreshing = false;
        CACHE_REFRESH_COUNT.store(0, Ordering::SeqCst);
    }

    #[test]
    fn cache_hits_share_the_inventory_without_cloning_it() {
        let _test_guard = CACHE_TEST_LOCK.lock().expect("cache test lock");
        reset_cache();
        let first = list_installed_apps_cached_with_status().0;
        let second = list_installed_apps_cached_with_status().0;
        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn concurrent_cache_misses_share_one_refresh() {
        let _test_guard = CACHE_TEST_LOCK.lock().expect("cache test lock");
        reset_cache();
        let barrier = Arc::new(Barrier::new(8));
        let threads = (0..8)
            .map(|_| {
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    list_installed_apps_cached_with_status().0
                })
            })
            .collect::<Vec<_>>();
        for thread in threads {
            thread.join().expect("cache reader");
        }
        assert_eq!(CACHE_REFRESH_COUNT.load(Ordering::SeqCst), 1);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_desktop_tests {
    use super::parse_linux_desktop_entry;

    #[test]
    fn desktop_entry_prefers_wayland_or_xwayland_window_identity() {
        let app = parse_linux_desktop_entry(
            "[Desktop Entry]\nType=Application\nName=Example Editor\nExec=/opt/example/editor %U\nStartupWMClass=ExampleEditor\nActions=new-window\n\n[Desktop Action new-window]\nName=New Window\n",
            "com.example.Editor",
        )
        .expect("visible application");

        assert_eq!(app.name, "Example Editor");
        assert_eq!(app.exe, "exampleeditor");
    }

    #[test]
    fn desktop_entry_uses_desktop_id_for_modern_wayland_apps() {
        let app = parse_linux_desktop_entry(
            "[Desktop Entry]\nType=Application\nName=Example Notes\nExec=example-notes --new-window\n",
            "com.example.Notes",
        )
        .expect("visible application");

        assert_eq!(app.exe, "com.example.notes");
    }

    #[test]
    fn hidden_and_nodisplay_entries_are_not_user_selectable() {
        for flag in ["Hidden=true", "NoDisplay=true"] {
            let contents = format!(
                "[Desktop Entry]\nType=Application\nName=Internal Tool\nExec=internal-tool\n{flag}\n"
            );
            assert!(parse_linux_desktop_entry(&contents, "internal-tool").is_none());
        }
    }
}

pub fn closest_installed_app<'a>(
    source_executable: &str,
    source_name: Option<&str>,
    source_developer: Option<&str>,
    apps: &'a [InstalledApp],
) -> Option<&'a InstalledApp> {
    let source_executable = source_executable.trim_start_matches("?::");
    let source_keys = [source_executable, source_name.unwrap_or("")]
        .into_iter()
        .flat_map(app_match_keys)
        .collect::<Vec<_>>();
    if source_keys.is_empty() {
        return None;
    }
    let source_developer = normalized_metadata(source_developer);
    let mut candidates = apps.iter()
        .filter_map(|app| {
            let candidate_developer = normalized_metadata(app.developer.as_deref());
            if source_developer.is_some()
                && candidate_developer.is_some()
                && developer_metadata_is_comparable(&source_developer, &candidate_developer)
                && source_developer != candidate_developer
            {
                return None;
            }
            let candidate_keys = [app.exe.as_str(), app.name.as_str()]
                .into_iter()
                .flat_map(app_match_keys)
                .collect::<Vec<_>>();
            let score = source_keys
                .iter()
                .flat_map(|source| {
                    candidate_keys
                        .iter()
                        .map(move |candidate| app_match_score(source, candidate))
                })
                .fold(0.0_f32, f32::max);
            let same_developer =
                source_developer.is_some() && source_developer == candidate_developer;
            let threshold = if same_developer { 0.72 } else { 0.78 };
            let strong_prefix = source_keys.iter().any(|source| {
                candidate_keys
                    .iter()
                    .any(|candidate| common_prefix_len(source, candidate) >= 4)
            });
            let ranking_score = score + if same_developer { 0.05 } else { 0.0 };
            (score >= threshold && (same_developer || strong_prefix)).then_some((
                app,
                score,
                same_developer,
                ranking_score,
            ))
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|left, right| right.3.total_cmp(&left.3));
    let best = candidates.first()?;
    if candidates.iter().skip(1).any(|candidate| {
        !candidate.0.exe.eq_ignore_ascii_case(&best.0.exe) && best.3 - candidate.3 < 0.05
    }) {
        return None;
    }
    Some(best.0)
}

fn normalized_metadata(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_lowercase)
}

fn developer_metadata_is_comparable(left: &Option<String>, right: &Option<String>) -> bool {
    match (
        developer_metadata_kind(left.as_deref()),
        developer_metadata_kind(right.as_deref()),
    ) {
        (Some(left_kind), Some(right_kind)) => left_kind == right_kind,
        (None, None) => true,
        _ => false,
    }
}

fn developer_metadata_kind(value: Option<&str>) -> Option<&'static str> {
    value.and_then(|value| {
        value
            .strip_prefix("mac-bundle:")
            .map(|_| "mac-bundle")
            .or_else(|| {
                value
                    .strip_prefix("windows-publisher:")
                    .map(|_| "windows-publisher")
            })
    })
}

fn app_match_key(value: &str) -> String {
    let basename = value
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(value)
        .to_lowercase();
    let basename = basename
        .strip_suffix(".exe")
        .or_else(|| basename.strip_suffix(".app"))
        .unwrap_or(basename.as_str());
    basename.chars().filter(|ch| ch.is_alphanumeric()).collect()
}

fn app_match_keys(value: &str) -> Vec<String> {
    let mut keys = Vec::new();
    let key = app_match_key(value);
    if key.len() >= 3 {
        keys.push(key);
    }
    let name = value.rsplit(['/', '\\']).next().unwrap_or(value);
    if name.split('.').count() >= 3 {
        if let Some(component) = name.rsplit('.').next() {
            let component = app_match_key(component);
            if component.len() >= 3 && !matches!(component.as_str(), "app" | "desktop" | "exe") && !keys.contains(&component) {
                keys.push(component);
            }
        }
    }
    keys
}

fn app_match_score(left: &str, right: &str) -> f32 {
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    if left == right {
        return 1.0;
    }
    if left.contains(right) || right.contains(left) {
        let left_len = left.chars().count();
        let right_len = right.chars().count();
        return left_len.min(right_len) as f32 / left_len.max(right_len) as f32;
    }
    let left_chars = left.chars().collect::<Vec<_>>();
    let right_chars = right.chars().collect::<Vec<_>>();
    let distance = levenshtein(&left_chars, &right_chars);
    1.0 - distance as f32 / left_chars.len().max(right_chars.len()) as f32
}

fn common_prefix_len(left: &str, right: &str) -> usize {
    left.chars()
        .zip(right.chars())
        .take_while(|(left, right)| left == right)
        .count()
}

fn levenshtein(left: &[char], right: &[char]) -> usize {
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0; right.len() + 1];
    for (i, &left_char) in left.iter().enumerate() {
        current[0] = i + 1;
        for (j, &right_char) in right.iter().enumerate() {
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + usize::from(left_char != right_char));
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[right.len()]
}

#[cfg(test)]
mod alias_tests {
    use super::{aliases_from, InstalledApp};

    fn entry(id: &str, class: &str, name: &str) -> (String, InstalledApp) {
        let app = InstalledApp {
            name: name.into(),
            exe: class.into(),
            developer: None,
        };
        (id.into(), app)
    }

    #[test]
    fn a_desktop_entry_ties_its_id_to_the_class_it_ends_in() {
        let aliases = aliases_from(&[
            entry("com.example.Notes", "notes", "Notes"),
            entry("notes", "notes", "Notes"),
        ]);
        assert_eq!(
            aliases.get("com.example.notes").map(String::as_str),
            Some("notes")
        );
    }

    #[test]
    fn a_shared_class_or_name_alone_ties_nothing_together() {
        let aliases = aliases_from(&[
            // Two different apps behind one class.
            entry("com.example.Editor", "editor", "Example Editor"),
            entry("editor", "editor", "Other Editor"),
            // A toolkit class says nothing about which app this is.
            entry("com.example.Chat", "electron", "Chat"),
            // The same name under unrelated IDs.
            entry("com.example.Player", "com.example.player", "Player"),
            entry("player", "player", "Player"),
        ]);
        for id in [
            "com.example.editor",
            "com.example.chat",
            "com.example.player",
        ] {
            assert_eq!(aliases.get(id), None, "{id}");
        }
    }
}
