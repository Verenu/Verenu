use super::*;
#[cfg(any(target_os = "macos", windows))]
use tauri_plugin_shell::ShellExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallOutcome {
    #[cfg(target_os = "linux")]
    Installed,
    #[cfg(target_os = "android")]
    InstallerOpened,
    DownloadOpened,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReinstallResult {
    version: String,
    outcome: InstallOutcome,
}

#[tauri::command]
pub async fn check_for_update(
    app: AppHandle,
) -> Result<Option<crate::api::updater::UpdateInfo>, String> {
    crate::legal_consent::require_network().map_err(|e| e.to_string())?;
    let channel = selected_update_channel(&app)?;

    match crate::api::updater::check(channel).await {
        Ok(update) => {
            if let Some(update) = &update {
                crate::analytics::with(&app, |analytics| {
                    analytics.updater_event(
                        "update_available",
                        Some(env!("CARGO_PKG_VERSION")),
                        Some(&update.version),
                    );
                });
            }
            Ok(update)
        }
        Err(e) => {
            log::warn!("Update check failed: {e}");
            let category = crate::analytics::FailureCategory::from_provider_error("github", &e);
            // Being offline is not an app error.
            if !matches!(category, crate::analytics::FailureCategory::Network | crate::analytics::FailureCategory::Timeout) {
                crate::analytics::with(&app, |analytics| {
                    analytics.capture_failure(
                        crate::analytics::ErrorDomain::Updater,
                        "update_check_failed",
                        category,
                        "updater",
                    );
                });
            }
            Err(crate::api::user_facing_error(&e))
        }
    }
}

#[tauri::command]
pub async fn reinstall_latest_update(app: AppHandle) -> Result<ReinstallResult, String> {
    crate::legal_consent::require_network().map_err(|e| e.to_string())?;
    let channel = selected_update_channel(&app)?;
    let update = crate::api::updater::latest_installable(channel)
        .await
        .map_err(|e| format!("Could not look up the latest release: {e}"))?
        .ok_or_else(|| "No compatible release asset is available for this device.".to_string())?;
    let version = update.version.clone();
    let outcome = install_update(app, update.download_url).await?;
    Ok(ReinstallResult { version, outcome })
}

fn selected_update_channel(app: &AppHandle) -> Result<crate::api::updater::UpdateChannel, String> {
    let handle = store::settings_handle(app)?;
    let preference = handle
        .get(store::BETA_UPDATES_ENABLED)
        .and_then(|v| v.as_bool());
    Ok(update_channel(
        preference,
        &crate::api::updater::current_package_version(),
    ))
}

fn update_channel(preference: Option<bool>, version: &str) -> crate::api::updater::UpdateChannel {
    if preference.unwrap_or_else(|| crate::api::updater::is_beta_version(version)) {
        crate::api::updater::UpdateChannel::Beta
    } else {
        crate::api::updater::UpdateChannel::Stable
    }
}

/// The version in an official release download address, such as `v0.21.0`.
fn version_from_download_url(url: &str) -> Option<&str> {
    let tag = url.split("/releases/download/").nth(1)?.split('/').next()?;
    Some(tag.strip_prefix('v').unwrap_or(tag))
}

#[cfg(test)]
#[test]
fn update_version_comes_from_the_release_tag() {
    assert_eq!(
        version_from_download_url("https://github.com/x/y/releases/download/v0.21.0/Verenu.AppImage"),
        Some("0.21.0")
    );
    assert_eq!(version_from_download_url("https://example.com/file"), None);
}

#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    download_url: String,
) -> Result<InstallOutcome, String> {
    let target = version_from_download_url(&download_url).map(str::to_owned);
    let current = Some(env!("CARGO_PKG_VERSION"));
    crate::analytics::with(&app, |analytics| {
        analytics.updater_event("install_requested", current, target.as_deref());
    });
    let result = run_update_install(app.clone(), download_url).await;
    if result.is_err() {
        crate::analytics::with(&app, |analytics| {
            analytics.updater_event("install_failed", current, target.as_deref());
            analytics.capture_failure(
                crate::analytics::ErrorDomain::Updater,
                "update_install_failed",
                crate::analytics::FailureCategory::Internal,
                "updater",
            );
        });
    }
    result
}

