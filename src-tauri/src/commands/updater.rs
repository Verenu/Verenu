use super::*;
use crate::api::update_answers::{self, Answer};
#[cfg(windows)]
use tauri_plugin_shell::ShellExt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InstallOutcome {
    /// The new version is in place, or on Windows ready to go in, and Verenu
    /// restarts by itself.
    #[cfg(desktop)]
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
    automatic: Option<bool>,
) -> Result<Option<crate::api::updater::UpdateInfo>, String> {
    crate::legal_consent::require_network().map_err(|e| e.to_string())?;
    let settings = store::settings_handle(&app)?;
    #[cfg(desktop)]
    crate::background_checks::looked_for_updates();

    match look_for_update(Some(&app), &settings, automatic == Some(true)).await {
        Ok(Found { update, asked }) => {
            if let Some(update) = update.as_ref().filter(|_| asked) {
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

/// The last look of this process, with what this device can install.
#[derive(Clone)]
struct Look { at: i64, channel: crate::api::updater::UpdateChannel, newest: Option<String>, update: Option<crate::api::updater::UpdateInfo> }

static LAST_LOOK: std::sync::Mutex<Option<Look>> = std::sync::Mutex::new(None);

struct Found { update: Option<crate::api::updater::UpdateInfo>, asked: bool }

/// What a check that nobody asked for can tell without GitHub. `None` means it has to ask.
fn known_already(answer: Option<&Answer>, look: Option<&Look>, current: &str, now: i64) -> Option<Option<crate::api::updater::UpdateInfo>> {
    use crate::api::updater::may_be_newer;
    if answer.is_some_and(|answer| answer.is_enough(current, now)) { return Some(None); }
    let look = look.filter(|look| update_answers::is_recent(look.at, now))?;
    let told_more = answer.is_some_and(|answer| look.newest.as_deref().is_none_or(|newest| may_be_newer(&answer.version, newest)));
    (!told_more).then(|| look.update.clone())
}

fn known_now(settings: &store::SettingsHandle, channel: crate::api::updater::UpdateChannel) -> Option<Option<crate::api::updater::UpdateInfo>> {
    let answer = settings.get(store::UPDATE_ANSWERS).and_then(|saved| update_answers::read(&saved, channel));
    let look = LAST_LOOK.lock().unwrap_or_else(|error| error.into_inner()).clone().filter(|look| look.channel == channel);
    known_already(answer.as_ref(), look.as_ref(), &crate::api::updater::current_package_version(), chrono::Utc::now().timestamp())
}

static ANSWERS: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Saves what `change` makes of the known answers. Tells whether there was anything new.
fn change_answers(settings: &store::SettingsHandle, change: impl FnOnce(serde_json::Value) -> Option<serde_json::Value>) -> bool {
    let _one_at_a_time = ANSWERS.lock().unwrap_or_else(|error| error.into_inner());
    let Some(answers) = change(settings.get(store::UPDATE_ANSWERS).unwrap_or_default()) else { return false };
    settings.save_value(store::UPDATE_ANSWERS, answers).inspect_err(|error| log::warn!("could not remember the newest version: {error}")).is_ok()
}

/// Another device says which version is the newest.
pub(crate) fn hear_about_updates(settings: &store::SettingsHandle, key: &str, value: &serde_json::Value) -> bool {
    change_answers(settings, |saved| update_answers::heard(saved, key, value, chrono::Utc::now().timestamp()))
}

/// Right after the start, paired devices need a moment to say what they know.
const OTHERS_ANSWER_WITHIN: std::time::Duration = std::time::Duration::from_secs(20);

/// The update for this device. An automatic check asks GitHub only when nothing recent is known,
/// here or on a paired device, and not while GitHub refuses this network. A button press always
/// asks. `app` is missing when Android checks without the app.
async fn look_for_update(app: Option<&AppHandle>, settings: &store::SettingsHandle, automatic: bool) -> anyhow::Result<Found> {
    use crate::api::github_access;
    let channel = channel_from_settings(settings);
    if automatic {
        static WAITED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !github_access::may_ask_unprompted() { return Ok(Found { update: None, asked: false }); }
        let mut known = known_now(settings, channel);
        let others = app.and_then(|app| app.try_state::<crate::sync::SyncManager>()).is_some_and(|manager| manager.has_peers());
        if known.is_none() && others && !WAITED.swap(true, std::sync::atomic::Ordering::AcqRel) {
            tokio::time::sleep(OTHERS_ANSWER_WITHIN).await;
            known = known_now(settings, channel);
        }
        if let Some(update) = known { return Ok(Found { update, asked: false }); }
        if let Some(limited) = github_access::must_wait() { return Err(limited.into()); }
    }
    let crate::api::updater::Look { newest, update } = crate::api::updater::check(channel).await?;
    let at = chrono::Utc::now().timestamp();
    if let Some(version) = newest.clone() {
        let saved = change_answers(settings, |saved| Some(update_answers::asked(saved, channel, version, at)));
        if let Some(manager) = app.filter(|_| saved).and_then(|app| app.try_state::<crate::sync::SyncManager>()) { manager.mark_dirty(); }
    }
    *LAST_LOOK.lock().unwrap_or_else(|error| error.into_inner()) = Some(Look { at, channel, newest, update: update.clone() });
    Ok(Found { update, asked: true })
}

#[tauri::command]
pub async fn stable_updates_available() -> Result<bool, String> {
    crate::api::updater::stable_available()
        .await
        .map_err(|e| crate::api::user_facing_error(&e))
}

/// The version the daily Android check should announce. Marks it as announced,
/// so neither that check nor the in-app one announces it again.
#[cfg(target_os = "android")]
pub(crate) async fn update_to_announce(
    settings: &store::SettingsHandle,
) -> anyhow::Result<Option<String>> {
    let Some(update) = look_for_update(None, settings, true).await?.update else {
        return Ok(None);
    };
    let saved = |key| settings.get(key).and_then(|value| value.as_str().map(str::to_owned));
    if !should_announce(
        &update.version,
        saved(store::UPDATE_DISMISSED_VERSION).as_deref(),
        saved(store::UPDATE_NOTIFIED_VERSION).as_deref(),
    ) {
        return Ok(None);
    }
    settings
        .save_value(store::UPDATE_NOTIFIED_VERSION, serde_json::json!(update.version))
        .map_err(anyhow::Error::msg)?;
    Ok(Some(update.version))
}

/// Same rule as the in-app check in `src/lib/updates.ts`.
#[cfg(any(target_os = "android", test))]
fn should_announce(version: &str, dismissed: Option<&str>, notified: Option<&str>) -> bool {
    dismissed != Some(version) && notified != Some(version)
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
    let current = crate::api::updater::current_package_version();
    if crate::api::updater::is_older_release(&version, &current) {
        return Err(format!("The newest release here is {version}, which is older than your {current} and may not be able to open your data."));
    }
    let outcome = install_update(app, update.download_url).await?;
    Ok(ReinstallResult { version, outcome })
}

/// Nothing to show is not an error: offline, or a build without a release.
#[tauri::command]
pub async fn get_release_highlights() -> Option<crate::api::updater::ReleaseHighlights> {
    crate::api::updater::current_highlights()
        .await
        .inspect_err(|error| log::info!("no release notes for this version: {error}"))
        .ok()
        .flatten()
}

fn selected_update_channel(app: &AppHandle) -> Result<crate::api::updater::UpdateChannel, String> {
    Ok(channel_from_settings(&store::settings_handle(app)?))
}

fn channel_from_settings(settings: &store::SettingsHandle) -> crate::api::updater::UpdateChannel {
    let preference = settings
        .get(store::BETA_UPDATES_ENABLED)
        .and_then(|v| v.as_bool());
    update_channel(
        preference,
        &crate::api::updater::current_package_version(),
    )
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
    #[cfg(desktop)]
    let installed = download_url.rsplit('/').next().and_then(crate::api::updater::installer_version);
    let result = run_update_install(app.clone(), download_url).await;
    #[cfg(desktop)]
    if matches!(result, Ok(InstallOutcome::Installed)) {
        crate::update_restart::schedule(&app, installed.unwrap_or_default());
    }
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
        let channel = selected_update_channel(&app)?;
        tokio::spawn(async move {
            let _attempt = _attempt;
            crate::system::mac_updater::install(&app, &download_url, channel).await
        })
        .await
        .map_err(|error| format!("Update installation failed: {error}"))?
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

        let channel = selected_update_channel(&app)?;
        crate::system::update_download::progress(&app, "resolving", 0, None);
        let (_, hash) = crate::api::updater::resolve_verified_download(&download_url, channel)
            .await
            .map_err(|error| error.to_string())?;
        let installer = crate::relaunch::StagedInstaller { path: private_update_folder()?.join("Verenu-setup.exe"), sha256: hash };
        let downloaded = crate::system::update_download::download_file(&download_url, &installer.path, &installer.sha256, |phase, done, total| {
            crate::system::update_download::progress(&app, phase, done, total)
        })
        .await;
        if let Err(error) = downloaded {
            installer.discard();
            return Err(error);
        }
        crate::system::update_download::progress(&app, "backing-up", 0, None);
        tokio::task::spawn_blocking(move || {
            let db_path = crate::app_db_path();
            if db_path.exists() {
                if let Ok(conn) = db.lock() {
                    let _ = backup_sqlite_database(&conn, &db_path.with_extension("db.bak"));
                }
            }
        })
        .await
        .map_err(|e| e.to_string())?;
        crate::relaunch::install_after_exit(installer);
        Ok(InstallOutcome::Installed)
    }
}

/// Hands the checked installer to a helper that runs it once this process has
/// ended, and then opens Verenu again if `open_after` is set.
#[cfg(windows)]
pub(crate) fn spawn_update_helper(installer: &crate::relaunch::StagedInstaller, open_after: bool) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    let current_exe = std::env::current_exe().map_err(|error| error.to_string())?;
    // The helper cannot run from the installed binary itself: Windows
    // keeps the helper's image locked, so NSIS would wait forever while
    // trying to replace Verenu.exe. Run a temporary copy instead and
    // pass the real executable path back for the final relaunch.
    let helper_exe = installer.path.with_file_name("Verenu-update.exe");
    let handover = crate::single_instance::InstallHandover::begin();
    let started = std::fs::copy(&current_exe, &helper_exe).and_then(|_| {
        std::process::Command::new(&helper_exe)
            .arg("--apply-update")
            .arg("--update-installer")
            .arg(&installer.path)
            .arg("--update-sha256")
            .arg(&installer.sha256)
            .arg("--update-parent-pid")
            .arg(std::process::id().to_string())
            .arg("--update-target")
            .arg(&current_exe)
            .args((!open_after).then_some("--update-stay-closed"))
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS)
            .spawn()
    });
    if let Err(error) = started {
        installer.discard();
        return Err(error.to_string());
    }
    if let Some(handover) = handover {
        handover.wait_for_helper();
    }
    Ok(())
}

/// Setup takes seconds. Past this, one that hangs must not keep Verenu shut.
#[cfg(windows)]
const INSTALL_LIMIT: std::time::Duration = std::time::Duration::from_secs(5 * 60);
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

    let mut install = crate::single_instance::Install::announce();
    if let Err(err) = apply_downloaded_update(&args, &mut install) {
        early_update_helper_warn(&err);
    }
    // After a setup that hung, Verenu may be open again and in use.
    let already_open = install.launches_are_allowed() && crate::single_instance::is_held();
    install.allow_launches();
    let asked_for = install.launch_was_asked_for();
    let open = !already_open && (!args.stay_closed || asked_for);
    if open && !process_is_running(args.parent_pid) {
        if asked_for {
            crate::update_restart::open_normally();
        }
        if let Err(err) = relaunch_installed_app(&args.target, helper_exe.as_deref()) {
            early_update_helper_warn(&err);
        }
    }
    true
}

