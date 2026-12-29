//! Fetches an update and checks it before anything is installed.
use sha2::{Digest, Sha256};
use std::path::Path;
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncWriteExt;

use crate::api::fetch::Download;

pub(crate) const MAX_DOWNLOAD: u64 = 1024 * 1024 * 1024;

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    phase: &'static str,
    downloaded: u64,
    total: Option<u64>,
}

pub(crate) fn progress(app: &AppHandle, phase: &'static str, downloaded: u64, total: Option<u64>) {
    let _ = app.emit(
        "verenu:update-progress",
        Progress {
            phase,
            downloaded,
            total,
        },
    );
}

/// Whether the file on disk still is the one that was checked.
#[cfg(any(test, windows))]
pub(crate) fn has_checksum(path: &Path, expected: &str) -> bool {
    let mut hash = Sha256::new();
    std::fs::File::open(path).and_then(|mut file| std::io::copy(&mut file, &mut hash)).is_ok()
        && format!("{:x}", hash.finalize()).eq_ignore_ascii_case(expected)
}

/// A weak signal may take its time. A broken connection goes on where it stopped.
pub(crate) async fn download_file(
    url: &str,
    destination: &Path,
    expected: &str,
    mut report: impl FnMut(&'static str, u64, Option<u64>),
) -> Result<(), String> {
    let _consent = crate::legal_consent::network_permit().await.map_err(|e| e.to_string())?;
    let network = |error: &reqwest::Error| crate::api::updater::request_error_message(error);
    let mut download = crate::legal_consent::while_network_allowed(Download::start(url, 0))
        .await.map_err(|error| error.to_string())?.map_err(|error| network(&error))?;
    let total = download.total();
    if total.is_some_and(|size| size > MAX_DOWNLOAD) {
        return Err("The update exceeds the 1 GiB download limit.".into());
    }
    let mut options = tokio::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let mut file = options
        .open(destination)
        .await
        .map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut last_event = std::time::Instant::now();
    report("downloading", 0, total);
    while let Some(chunk) = crate::legal_consent::while_network_allowed(download.chunk())
        .await.map_err(|error| error.to_string())?.map_err(|error| network(&error))?
    {
        if download.at() > MAX_DOWNLOAD {
            return Err("The update exceeds the 1 GiB download limit.".into());
        }
        hash.update(&chunk);
        file.write_all(&chunk)
            .await
            .map_err(|e| format!("Could not save the update. Check free disk space: {e}"))?;
        if last_event.elapsed() >= std::time::Duration::from_millis(250) {
            report("downloading", download.at(), total);
            last_event = std::time::Instant::now();
        }
    }
    let downloaded = download.at();
    report("verifying", downloaded, total);
    if downloaded == 0
        || total.is_some_and(|size| size != downloaded)
        || format!("{:x}", hash.finalize()) != expected
    {
        return Err("The download was damaged or incomplete, so nothing was installed. Try again.".into());
    }
    file.sync_all().await.map_err(|e| e.to_string())?;
    Ok(())
}