async fn run_update_install(app: AppHandle, download_url: String) -> Result<InstallOutcome, String> {
    let _consent = crate::legal_consent::network_permit().await.map_err(|error| error.to_string())?;
    static INSTALL_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _attempt = INSTALL_LOCK.try_lock().map_err(|_| {
        "An update is already in progress. Wait for it to finish before trying again.".to_owned()
    })?;
    if !crate::api::updater::is_authorized_release_asset_url(&download_url) {
        return Err("Verenu blocked this update because it is not from an official release. Check for updates again in Settings > About.".into());
    }

    #[cfg(target_os = "macos")]
    {
        #[allow(deprecated)]
        app.shell()
            .open(download_url, None)
            .map_err(|e| e.to_string())?;
        Ok(InstallOutcome::DownloadOpened)
    }

    #[cfg(target_os = "linux")]
    {
        let channel = selected_update_channel(&app)?;
        // Keep the installation lock until the work finishes, even if the
        // invoking webview disconnects.
        tokio::spawn(async move {
            let _attempt = _attempt;
            crate::system::linux_updater::install(&app, &download_url, channel).await
        })
        .await
        .map_err(|error| format!("Update installation failed: {error}"))?
    }

    #[cfg(target_os = "android")]
    {
        crate::android::updater::install(&app, &download_url, selected_update_channel(&app)?).await
    }

    #[cfg(not(any(windows, target_os = "macos", target_os = "linux", target_os = "android")))]
    {
        let _ = (&app, &download_url);
        Err("In-app update installation is unavailable on this platform. Download the latest Verenu release and install it with your usual package manager.".into())
    }

    #[cfg(windows)]
    {
        use std::io::Write;
        use std::os::windows::process::CommandExt;

        // MSI packages are valid release assets but do not support NSIS's
        // `/S` switch. Let Windows download/open them normally instead of
        // pretending they can use the in-app silent installer.
        if !is_silent_nsis_setup_url(&download_url) {
            #[allow(deprecated)]
            app.shell()
                .open(download_url, None)
                .map_err(|e| e.to_string())?;
            return Ok(InstallOutcome::DownloadOpened);
        }

        let db = app.state::<DbHandle>().inner().clone();

        let request = crate::api::client::get()
            .get(&download_url)
            .header("User-Agent", "verenu")
            .send();
        let response = crate::legal_consent::while_network_allowed(request).await.map_err(|error| error.to_string())?
            .map_err(|error| crate::api::updater::request_error_message(&error))?
            .error_for_status()
            .map_err(|error| crate::api::updater::request_error_message(&error))?;
        let bytes = crate::legal_consent::while_network_allowed(response.bytes()).await.map_err(|error| error.to_string())?
            .map_err(|error| crate::api::updater::request_error_message(&error))?;

        tokio::task::spawn_blocking(move || -> Result<(), String> {
            let db_path = crate::app_db_path();
            if db_path.exists() {
                let lock_result = db.lock();
                if let Ok(conn) = lock_result {
                    let backup_path = db_path.with_extension("db.bak");
                    let _ = backup_sqlite_database(&conn, &backup_path);
                }
            }

            let installer = unique_update_installer_path()?;
            let mut f = match std::fs::File::create(&installer) {
                Ok(file) => file,
                Err(error) => return Err(error.to_string()),
            };
            if let Err(error) = f.write_all(&bytes) {
                let _ = std::fs::remove_file(&installer);
                return Err(error.to_string());
            }
            drop(f);

            let current_exe = match std::env::current_exe() {
                Ok(exe) => exe,
                Err(error) => {
                    let _ = std::fs::remove_file(&installer);
                    return Err(error.to_string());
                }
            };
            // The helper cannot run from the installed binary itself: Windows
            // keeps the helper's image locked, so NSIS would wait forever while
            // trying to replace Verenu.exe. Run a temporary copy instead and
            // pass the real executable path back for the final relaunch.
            let helper_exe = match unique_update_helper_path() {
                Ok(path) => path,
                Err(error) => {
                    let _ = std::fs::remove_file(&installer);
                    return Err(error);
                }
            };
            if let Err(error) = std::fs::copy(&current_exe, &helper_exe) {
                let _ = std::fs::remove_file(&installer);
                let _ = std::fs::remove_file(&helper_exe);
                return Err(error.to_string());
            }
            let parent_pid = std::process::id().to_string();
            if let Err(err) = std::process::Command::new(&helper_exe)
                .arg("--apply-update")
                .arg("--update-installer")
                .arg(&installer)
                .arg("--update-parent-pid")
                .arg(parent_pid)
                .arg("--update-target")
                .arg(&current_exe)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
                .spawn()
            {
                let _ = std::fs::remove_file(&installer);
                let _ = std::fs::remove_file(&helper_exe);
                return Err(err.to_string());
            }

            Ok(())
        })
        .await
        .map_err(|e| e.to_string())??;

        // `exit` skips the normal shutdown path.
        crate::analytics::with(&app, |analytics| analytics.finish_on_exit());
        log::logger().flush();
        std::process::exit(0)
    }
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;

#[cfg(windows)]
pub(crate) fn run_update_helper_if_requested() -> bool {
    let Some(args) = parse_update_helper_args(std::env::args_os().skip(1)) else {
        return false;
    };
    let helper_exe = std::env::current_exe().ok();

    if let Err(err) = apply_downloaded_update(&args, helper_exe.as_deref()) {
        early_update_helper_warn(&err);
        if !process_is_running(args.parent_pid) {
            let _ = relaunch_installed_app(&args.target, helper_exe.as_deref());
        }
    }
    true
}

#[cfg(windows)]
#[derive(Debug, PartialEq, Eq)]
struct UpdateHelperArgs {
    installer: std::path::PathBuf,
    parent_pid: u32,
    target: std::path::PathBuf,
}

#[cfg(windows)]
fn parse_update_helper_args<I>(args: I) -> Option<UpdateHelperArgs>
where
    I: IntoIterator<Item = std::ffi::OsString>,
{
    let mut args = args.into_iter();
    if args.next()?.to_string_lossy() != "--apply-update" {
        return None;
    }

    let mut installer = None;
    let mut parent_pid = None;
    let mut target = None;
    while let Some(arg) = args.next() {
        match arg.to_string_lossy().as_ref() {
            "--update-installer" => installer = args.next().map(std::path::PathBuf::from),
            "--update-parent-pid" => {
                parent_pid = args
                    .next()
                    .and_then(|value| value.to_string_lossy().parse::<u32>().ok())
            }
            "--update-target" => target = args.next().map(std::path::PathBuf::from),
            _ => return None,
        }
    }

    Some(UpdateHelperArgs {
        installer: installer?,
        parent_pid: parent_pid?,
        target: target?,
    })
}

#[cfg(windows)]
fn apply_downloaded_update(
    args: &UpdateHelperArgs,
    helper_exe: Option<&std::path::Path>,
) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    if !args.installer.is_file() {
        return Err("Downloaded update installer is missing.".into());
    }

    if let Err(error) = wait_for_process_exit(args.parent_pid) {
        let _ = std::fs::remove_file(&args.installer);
        return Err(error);
    }

    let status = std::process::Command::new(&args.installer)
        .arg("/S")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    let _ = std::fs::remove_file(&args.installer);
    let status = status.map_err(|e| format!("Could not start the downloaded update: {e}"))?;
    if !status.success() {
        return Err(format!("Update installer exited with status {status}."));
    }

    relaunch_installed_app(&args.target, helper_exe)
}

