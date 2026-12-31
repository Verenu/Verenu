use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::sync::manager::{DeviceInfoDto, DiscoveredDto, PairingStateDto, PeerDto, SyncManager};
use crate::sync::failure::Reason;
use crate::sync::introductions::Introduction;
use crate::sync::store as sync_store;

fn manager(app: &AppHandle) -> Result<SyncManager, String> {
    let manager = app.try_state::<SyncManager>().map(|m| m.inner().clone());
    manager.ok_or_else(|| "Sync is not available on this device.".to_string())
}

#[derive(Serialize)]
pub struct SyncStatusDto {
    pub this_device: DeviceInfoDto,
    pub listener_active: bool,
    pub pairing: Option<PairingStateDto>,
    pub discovered: Vec<DiscoveredDto>,
    pub peers: Vec<PeerDto>,
    /// Devices that a paired device knows and that this one could be linked with.
    pub introductions: Vec<Introduction>,
    /// Why sync is not running on this device. One of the codes in `sync::failure::Reason`.
    pub problem: Option<&'static str>,
    pub last_error_hint: Option<String>,
}

#[tauri::command]
pub async fn sync_get_status(app: AppHandle) -> Result<SyncStatusDto, String> {
    let manager = manager(&app)?;
    let snapshot = manager.snapshot();
    let last_error_hint = snapshot.start_trouble.map(|reason| match reason {
        Reason::KeyUnreadable => "Verenu could not read this device's sync key. Unlock the system's credential store and allow Verenu to use it. Paired devices stay paired.",
        Reason::KeyMissing => "This device's sync key is gone. Pair your devices again. Everything already synced stays.",
        _ => "Verenu could not start sync and keeps trying. If it persists, check Verenu's diagnostics for a listener or discovery startup error.",
    }.to_string());
    Ok(SyncStatusDto {
        this_device: snapshot.this_device,
        listener_active: snapshot.listener_active,
        pairing: snapshot.pairing,
        discovered: snapshot.discovered,
        peers: snapshot.peers,
        introductions: snapshot.introductions,
        problem: snapshot.start_trouble.map(Reason::as_str),
        last_error_hint,
    })
}

/// The Sync page says every few seconds that it is open. Other devices can only see this one
/// and ask to pair with it for as long as that goes on.
#[tauri::command]
pub async fn sync_page_open(app: AppHandle, open: bool) -> Result<(), String> {
    // Not every system tells the page that its window was hidden or minimized. Android does, and
    // there the window always claims to be hidden.
    let hidden = cfg!(desktop) && app.get_webview_window("main").is_none_or(|window| window.is_visible().is_ok_and(|visible| !visible) || window.is_minimized().unwrap_or(false));
    manager(&app)?.note_page(open && !hidden).await;
    Ok(())
}

#[tauri::command]
pub async fn sync_set_device_name(app: AppHandle, name: String) -> Result<(), String> {
    manager(&app)?
        .set_device_name(name)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_set_peer_address(
    app: AppHandle,
    device_uuid: String,
    address: String,
) -> Result<(), String> {
    manager(&app)?
        .set_peer_address(&device_uuid, &address)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_pair_connection(app: AppHandle, details: String) -> Result<String, String> {
    crate::legal_consent::require_network().map_err(|e| e.to_string())?;
    manager(&app)?.pair_connection(&details).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_start_pairing(app: AppHandle, device_uuid: String) -> Result<String, String> {
    crate::legal_consent::require_network().map_err(|e| e.to_string())?;
    let result = manager(&app)?.start_pairing(device_uuid).await;
    note_pairing(&app, &result);
    result.map_err(|e| e.to_string())
}

fn note_pairing(app: &AppHandle, result: &anyhow::Result<String>) {
    crate::analytics::with(app, |analytics| match result {
        Ok(_) => analytics.sync_event("sync_flow", "pairing_started", "manual"),
        Err(error) => {
            analytics.sync_event("sync_flow", "pairing_failed", "manual");
            analytics.sync_problem(Reason::of(error), "sync_command");
        }
    });
}

/// Pairs with a device again that is still in the list, after one of the two got a new key.
#[tauri::command]
pub async fn sync_pair_again(app: AppHandle, device_uuid: String) -> Result<String, String> {
    crate::legal_consent::require_network().map_err(|e| e.to_string())?;
    let result = manager(&app)?.pair_again(&device_uuid).await;
    note_pairing(&app, &result);
    result.map_err(|e| e.to_string())
}

/// Tries to start sync again, which may ask for the key once more.
#[tauri::command]
pub async fn sync_restart(app: AppHandle) -> Result<(), String> {
    manager(&app)?.restart().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_respond_to_pairing(
    app: AppHandle,
    code: String,
    approve: bool,
) -> Result<(), String> {
    crate::legal_consent::require_network().map_err(|e| e.to_string())?;
    manager(&app)?
        .respond_to_pairing(code, approve)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_cancel_pairing(app: AppHandle) -> Result<(), String> {
    manager(&app)?
        .cancel_pairing()
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_remove_device(app: AppHandle, device_uuid: String) -> Result<(), String> {
    manager(&app)?
        .remove_device(device_uuid)
        .await
        .map_err(|e| e.to_string())
}

/// Asks a device that another paired device knows to link with this one, or says yes to it.
#[tauri::command]
pub async fn sync_link_through(app: AppHandle, device_uuid: String) -> Result<(), String> {
    crate::legal_consent::require_network().map_err(|e| e.to_string())?;
    manager(&app)?.link_through(&device_uuid).map_err(|e| e.to_string())
}

/// Says no to such a device, takes a request back, or stops suggesting it.
#[tauri::command]
pub async fn sync_decline_link(app: AppHandle, device_uuid: String) -> Result<(), String> {
    manager(&app)?.decline_link(&device_uuid).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_now(app: AppHandle, device_uuid: Option<String>) -> Result<(), String> {
    crate::legal_consent::require_network().map_err(|e| e.to_string())?;
    manager(&app)?
        .sync_now(device_uuid)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_get_diagnostics(app: AppHandle) -> Result<serde_json::Value, String> {
    super::run_db(&app, "sync_get_diagnostics", move |db| {
        let conn = db
            .lock()
            .map_err(|_| anyhow::anyhow!("database lock poisoned"))?;
        let log_size: i64 = conn
            .query_row("SELECT COUNT(*) FROM sync_log", [], |r| r.get(0))?;
        let peers = sync_store::list_peers(&conn)?;
        Ok(serde_json::json!({
            "log_entries": log_size,
            "peers": peers.into_iter().map(|p| serde_json::json!({
                "uuid": p.device_uuid,
                "name": p.name,
                "send_cursor": p.send_cursor,
                "needs_snapshot": p.needs_snapshot,
                "last_sync_at": p.last_sync_at,
                "last_error": p.last_error,
            })).collect::<Vec<_>>(),
        }))
    })
    .await
}
