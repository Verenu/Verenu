//! Replaces the app bundle with the one in a checked release image.
//!
//! macOS ties microphone and Accessibility access to the app's signature. The
//! new bundle therefore has to satisfy the signing requirement of the running
//! one. When it does not, or the app cannot be replaced where it is, the user
//! gets the image to install by hand, as before.
use super::update_download::{download_file, progress};
use crate::commands::InstallOutcome;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tauri::{AppHandle, Manager};

const PREVIOUS_PREFIX: &str = ".Verenu-previous-";
const NEXT_PREFIX: &str = ".Verenu-update-";

fn app_bundle() -> Option<PathBuf> {
    super::mac_app::bundle_path().map(PathBuf::from).filter(|path| path.extension().is_some_and(|extension| extension == "app"))
}

/// False for an image that was never copied out, and for the random read-only
/// place macOS runs a quarantined app from.
fn is_replaceable_location(bundle: &Path) -> bool {
    !bundle.starts_with("/Volumes") && !bundle.components().any(|part| part.as_os_str() == "AppTranslocation")
}

/// The requirement line of `codesign -d -r-`. An ad hoc signature names one
/// exact build, which no other version can match.
fn parse_requirement(output: &str) -> Option<String> {
    output
        .lines()
        .find_map(|line| line.trim_start_matches("# ").strip_prefix("designated => "))
        .map(str::trim)
        .filter(|requirement| !requirement.is_empty() && !requirement.contains("cdhash"))
        .map(str::to_owned)
}

fn signing_requirement(bundle: &Path) -> Option<String> {
    let output = Command::new("/usr/bin/codesign").args(["-d", "-r-"]).arg(bundle).stdin(Stdio::null()).output().ok()?;
    output.status.success().then_some(())?;
    parse_requirement(&String::from_utf8_lossy(&output.stdout))
        .or_else(|| parse_requirement(&String::from_utf8_lossy(&output.stderr)))
}