#[cfg(windows)]
fn wait_for_process_exit(pid: u32) -> Result<(), String> {
    use windows::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };

    unsafe {
        let handle = match OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            Ok(handle) => handle,
            Err(err)
                if err.code() == windows::core::HRESULT::from_win32(ERROR_INVALID_PARAMETER.0) =>
            {
                return Ok(());
            }
            Err(err) => return Err(format!("Could not wait for Verenu to close: {err}")),
        };
        let result = WaitForSingleObject(handle, 15_000);
        let _ = CloseHandle(handle);
        if result != WAIT_OBJECT_0 {
            return Err("Verenu did not finish closing before the update timed out.".into());
        }
    }
    Ok(())
}

#[cfg(windows)]
fn process_is_running(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{
        OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    };

    unsafe {
        match OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            Ok(handle) => {
                let wait_result = WaitForSingleObject(handle, 0);
                let _ = CloseHandle(handle);
                wait_result == WAIT_TIMEOUT
            }
            Err(error)
                if error.code()
                    == windows::core::HRESULT::from_win32(ERROR_INVALID_PARAMETER.0) =>
            {
                false
            }
            Err(_) => true,
        }
    }
}

#[cfg(windows)]
fn relaunch_installed_app(
    target: &std::path::Path,
    helper_exe: Option<&std::path::Path>,
) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    let mut command = std::process::Command::new(target);
    if let Some(helper_exe) = helper_exe {
        command.arg(format!(
            "--cleanup-update-helper={}",
            helper_exe.to_string_lossy()
        ));
    }
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
        .spawn()
        .map_err(|e| format!("Could not relaunch Verenu after the update: {e}"))?;
    Ok(())
}

