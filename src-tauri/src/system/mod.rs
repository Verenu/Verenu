#[cfg(not(target_os = "android"))]
pub(crate) mod app_names;
pub mod apps;
pub mod connectivity;
pub mod diagnostics;
pub mod diagnostic_journal;
pub mod dictation_records;
mod fixed_word;
pub mod icons;
pub mod logger;
#[cfg(target_os = "linux")]
pub(crate) mod output_duck;
#[cfg(target_os = "macos")]
pub mod mac_app;
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub mod linux_proc;
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
pub(crate) mod lazy_webkit;
#[cfg(target_os = "linux")]
pub mod linux_titlebar;
#[cfg(target_os = "linux")]
pub mod linux_webview;
pub(crate) mod update_download;
#[cfg(target_os = "macos")]
pub(crate) mod mac_updater;
#[cfg(target_os = "linux")]
pub mod linux_updater;
mod log_files;
pub mod media_control;
pub mod memory;
pub mod notify;
pub mod omarchy_theme;
#[cfg(target_os = "linux")]
pub(crate) mod plain_theme;
pub mod platform;
pub mod public_log;
pub mod session;
pub mod t3_dictionary;
pub mod t3_skills;
pub mod text;
pub mod volume;
#[cfg(target_os = "windows")]
pub mod windows_titlebar;
#[cfg(not(target_os = "windows"))]
pub mod windows_titlebar {
    #[cfg(target_os = "linux")]
    #[tauri::command]
    pub fn get_native_titlebar_metrics(
        window: tauri::WebviewWindow,
    ) -> Result<super::linux_titlebar::TitleBarMetrics, String> {
        super::linux_titlebar::metrics(&window)
    }

    #[cfg(not(target_os = "linux"))]
    #[tauri::command]
    pub fn get_native_titlebar_metrics() -> Result<(), String> {
        Err("native title bar metrics are unavailable on this platform".to_owned())
    }

    #[cfg(target_os = "linux")]
    #[tauri::command]
    pub fn set_native_titlebar_theme(window: tauri::WebviewWindow, dark: bool) {
        super::linux_titlebar::apply_theme(&window, dark);
    }

    #[cfg(not(target_os = "linux"))]
    #[tauri::command]
    #[allow(clippy::too_many_arguments)]
    pub fn set_native_titlebar_theme(
        _window: tauri::WebviewWindow,
        _dark: bool,
        _surface: Option<String>,
        _text: Option<String>,
        _border: Option<String>,
        _hover: Option<String>,
        _sidebar_surface: Option<String>,
        _sidebar_width: Option<String>,
    ) {
    }
}

#[cfg_attr(not(desktop), allow(dead_code))]
pub(crate) fn local_model_download_running(app: &tauri::AppHandle) -> bool {
    use tauri::Manager;

    app.state::<crate::local_stt::LocalTranscriptionManager>().is_downloading()
        || app.state::<crate::local_llm::LocalLlmManager>().is_downloading()
}

/// A model in memory answers at once. Loading it again would slow down the next dictation.
#[cfg(target_os = "linux")]
pub(crate) fn local_model_loaded(app: &tauri::AppHandle) -> bool {
    use tauri::Manager;

    let stt = app.state::<crate::local_stt::LocalTranscriptionManager>().state();
    let llm = app.state::<crate::local_llm::LocalLlmManager>().state();
    stt.is_loaded || stt.is_loading || llm.is_loaded || llm.is_loading
}

pub(crate) fn shutdown_local_models(app: &tauri::AppHandle) {
    use std::sync::atomic::Ordering;
    use tauri::Manager;

    let llm = app.state::<crate::local_llm::LocalLlmManager>();
    llm.shutdown_signal.store(true, Ordering::Relaxed);
    llm.unload(app);

    let stt = app.state::<crate::local_stt::LocalTranscriptionManager>();
    stt.shutdown_signal.store(true, Ordering::Relaxed);
    stt.unload(app);
}