fn folder_is_writable(folder: &Path) -> bool {
    let probe = folder.join(format!("{NEXT_PREFIX}{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&probe).and_then(|()| std::fs::remove_dir(&probe)).is_ok()
}

pub(crate) fn can_replace_app() -> bool {
    app_bundle().is_some_and(|bundle| {
        is_replaceable_location(&bundle) && bundle.parent().is_some_and(folder_is_writable) && signing_requirement(&bundle).is_some()
    })
}

/// Removes the bundle the last update replaced.
pub(crate) fn remove_previous_app() {
    let Some(folder) = app_bundle().and_then(|bundle| bundle.parent().map(Path::to_path_buf)) else { return };
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_name().to_str().is_some_and(|name| name.starts_with(PREVIOUS_PREFIX) || name.starts_with(NEXT_PREFIX)) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

struct Temporary(PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Mounted(PathBuf);
impl Drop for Mounted {
    fn drop(&mut self) {
        let _ = quiet("/usr/bin/hdiutil").args(["detach", "-force"]).arg(&self.0).status();
    }
}

fn quiet(program: &str) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    command
}

fn run(command: &mut Command, problem: &str) -> Result<(), String> {
    match command.status() {
        Ok(status) if status.success() => Ok(()),
        Ok(status) => Err(format!("{problem} ({status})")),
        Err(error) => Err(format!("{problem}: {error}")),
    }
}

fn open(target: &std::ffi::OsStr) -> Result<InstallOutcome, String> {
    run(quiet("/usr/bin/open").arg(target), "Could not open the update")?;
    Ok(InstallOutcome::DownloadOpened)
}

pub(crate) async fn install(app: &AppHandle, url: &str, channel: crate::api::updater::UpdateChannel) -> Result<InstallOutcome, String> {
    progress(app, "resolving", 0, None);
    if !tokio::task::spawn_blocking(can_replace_app).await.map_err(|error| error.to_string())? {
        return open(url.as_ref());
    }
    let (_, hash) = crate::api::updater::resolve_verified_download(url, channel).await.map_err(|error| error.to_string())?;
    let folder = app
        .path()
        .app_cache_dir()
        .map_err(|error| error.to_string())?
        .join(format!("update-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let folder = Temporary(folder);
    let image = folder.0.join("Verenu.dmg");
    download_file(url, &image, &hash, |phase, done, total| progress(app, phase, done, total)).await?;

    progress(app, "backing-up", 0, None);
    let db = app.state::<crate::DbHandle>().inner().clone();
    let app = app.clone();
    let url = url.to_owned();
    tokio::task::spawn_blocking(move || {
        {
            let conn = db.lock().map_err(|_| "Could not lock the database for the update backup.".to_owned())?;
            crate::commands::backup_sqlite_database(&conn, &crate::app_db_path().with_extension("db.bak"))
                .map_err(|error| format!("Could not back up Verenu data. Nothing was installed: {error}"))?;
        }
        progress(&app, "installing", 0, None);
        match replace(&image, &folder.0) {
            Ok(()) => Ok(InstallOutcome::Installed),
            Err(error) => {
                log::warn!("could not replace the app, opening the download instead: {error}");
                open(url.as_ref())
            }
        }
    })
    .await
    .map_err(|error| error.to_string())?
}

fn swap(one: &Path, other: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;
    let name = |path: &Path| std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(std::io::Error::other);
    let (one, other) = (name(one)?, name(other)?);
    match unsafe { libc::renamex_np(one.as_ptr(), other.as_ptr(), libc::RENAME_SWAP) } {
        0 => Ok(()),
        _ => Err(std::io::Error::last_os_error()),
    }
}

fn replace(image: &Path, folder: &Path) -> Result<(), String> {
    let bundle = app_bundle().ok_or("Verenu is not running from an app bundle")?;
    let parent = bundle.parent().ok_or("The app has no folder")?;
    let requirement = signing_requirement(&bundle).ok_or("The running app has no lasting signature")?;
    let mount = folder.join("image");
    std::fs::create_dir(&mount).map_err(|error| error.to_string())?;
    run(
        quiet("/usr/bin/hdiutil").args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]).arg(&mount).arg(image),
        "Could not open the image",
    )?;
    let mounted = Mounted(mount);
    let id = uuid::Uuid::new_v4();
    let next = Temporary(parent.join(format!("{NEXT_PREFIX}{id}.app")));
    run(quiet("/usr/bin/ditto").arg(mounted.0.join("Verenu.app")).arg(&next.0), "Could not copy the new app")?;
    drop(mounted);
    run(
        quiet("/usr/bin/codesign").args(["--verify", "--deep", "--strict"]).arg(format!("-R={requirement}")).arg(&next.0),
        "The new app is not signed like this one",
    )?;
    let previous = parent.join(format!("{PREVIOUS_PREFIX}{id}.app"));
    // In one step, so a power cut never leaves the folder without an app.
    if swap(&next.0, &bundle).is_ok() {
        if let Err(error) = std::fs::rename(&next.0, &previous) {
            log::warn!("could not keep the previous app: {error}");
        }
        return Ok(());
    }
    // Not every file system can swap.
    std::fs::rename(&bundle, &previous).map_err(|error| format!("Could not move the old app: {error}"))?;
    if let Err(error) = std::fs::rename(&next.0, &bundle) {
        let restored = std::fs::rename(&previous, &bundle);
        return Err(format!("Could not move the new app in: {error}; old app put back: {}", restored.is_ok()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_lasting_signature_allows_replacement() {
        let signed = "Executable=/Applications/Verenu.app/Contents/MacOS/Verenu\ndesignated => identifier \"com.verenu.app\" and certificate leaf = H\"00ff\"\n";
        assert_eq!(parse_requirement(signed).as_deref(), Some("identifier \"com.verenu.app\" and certificate leaf = H\"00ff\""));
        assert_eq!(parse_requirement("# designated => cdhash H\"00ff\"\n"), None);
        assert_eq!(parse_requirement(""), None);
    }

    #[test]
    fn images_and_translocated_apps_are_not_replaced() {
        assert!(is_replaceable_location(Path::new("/Applications/Verenu.app")));
        assert!(!is_replaceable_location(Path::new("/Volumes/Verenu/Verenu.app")));
        assert!(!is_replaceable_location(Path::new("/private/var/folders/x/AppTranslocation/y/d/Verenu.app")));
    }
}