#[cfg(windows)]
fn unique_update_installer_path() -> Result<std::path::PathBuf, String> {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    Ok(std::env::temp_dir().join(format!("verenu-update-{}-{nonce}.exe", std::process::id())))
}

#[cfg(windows)]
fn unique_update_helper_path() -> Result<std::path::PathBuf, String> {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    Ok(std::env::temp_dir().join(format!(
        "verenu-update-helper-{}-{nonce}.exe",
        std::process::id()
    )))
}

#[cfg(windows)]
fn early_update_helper_warn(message: &str) {
    use windows::core::PCWSTR;
    use windows::Win32::System::Diagnostics::Debug::OutputDebugStringW;

    let mut wide: Vec<u16> = format!("Verenu update helper: {message}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe { OutputDebugStringW(PCWSTR(wide.as_mut_ptr())) };
}

#[cfg(any(test, windows))]
fn is_silent_nsis_setup_url(url: &str) -> bool {
    reqwest::Url::parse(url)
        .ok()
        .is_some_and(|parsed| parsed.path().to_ascii_lowercase().ends_with("-setup.exe"))
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn backup_sqlite_database(
    conn: &rusqlite::Connection,
    backup_path: &std::path::Path,
) -> Result<(), String> {
    let temp_path = backup_path.with_extension(format!("backup-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| {
        let mut sanitized = rusqlite::Connection::open_in_memory().map_err(|e| e.to_string())?;
        {
            let backup = rusqlite::backup::Backup::new(conn, &mut sanitized).map_err(|e| e.to_string())?;
            if !matches!(backup.step(-1).map_err(|e| e.to_string())?, rusqlite::backup::StepResult::Done) {
                return Err("Could not complete the in-memory backup".to_string());
            }
        }
        sanitized.execute_batch("PRAGMA secure_delete = ON; PRAGMA temp_store = MEMORY;").map_err(|e| e.to_string())?;
        for table in ["agent_library_changes", "library_usage_daily", "library_usage_coverage"] {
            let exists: bool = sanitized.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
                [table], |row| row.get(0),
            ).map_err(|e| e.to_string())?;
            if exists {
                sanitized.execute(&format!("DELETE FROM {table}"), []).map_err(|e| e.to_string())?;
            }
        }
        sanitized.execute_batch("VACUUM;").map_err(|e| e.to_string())?;
        let mut output = rusqlite::Connection::open(&temp_path).map_err(|e| e.to_string())?;
        {
            let backup = rusqlite::backup::Backup::new(&sanitized, &mut output).map_err(|e| e.to_string())?;
            if !matches!(backup.step(-1).map_err(|e| e.to_string())?, rusqlite::backup::StepResult::Done) {
                return Err("Could not complete the sanitized backup".to_string());
            }
        }
        drop(output);
        std::fs::rename(&temp_path, backup_path).map_err(|e| e.to_string())
    })();
    if result.is_err() { let _ = std::fs::remove_file(&temp_path); }
    result
}

#[cfg(test)]
mod tests {
    use super::{is_silent_nsis_setup_url, InstallOutcome, ReinstallResult};

    #[test]
    fn install_outcomes_serialize_as_frontend_contract_values() {
        #[cfg(target_os = "linux")]
        assert_eq!(
            serde_json::to_value(InstallOutcome::Installed).unwrap(),
            "installed"
        );
        assert_eq!(
            serde_json::to_value(InstallOutcome::DownloadOpened).unwrap(),
            "downloadOpened"
        );
        assert_eq!(
            serde_json::to_value(ReinstallResult {
                version: "0.21.0".into(),
                outcome: InstallOutcome::DownloadOpened,
            }).unwrap(),
            serde_json::json!({ "version": "0.21.0", "outcome": "downloadOpened" })
        );
    }

    #[test]
    fn explicit_beta_opt_out_returns_to_stable_on_a_beta_install() {
        use crate::api::updater::UpdateChannel::{Beta, Stable};
        assert_eq!(
            super::update_channel(Some(false), "0.20.0-nightly.20261005"),
            Stable
        );
        assert_eq!(super::update_channel(Some(true), "0.20.0"), Beta);
        assert_eq!(super::update_channel(None, "0.20.0-beta.1"), Beta);
        assert_eq!(super::update_channel(None, "0.20.0"), Stable);
    }

    #[test]
    fn only_nsis_setup_urls_use_the_silent_installer_handoff() {
        assert!(is_silent_nsis_setup_url(
            "https://github.com/Verenu/Verenu/releases/download/v0.16.0/Verenu_0.16.0_x64-setup.exe"
        ));
        assert!(!is_silent_nsis_setup_url(
            "https://github.com/Verenu/Verenu/releases/download/v0.16.0/Verenu_0.16.0_x64_en-US.msi"
        ));
        assert!(!is_silent_nsis_setup_url(
            "https://github.com/Verenu/Verenu/releases/download/v0.16.0/Verenu-portable.exe"
        ));
    }

    #[cfg(windows)]
    #[test]
    fn update_helper_requires_complete_and_exact_arguments() {
        use super::parse_update_helper_args;

        let valid = parse_update_helper_args([
            "--apply-update".into(),
            "--update-installer".into(),
            "C:\\Temp\\verenu-update.exe".into(),
            "--update-parent-pid".into(),
            "123".into(),
            "--update-target".into(),
            "C:\\Program Files\\Verenu\\Verenu.exe".into(),
        ])
        .expect("valid helper args");
        assert_eq!(valid.parent_pid, 123);
        assert_eq!(
            valid.installer,
            std::path::PathBuf::from("C:\\Temp\\verenu-update.exe")
        );
        assert_eq!(
            valid.target,
            std::path::PathBuf::from("C:\\Program Files\\Verenu\\Verenu.exe")
        );

        assert!(parse_update_helper_args(["--apply-update".into()]).is_none());
        assert!(parse_update_helper_args([
            "--apply-update".into(),
            "--update-installer".into(),
            "C:\\Temp\\verenu-update.exe".into(),
            "--unexpected".into(),
        ])
        .is_none());
    }
}
