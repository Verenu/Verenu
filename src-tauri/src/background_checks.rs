//! The checks the main page does while it is open, for the time it is not:
//! looking for updates, and service notices after a dictation.
use crate::data::store;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Listener};

/// Most of these do not ask GitHub, see `look_for_update` in `commands/updater.rs`.
const UPDATE_EVERY: Duration = Duration::from_secs(30 * 60);
const SERVICE_EVERY: Duration = Duration::from_secs(30 * 60);
const TICK: Duration = Duration::from_secs(60);

/// A dictation worked, so a notice about its service is worth a look at the next turn.
static DICTATED: AtomicBool = AtomicBool::new(false);
/// A dictation failed in a way that makes an outage likely, so look at once.
static RECHECK: AtomicBool = AtomicBool::new(false);

/// When the page or this module last looked. A new page asks less often because it is told too.
static UPDATES: Mutex<Option<Instant>> = Mutex::new(None);
static SERVICES: Mutex<Option<Instant>> = Mutex::new(None);

/// How long ago each look was, for a fresh copy of the process. Times do not compare across copies.
#[cfg(lean_tray)]
#[derive(Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub(crate) struct Kept {
    updates: Option<Duration>,
    services: Option<Duration>,
    dictated: bool,
    recheck: bool,
}

#[cfg(lean_tray)]
pub(crate) fn kept() -> Kept {
    let ago = |last: &Mutex<Option<Instant>>| last.lock().unwrap_or_else(|error| error.into_inner()).map(|at| at.elapsed());
    Kept {
        updates: ago(&UPDATES),
        services: ago(&SERVICES),
        dictated: DICTATED.load(Ordering::Acquire),
        recheck: RECHECK.load(Ordering::Acquire),
    }
}

#[cfg(lean_tray)]
pub(crate) fn restore_kept(kept: Kept) {
    let put = |last: &Mutex<Option<Instant>>, ago: Option<Duration>| {
        *last.lock().unwrap_or_else(|error| error.into_inner()) = ago.and_then(|ago| Instant::now().checked_sub(ago));
    };
    put(&UPDATES, kept.updates);
    put(&SERVICES, kept.services);
    DICTATED.store(kept.dictated, Ordering::Release);
    RECHECK.store(kept.recheck, Ordering::Release);
}

pub(crate) fn looked_for_updates() {
    note(&UPDATES);
}

pub(crate) fn looked_at_services() {
    note(&SERVICES);
    DICTATED.store(false, Ordering::Release);
    RECHECK.store(false, Ordering::Release);
}

fn note(last: &Mutex<Option<Instant>>) {
    *last.lock().unwrap_or_else(|error| error.into_inner()) = Some(Instant::now());
}

/// Nothing is due before the first page has looked.
fn due(last: &Mutex<Option<Instant>>, every: Duration) -> bool {
    last.lock().unwrap_or_else(|error| error.into_inner()).is_some_and(|at| at.elapsed() >= every)
}

pub(crate) fn start(app: &AppHandle) {
    app.listen_any("verenu:transcribed", |_| DICTATED.store(true, Ordering::Release));
    app.listen_any("verenu:recheck-provider-status", |_| RECHECK.store(true, Ordering::Release));
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(TICK).await;
            if !crate::main_window::page_is_gone(&app) {
                continue;
            }
            if due(&UPDATES, UPDATE_EVERY) {
                look_for_update(&app).await;
            }
            let turn = due(&SERVICES, SERVICE_EVERY) && DICTATED.load(Ordering::Acquire);
            if turn || RECHECK.load(Ordering::Acquire) {
                look_at_services(&app).await;
            }
        }
    });
}

async fn look_for_update(app: &AppHandle) {
    // The next page should ask again, because this answer does not reach it.
    crate::main_window::keep_page_memory("updates".into(), serde_json::Value::Null);
    let Ok(Some(update)) = crate::commands::check_for_update(app.clone(), Some(true)).await else { return };
    let Ok(settings) = store::settings_handle(app) else { return };
    let is_set_to = |key: &str| settings.get(key).is_some_and(|value| value.as_str() == Some(&update.version));
    if is_set_to(store::UPDATE_DISMISSED_VERSION) || is_set_to(store::UPDATE_NOTIFIED_VERSION) {
        return;
    }
    match crate::system::notify::notify_update_available(app, &update.version) {
        Ok(()) => {
            if let Err(error) = settings.save_value(store::UPDATE_NOTIFIED_VERSION, serde_json::json!(update.version)) {
                log::warn!("could not remember the update notice: {error}");
            }
        }
        Err(error) => log::warn!("update notification failed: {error}"),
    }
}

async fn look_at_services(app: &AppHandle) {
    crate::main_window::keep_page_memory("services".into(), serde_json::Value::Null);
    let (Ok(alerts), Ok(message)) = (
        crate::commands::check_provider_status(app.clone()).await,
        crate::commands::check_global_message(app.clone()).await,
    ) else {
        return;
    };
    let summary = alerts
        .iter()
        .map(|alert| {
            let text = if alert.message.is_empty() { &alert.status } else { &alert.message };
            format!("{}: {text}", alert.provider_name)
        })
        .collect::<Vec<_>>()
        .join("\n");
    let message = message.filter(|message| message.show_to_users).map(|message| message.message).unwrap_or_default();
    if let Err(error) = crate::system::notify::notify_provider_and_global_message(app, &summary, &message) {
        log::warn!("service notification failed: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_check_is_due_only_some_time_after_the_last_one() {
        let last = Mutex::new(None);
        assert!(!due(&last, Duration::ZERO));
        note(&last);
        assert!(due(&last, Duration::ZERO));
        assert!(!due(&last, Duration::from_secs(60)));
    }
}
