use serde::Serialize;
use std::sync::Mutex;
#[cfg(target_os = "linux")]
use std::sync::OnceLock;
#[cfg(target_os = "linux")]
use tauri::Emitter;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ShortcutStatus {
    pub id: String,
    pub requested: String,
    pub active: Option<String>,
    pub codes: Vec<String>,
    pub note: Option<String>,
    pub conflict: Option<ShortcutConflict>,
    /// Restarting the desktop portal is known to fix this failure.
    pub can_restart_portal: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ShortcutConflict {
    pub trigger: String,
    pub description: Option<String>,
    pub desktop: String,
    pub while_holding: bool,
}

static STATUS: Mutex<Vec<ShortcutStatus>> = Mutex::new(Vec::new());
#[cfg(target_os = "linux")]
static APP: OnceLock<tauri::AppHandle> = OnceLock::new();

#[cfg(target_os = "linux")]
pub fn initialize(app: tauri::AppHandle) {
    let _ = APP.set(app);
}

#[cfg(target_os = "linux")]
pub fn publish(status: ShortcutStatus) {
    publish_many(vec![status]);
}

#[cfg(target_os = "linux")]
pub fn publish_many(updates: Vec<ShortcutStatus>) {
    let Ok(mut statuses) = STATUS.lock() else {
        return;
    };
    let mut changed = false;
    for status in updates {
        if let Some(existing) = statuses.iter_mut().find(|s| s.id == status.id) {
            if *existing != status {
                *existing = status;
                changed = true;
            }
        } else {
            statuses.push(status);
            changed = true;
        }
    }
    if changed {
        if let Some(app) = APP.get() {
            let _ = app.emit("verenu:shortcuts-changed", &*statuses);
        }
    }
}

/// Restarts the desktop portal, only when the current failure is one a restart fixes.
#[tauri::command]
pub async fn restart_shortcut_portal() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        if !get_shortcut_status().iter().any(|s| s.can_restart_portal) {
            return Ok(());
        }
        let restart = tokio::process::Command::new("systemctl")
            .args(["--user", "restart", "xdg-desktop-portal.service"])
            .kill_on_drop(true)
            .output();
        let output = tokio::time::timeout(std::time::Duration::from_secs(20), restart)
            .await
            .map_err(|_| "The shortcut service took too long to restart.".to_string())?
            .map_err(|error| {
                log::error!("linux hotkey: could not run systemctl: {error}");
                "Could not restart the shortcut service.".to_string()
            })?;
        if !output.status.success() {
            log::error!(
                "linux hotkey: portal restart failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            );
            return Err("Could not restart the shortcut service.".into());
        }
        log::info!("linux hotkey: desktop portal restarted from Verenu");
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    Err("This is only available on Linux.".into())
}

#[tauri::command]
pub fn get_shortcut_status() -> Vec<ShortcutStatus> {
    STATUS.lock().map(|s| s.clone()).unwrap_or_default()
}