#[cfg(windows)]
#[derive(Debug, PartialEq, Eq)]
struct UpdateHelperArgs {
    installer: std::path::PathBuf,
    sha256: String,
    parent_pid: u32,
    target: std::path::PathBuf,
    stay_closed: bool,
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
    let mut sha256 = None;
    let mut stay_closed = false;
    let mut parent_pid = None;
    let mut target = None;
    while let Some(arg) = args.next() {
        match arg.to_string_lossy().as_ref() {
            "--update-installer" => installer = args.next().map(std::path::PathBuf::from),
            "--update-sha256" => sha256 = args.next().and_then(|value| value.into_string().ok()),
            "--update-stay-closed" => stay_closed = true,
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
        sha256: sha256?,
        parent_pid: parent_pid?,
        target: target?,
        stay_closed,
    })
}

#[cfg(windows)]
fn apply_downloaded_update(
    args: &UpdateHelperArgs,
    install: &mut crate::single_instance::Install,
) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    if !args.installer.is_file() {
        return Err("Downloaded update installer is missing.".into());
    }

    if let Err(error) = wait_for_process_exit(args.parent_pid) {
        let _ = std::fs::remove_file(&args.installer);
        return Err(error);
    }

    // It may have waited here for hours since the download was checked.
    if !crate::system::update_download::has_checksum(&args.installer, &args.sha256) {
        let _ = std::fs::remove_file(&args.installer);
        return Err("The downloaded update changed after it was checked, so it was not installed.".into());
    }
    let mut setup = std::process::Command::new(&args.installer)
        .arg("/S")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("Could not start the downloaded update: {e}"))?;
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = setup.try_wait().map_err(|e| format!("Could not follow the update: {e}"))? {
            break status;
        }
        if started.elapsed() > INSTALL_LIMIT && !install.launches_are_allowed() {
            crate::update_restart::open_normally();
            install.allow_launches();
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    };
    let _ = std::fs::remove_file(&args.installer);
    if !status.success() {
        return Err(format!("Update installer exited with status {status}."));
    }
    Ok(())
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
        let result = WaitForSingleObject(handle, 60_000);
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

