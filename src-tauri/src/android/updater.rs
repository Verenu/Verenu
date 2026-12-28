use sha2::{Digest, Sha256};
use tauri::{plugin::PluginHandle, AppHandle, Emitter, Manager, Runtime};
use tokio::io::AsyncWriteExt;

struct AndroidUpdater<R: Runtime>(PluginHandle<R>);

#[derive(serde::Deserialize)]
struct Prepared {
    directory: String,
}

pub fn init<R: Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("verenu-updater")
        .setup(|app, api| {
            app.manage(AndroidUpdater(api.register_android_plugin(
                "com.verenu.app",
                "VerenuUpdaterPlugin",
            )?));
            Ok(())
        })
        .build()
}

fn progress(app: &AppHandle, phase: &str, downloaded: u64, total: Option<u64>) {
    let _ = app.emit(
        "verenu:update-progress",
        serde_json::json!({
            "phase": phase, "downloaded": downloaded, "total": total,
        }),
    );
}

pub async fn install(
    app: &AppHandle,
    url: &str,
    channel: crate::api::updater::UpdateChannel,
) -> Result<crate::commands::InstallOutcome, String> {
    let plugin = app.state::<AndroidUpdater<tauri::Wry>>();
    let prepared: Prepared = plugin
        .0
        .run_mobile_plugin_async("prepare", serde_json::json!({}))
        .await
        .map_err(|e| e.to_string())?;
    progress(app, "resolving", 0, None);
    let (_, expected) = crate::api::updater::resolve_verified_download(url, channel)
        .await
        .map_err(|e| crate::api::user_facing_error(&e))?;
    let path = std::path::Path::new(&prepared.directory).join("update.apk");
    let result = download(app, url, &path, &expected).await;
    if let Err(error) = result {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(error);
    }
    let handoff: Result<(), _> = plugin
        .0
        .run_mobile_plugin_async("install", serde_json::json!({}))
        .await;
    if let Err(error) = handoff {
        let _ = tokio::fs::remove_file(&path).await;
        return Err(error.to_string());
    }
    Ok(crate::commands::InstallOutcome::InstallerOpened)
}

/// Posts the same notification as the daily check, so there is never a second
/// one and an update clears it.
pub async fn notify(app: &AppHandle, version: &str) -> Result<(), String> {
    app.state::<AndroidUpdater<tauri::Wry>>()
        .0
        .run_mobile_plugin_async("notify", serde_json::json!({ "version": version }))
        .await
        .map_err(|e| e.to_string())
}

async fn download(
    app: &AppHandle,
    url: &str,
    path: &std::path::Path,
    expected: &str,
) -> Result<(), String> {
    let _consent = crate::legal_consent::network_permit().await.map_err(|e| e.to_string())?;
    const LIMIT: u64 = 1024 * 1024 * 1024;
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .read_timeout(std::time::Duration::from_secs(60))
        .timeout(std::time::Duration::from_secs(30 * 60))
        .build()
        .map_err(|e| e.to_string())?;
    let request = client
        .get(url)
        .header("User-Agent", "verenu")
        .send();
    let mut response = crate::legal_consent::while_network_allowed(request).await.map_err(|error| error.to_string())?
        .map_err(|e| crate::api::updater::request_error_message(&e))?
        .error_for_status()
        .map_err(|e| crate::api::updater::request_error_message(&e))?;
    let total = response.content_length();
    if total.is_some_and(|size| size > LIMIT) {
        return Err("The update exceeds the 1 GiB download limit.".into());
    }
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .await
        .map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut downloaded = 0;
    let mut last_event = std::time::Instant::now();
    progress(app, "downloading", 0, total);
    while let Some(chunk) = crate::legal_consent::while_network_allowed(response.chunk())
        .await.map_err(|error| error.to_string())?
        .map_err(|e| crate::api::updater::request_error_message(&e))?
    {
        downloaded += chunk.len() as u64;
        if downloaded > LIMIT {
            return Err("The update exceeds the 1 GiB download limit.".into());
        }
        hash.update(&chunk);
        file.write_all(&chunk).await.map_err(|e| e.to_string())?;
        if last_event.elapsed() >= std::time::Duration::from_millis(200) {
            progress(app, "downloading", downloaded, total);
            last_event = std::time::Instant::now();
        }
    }
    file.sync_all().await.map_err(|e| e.to_string())?;
    progress(app, "verifying", downloaded, total);
    if downloaded == 0 || format!("{:x}", hash.finalize()) != expected {
        return Err("The APK checksum did not match. Installation was blocked. Try again.".into());
    }
    Ok(())
}

/// Runs the shared update check for `VerenuUpdateJob`, with or without the app
/// open. Returns the version to announce, or null.
#[no_mangle]
pub extern "system" fn Java_com_verenu_app_VerenuUpdateJob_updateToAnnounce<'local>(
    mut env: jni::JNIEnv<'local>,
    _job: jni::objects::JObject<'local>,
    data_dir: jni::objects::JString<'local>,
) -> jni::sys::jstring {
    let version = env
        .get_string(&data_dir)
        .map(String::from)
        .map_err(anyhow::Error::from)
        .and_then(|data_dir| update_to_announce(std::path::Path::new(&data_dir)));
    match version {
        Ok(Some(version)) => env
            .new_string(version)
            .map(|version| version.into_raw())
            .unwrap_or(std::ptr::null_mut()),
        Ok(None) => std::ptr::null_mut(),
        Err(error) => {
            log::warn!("Daily update check failed: {error}");
            std::ptr::null_mut()
        }
    }
}

fn update_to_announce(data_dir: &std::path::Path) -> anyhow::Result<Option<String>> {
    // The next start wipes these files, so leave them alone.
    if crate::legal_deletion::marker_path(data_dir).try_exists()? {
        return Ok(None);
    }
    // The app sets the same value when it starts.
    std::env::set_var("VERENU_APP_DATA_DIR_OVERRIDE", data_dir);
    let settings = crate::data::store::SettingsHandle::shared().map_err(anyhow::Error::msg)?;
    crate::legal_consent::install_network_settings(settings.clone());
    tauri::async_runtime::block_on(crate::commands::update_to_announce(&settings))
}
