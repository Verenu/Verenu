use tauri::{plugin::PluginHandle, AppHandle, Manager, Runtime};

use crate::system::update_download::{download_file, progress};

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
    let result = download_file(url, &path, &expected, |phase, done, total| progress(app, phase, done, total)).await;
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

/// Says that a big sync has started, unless the app is on screen or notifications are off.
pub async fn notify_sync(app: &AppHandle, title: &str, text: &str) -> Result<(), String> {
    app.state::<AndroidUpdater<tauri::Wry>>()
        .0
        .run_mobile_plugin_async("notifySync", serde_json::json!({ "title": title, "text": text }))
        .await
        .map_err(|e| e.to_string())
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