/// Windows loads libraries from the folder a program runs in first, so the
/// installer must not run from the shared temporary folder.
#[cfg(windows)]
fn private_update_folder() -> Result<std::path::PathBuf, String> {
    let folder = std::env::temp_dir().join(format!("{UPDATE_FOLDER_PREFIX}{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&folder).map_err(|error| format!("Could not make a folder for the update: {error}"))?;
    Ok(folder)
}

#[cfg(windows)]
pub(crate) const UPDATE_FOLDER_PREFIX: &str = "verenu-update-";

/// Removes folders of updates that went in, or never did.
#[cfg(windows)]
pub(crate) fn remove_update_folders() {
    for entry in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
        let ours = entry.file_name().to_str().is_some_and(|name| name.starts_with(UPDATE_FOLDER_PREFIX));
        if ours && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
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
        #[cfg(desktop)]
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
    fn an_automatic_check_asks_github_only_when_nothing_recent_is_known() {
        use super::{known_already, Answer, Look};
        use crate::api::update_answers::LASTS;
        use crate::api::updater::{InstallMode, UpdateChannel, UpdateInfo};
        let now = 1_800_000_000;
        let answer = |ago: i64, version: &str| Answer { at: now - ago, version: version.into(), own: now };
        let update = || UpdateInfo { version: "0.22.0".into(), download_url: String::new(), asset_name: String::new(), install_mode: InstallMode::Install, install_hint: None };
        let look = |ago: i64, newest: &str, update| Look { at: now - ago, channel: UpdateChannel::Beta, newest: Some(newest.into()), update };
        let known = |answer: Option<Answer>, look: Option<Look>| known_already(answer.as_ref(), look.as_ref(), "0.21.0", now).map(|update| update.map(|update| update.version));

        assert_eq!(known(None, None), None);
        assert_eq!(known(Some(answer(60, "0.21.0")), None), Some(None), "opened again");
        assert_eq!(known(Some(answer(LASTS, "0.21.0")), None), None, "too old");
        assert_eq!(known(Some(answer(-3600, "0.21.0")), None), None, "the clock was turned back");
        assert_eq!(known(Some(answer(60, "0.22.0")), None), None, "something newer needs its own look");
        let offered = Some("0.22.0".to_owned());
        assert_eq!(known(Some(answer(60, "0.22.0")), Some(look(60, "0.22.0", Some(update())))), Some(offered));
        assert_eq!(known(Some(answer(60, "0.22.0")), Some(look(60, "0.22.0", None))), Some(None), "nothing for this device");
        assert_eq!(known(Some(answer(60, "0.23.0")), Some(look(90, "0.22.0", Some(update())))), None);
        assert_eq!(known(None, Some(look(LASTS, "0.22.0", Some(update())))), None);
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
    fn an_update_is_announced_once_and_not_after_a_dismissal() {
        assert!(super::should_announce("0.21.0", None, None));
        assert!(super::should_announce("0.21.0", Some("0.20.0"), Some("0.20.0")));
        assert!(!super::should_announce("0.21.0", None, Some("0.21.0")));
        assert!(!super::should_announce("0.21.0", Some("0.21.0"), None));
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
            "--update-sha256".into(),
            "00ff".into(),
            "--update-parent-pid".into(),
            "123".into(),
            "--update-target".into(),
            "C:\\Program Files\\Verenu\\Verenu.exe".into(),
        ])
        .expect("valid helper args");
        assert_eq!(valid.parent_pid, 123);
        assert_eq!(valid.sha256, "00ff");
        assert!(!valid.stay_closed);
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
