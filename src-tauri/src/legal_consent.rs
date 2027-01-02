use crate::data::store::SettingsSnapshot;
use crate::legal_versions::{Check, Versions};
use rand::RngCore;
use serde::Serialize;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use tauri::AppHandle;

pub(crate) const TERMS_VERSION: &str = "2026-11-03";
pub(crate) const PRIVACY_VERSION: &str = "2026-11-03.1";
pub(crate) const ACCEPTED_TERMS: &str = "legal_accepted_terms_version";
pub(crate) const ACCEPTED_PRIVACY: &str = "legal_accepted_privacy_version";
pub(crate) const DELETE_PENDING: &str = "legal_delete_pending";
pub(crate) const INSTALL_ID: &str = "legal_install_id";
pub(crate) const SKIPPED: &str = "legal_skipped";
pub(crate) const ACCEPTED_AT: &str = "legal_accepted_at";
pub(crate) const SYNC_PENDING: &str = "legal_sync_pending";
pub(crate) const EVER_ACCEPTED: &str = "legal_ever_accepted";
static IDENTITY_LOCK: Mutex<()> = Mutex::new(());
static SYNC_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static DELETE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// Held while any network work runs. Only a data deletion waits for it.
static NETWORK_GATE: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());
/// Held while analytics or Verenu's service is contacted. Skipping the terms waits for it.
static VERENU_GATE: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());
static DELETING: AtomicBool = AtomicBool::new(false);
static FORCED_OFF: AtomicBool = AtomicBool::new(false);
static NETWORK_SETTINGS: OnceLock<crate::data::store::SettingsHandle> = OnceLock::new();

pub(crate) fn install_network_settings(settings: crate::data::store::SettingsHandle) {
    if let Ok(snapshot) = settings.snapshot() {
        set_local_downloads_allowed(crate::commands::settings::privacy_toggle_enabled(
            snapshot.get(crate::data::store::LOCAL_MODEL_DOWNLOADS_ENABLED).cloned(),
        ));
    }
    let _ = NETWORK_SETTINGS.set(settings);
}

#[cfg(test)]
pub(crate) fn enable_test_consent() {
    NETWORK_SETTINGS.get_or_init(|| {
        let settings = crate::data::store::SettingsHandle::empty_for_test(
            std::env::temp_dir().join(format!("verenu-test-consent-{}.json", uuid::Uuid::new_v4())),
        );
        settings.set(ACCEPTED_TERMS, serde_json::json!(TERMS_VERSION)).unwrap();
        settings.set(ACCEPTED_PRIVACY, serde_json::json!(PRIVACY_VERSION)).unwrap();
        settings
    });
}

/// The Verenu terms cover analytics and Verenu's own service, so only those need this. AI
/// providers, downloads, updates, sync, and integrations use `require_network` instead.
pub(crate) fn require_consent() -> anyhow::Result<()> {
    let allowed = require_network().is_ok() && !FORCED_OFF.load(Ordering::Acquire) && NETWORK_SETTINGS
        .get()
        .is_some_and(|settings| settings.snapshot().is_ok_and(|snapshot| permits_network(&snapshot)));
    consent_result(allowed)
}

/// Permission to send analytics or contact Verenu's service. Needs accepted terms.
pub(crate) async fn verenu_permit() -> anyhow::Result<tokio::sync::RwLockReadGuard<'static, ()>> {
    let guard = VERENU_GATE.try_read().map_err(|_| anyhow::anyhow!("consent_required"))?;
    require_consent()?;
    Ok(guard)
}

/// Allowed whether or not the terms are accepted, but never while the user's data is being deleted.
pub(crate) fn require_network() -> anyhow::Result<()> {
    let allowed = !DELETING.load(Ordering::Acquire) && NETWORK_SETTINGS
        .get()
        .is_some_and(|settings| {
            settings.data_directory().is_some_and(|dir| matches!(crate::legal_deletion::marker_path(dir).try_exists(), Ok(false)))
                && settings.snapshot().is_ok_and(|snapshot| snapshot.get(DELETE_PENDING).and_then(|v| v.as_bool()) != Some(true))
        });
    if allowed { Ok(()) } else { anyhow::bail!(DELETION_PENDING) }
}

const DELETION_PENDING: &str = "Data deletion is still pending";

/// Permission for network work that does not involve Verenu's service. See `require_network`.
pub(crate) async fn network_permit() -> anyhow::Result<tokio::sync::RwLockReadGuard<'static, ()>> {
    let guard = NETWORK_GATE.try_read().map_err(|_| anyhow::anyhow!(DELETION_PENDING))?;
    require_network()?;
    Ok(guard)
}

pub(crate) async fn while_network_allowed<F: std::future::Future>(future: F) -> anyhow::Result<F::Output> {
    while_checked(require_network, future).await
}

/// Mirrors the Settings > Privacy toggle for local model downloads. Defaults on.
static LOCAL_DOWNLOADS_ALLOWED: AtomicBool = AtomicBool::new(true);

pub(crate) fn set_local_downloads_allowed(allowed: bool) {
    LOCAL_DOWNLOADS_ALLOWED.store(allowed, Ordering::Release);
}

/// The local-download toggle. Used by speech, cleanup, and runtime downloads only.
pub(crate) fn require_local_download() -> anyhow::Result<()> {
    require_network()?;
    if LOCAL_DOWNLOADS_ALLOWED.load(Ordering::Acquire) {
        Ok(())
    } else {
        anyhow::bail!("Local model downloads are turned off. Turn them on in Settings > Privacy.")
    }
}

pub(crate) async fn while_local_download<F: std::future::Future>(future: F) -> anyhow::Result<F::Output> {
    while_checked(require_local_download, future).await
}

async fn while_checked<F: std::future::Future>(
    check: fn() -> anyhow::Result<()>,
    future: F,
) -> anyhow::Result<F::Output> {
    check()?;
    tokio::pin!(future);
    loop {
        tokio::select! {
            result = &mut future => return Ok(result),
            _ = tokio::time::sleep(std::time::Duration::from_millis(100)) => check()?,
        }
    }
}

fn consent_result(allowed: bool) -> anyhow::Result<()> {
    if allowed {
        Ok(())
    } else {
        record_refusal();
        anyhow::bail!("consent_required")
    }
}

static LAST_REFUSAL_LOG: AtomicI64 = AtomicI64::new(0);
static REFUSALS_SINCE_LOG: AtomicU64 = AtomicU64::new(0);

/// Logs refused network work at most once a minute, with a count, so streaming loops stay quiet.
fn record_refusal() {
    REFUSALS_SINCE_LOG.fetch_add(1, Ordering::Relaxed);
    let now = chrono::Utc::now().timestamp();
    let last = LAST_REFUSAL_LOG.load(Ordering::Relaxed);
    if now - last >= 60
        && LAST_REFUSAL_LOG
            .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
            .is_ok()
    {
        let count = REFUSALS_SINCE_LOG.swap(0, Ordering::Relaxed);
        log::info!("legal: refused {count} analytics or Verenu service operation(s) because current consent is absent");
    }
}

fn possible_prior_acceptance(settings: &SettingsSnapshot) -> bool {
    let accepted_at = settings.get(ACCEPTED_AT).and_then(|value| value.as_i64()).is_some();
    accepted_at || match settings.get(EVER_ACCEPTED).and_then(|value| value.as_bool()) {
        Some(value) => value,
        None => settings.get(INSTALL_ID).and_then(|value| value.as_str()).is_some(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ConsentState {
    status: &'static str,
    terms_version: String,
    privacy_version: String,
    accepted_at: Option<i64>,
    sync_pending: bool,
}

#[tauri::command]
pub(crate) async fn get_consent_state(app: AppHandle) -> Result<ConsentState, String> {
    let settings = crate::data::store::settings_snapshot(&app)?;
    let accepted_at = settings.get(ACCEPTED_AT).and_then(|value| value.as_i64());
    let deletion_marked = !matches!(crate::legal_deletion::marker_path(&crate::app_data_dir()).try_exists(), Ok(false));
    let status = if deletion_marked || settings
        .get(DELETE_PENDING)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        "deletion_pending"
    } else if FORCED_OFF.load(Ordering::Acquire) {
        "skipped"
    } else if permits_network(&settings) {
        "accepted"
    } else if accepted_at.is_some() {
        "update_required"
    } else if settings
        .get(SKIPPED)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        "skipped"
    } else {
        "unanswered"
    };
    let required = crate::legal_versions::required(&settings);
    Ok(ConsentState {
        status,
        terms_version: required.terms,
        privacy_version: required.privacy,
        accepted_at,
        sync_pending: settings
            .get(SYNC_PENDING)
            .and_then(|v| v.as_bool())
            .unwrap_or(false),
    })
}

#[tauri::command]
pub(crate) async fn skip_legal(app: AppHandle) -> Result<ConsentState, String> {
    let _sync_guard = SYNC_LOCK.lock().await;
    skip_legal_locked(app).await
}

async fn skip_legal_locked(app: AppHandle) -> Result<ConsentState, String> {
    log::info!("legal: user skipped consent; analytics and Verenu service requests are off");
    FORCED_OFF.store(true, Ordering::Release);
    let settings = crate::data::store::settings_handle(&app)?;
    let ever_accepted = possible_prior_acceptance(&settings.snapshot()?);
    settings.save_values([
        (SKIPPED, serde_json::json!(true)),
        (ACCEPTED_TERMS, serde_json::Value::Null),
        (ACCEPTED_PRIVACY, serde_json::Value::Null),
        (ACCEPTED_AT, serde_json::Value::Null),
        (SYNC_PENDING, serde_json::json!(false)),
        (EVER_ACCEPTED, serde_json::json!(ever_accepted)),
    ])?;
    crate::analytics::refresh(&app);
    drop(VERENU_GATE.write().await);
    get_consent_state(app).await
}

/// Refuses all network work until dropped. After a deletion starts, its marker keeps refusing it.
pub(crate) struct NetworkStop;

impl Drop for NetworkStop {
    fn drop(&mut self) { DELETING.store(false, Ordering::Release); }
}

/// Stops downloads, sync, and every other network operation before the user's data is deleted.
pub(crate) async fn stop_network(app: &AppHandle) -> Result<NetworkStop, String> {
    DELETING.store(true, Ordering::Release);
    let stop = NetworkStop;
    {
        use tauri::Manager;
        if let Some(manager) = app.try_state::<crate::local_llm::LocalLlmManager>() {
            manager.cancel_download(None).map_err(|error| error.to_string())?;
            manager.cancel_runtime_download().map_err(|error| error.to_string())?;
            manager.wait_for_downloads_to_stop().await.map_err(|error| error.to_string())?;
        }
        if let Some(manager) = app.try_state::<crate::local_stt::LocalTranscriptionManager>() {
            manager.cancel_download(None).map_err(|error| error.to_string())?;
            manager.wait_for_downloads_to_stop().await.map_err(|error| error.to_string())?;
        }
    }
    let _network_guard = NETWORK_GATE.write().await;
    crate::media::nvidia_reuse::cancel_network_installation().await?;
    {
        use tauri::Manager;
        if let Some(sync) = app.try_state::<crate::sync::SyncManager>() {
            sync.cancel_pairing().await.map_err(|error| error.to_string())?;
            sync.suspend_discovery().await.map_err(|error| error.to_string())?;
            sync.wait_for_sessions_to_stop().await.map_err(|error| error.to_string())?;
        }
    }
    Ok(stop)
}

#[tauri::command]
pub(crate) async fn delete_my_data(app: AppHandle, leave_github_login: Option<bool>) -> Result<ConsentState, String> {
    let _delete_guard = DELETE_LOCK.lock().await;
    let data_dir = crate::app_data_dir();
    crate::legal_deletion::validate_data_directory(&app, &data_dir)?;
    if crate::legal_deletion::read_marker(&data_dir)?.is_some() {
        return get_consent_state(app).await;
    }
    let id = get_install_id(app.clone()).await?;
    let secret = legal_secret(&app).await?;
    if secret.len() != 64 { return Err("The installation secret is unavailable".into()); }
    {
        // Needs the network to cancel the login at GitHub. If GitHub does not confirm that, the
        // person has to hear it now, because nothing is left to tell them afterwards.
        use tauri::Manager;
        if let Some(desk) = app.try_state::<std::sync::Arc<crate::github_login::Desk>>() {
            if !desk.leave().await && leave_github_login != Some(true) { return Err("github_login_not_canceled".into()); }
        }
    }
    let _sync_guard = SYNC_LOCK.lock().await;
    skip_legal_locked(app.clone()).await?;
    let _network_stop = stop_network(&app).await?;
    let _check_guard = crate::media::nvidia_reuse::hold_checks_for_deletion().await;
    let settings = crate::data::store::settings_handle(&app)?;
    let needs_remote = possible_prior_acceptance(&settings.snapshot()?);
    #[cfg(target_os = "android")]
    {
        use std::io::Write;
        let mut origin = std::fs::File::create(data_dir.join("legal-deletion-origin-pid")).map_err(|error| error.to_string())?;
        write!(origin, "{}", std::process::id()).map_err(|error| error.to_string())?;
        origin.sync_all().map_err(|error| error.to_string())?;
    }
    crate::legal_deletion::write_marker(&data_dir, &id, needs_remote)?;
    {
        use tauri::Manager;
        if let Some(shared) = app.try_state::<crate::pipeline::SharedState>() {
            if let Some(active) = crate::pipeline::take_active_pipeline_for_escape(shared.inner()) {
                let _ = active.cancel_tx.send(true);
            }
            crate::pipeline::cancel_starting_reservation(shared.inner());
            if let Some((session, mic, _, _)) = crate::pipeline::take_recording_for_cancel(shared.inner()) {
                let _ = tokio::task::spawn_blocking(move || {
                    let result = session.stop();
                    if let Some(id) = mic { crate::system::volume::release_mic(id); }
                    result
                }).await;
            }
            // The ones that were still being worked on behind the recording.
            crate::pipeline::cancel_earlier(shared.inner());
            if let Some(active) = crate::pipeline::take_active_pipeline_for_escape(shared.inner()) {
                let _ = active.cancel_tx.send(true);
            }
            crate::pipeline::clear_cancelled_capture(shared.inner());
        }
        if let Some(manager) = app.try_state::<crate::local_llm::LocalLlmManager>() { manager.unload(&app); }
        if let Some(manager) = app.try_state::<crate::local_stt::LocalTranscriptionManager>() { manager.unload(&app); }
    }
    #[cfg(target_os = "android")]
    crate::legal_deletion::delete_nonlegal_credentials(&app, &settings.snapshot()?).await?;
    crate::system::logger::stop_for_deletion()?;
    let state = get_consent_state(app.clone()).await?;
    #[cfg(target_os = "android")]
    crate::android::security_plugin::restart_for_deletion(&app).await?;
    #[cfg(not(target_os = "android"))]
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        #[cfg(windows)]
        crate::relaunch::discard_installer();
        app.restart();
    });
    Ok(state)
}

pub(crate) async fn retry_pending_deletion(app: AppHandle) -> Result<(), String> {
    use tauri::Manager;
    let _delete_guard = DELETE_LOCK.lock().await;
    let data_dir = crate::app_data_dir();
    let Some(id) = crate::legal_deletion::read_marker(&data_dir)? else { return Ok(()); };
    crate::legal_deletion::validate_data_directory(&app, &data_dir)?;
    let settings = crate::data::store::settings_handle(&app)?;
    if !crate::legal_deletion::remote_delete_confirmed(&data_dir)? {
        if !crate::legal_deletion::local_wipe_complete(&data_dir)? {
            let snapshot = settings.snapshot()?;
            crate::legal_deletion::delete_nonlegal_credentials(&app, &snapshot).await?;
            settings.freeze_for_deletion(&id)?;
            crate::legal_deletion::isolate_database(app.state::<crate::DbHandle>().inner())?;
            crate::system::logger::stop_for_deletion()?;
            #[cfg(not(target_os = "android"))]
            crate::legal_deletion::wipe_external_caches(&app)?;
            crate::legal_deletion::wipe_directory(&data_dir, crate::is_dev_session())?;
            crate::legal_deletion::mark_local_wipe_complete(&data_dir)?;
        } else {
            settings.freeze_for_deletion(&id)?;
        }
        if crate::legal_deletion::needs_remote_delete(&data_dir)? {
            let secret = legal_secret(&app).await?;
            if secret.len() != 64 { return Err("The installation secret is unavailable".into()); }
            // Without a URL the deletion stays pending for a release build to send.
            let Some(url) = crate::api::verenu::url("/v1/legal/delete") else { return Ok(()); };
            match crate::legal_deletion::confirm_remote_delete(&data_dir, &url, &id, &secret).await? {
                crate::legal_deletion::RemoteDelete::Confirmed => {},
                crate::legal_deletion::RemoteDelete::Retry => return Ok(()),
                crate::legal_deletion::RemoteDelete::Rejected => return Err("Deletion authentication failed".into()),
            }
        } else {
            crate::legal_deletion::mark_remote_delete_confirmed(&data_dir)?;
        }
    }
    if crate::is_dev_session() {
        match std::fs::remove_file(data_dir.join("dev-legal-secret")) {
            Ok(()) => {},
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {},
            Err(error) => return Err(error.to_string()),
        }
    } else {
        #[cfg(target_os = "android")]
        crate::android::security_plugin::delete_legal_identity(&app).await?;
        #[cfg(not(target_os = "android"))]
        crate::data::credentials::delete_saved(&app, crate::data::store::LEGAL_INSTALL_SECRET)?;
    }
    #[cfg(target_os = "android")]
    crate::android::security_plugin::restart_for_deletion(&app).await?;
    crate::legal_deletion::clear_markers(&data_dir)?;
    #[cfg(windows)]
    crate::relaunch::discard_installer();
    #[cfg(not(target_os = "android"))]
    app.restart();
    #[cfg(target_os = "android")]
    Ok(())
}

#[tauri::command]
pub(crate) async fn accept_legal(app: AppHandle, terms_version: String, privacy_version: String) -> Result<ConsentState, String> {
    let _sync_guard = SYNC_LOCK.lock().await;
    if !matches!(crate::legal_deletion::marker_path(&crate::app_data_dir()).try_exists(), Ok(false)) {
        return Err("Data deletion is still pending".into());
    }
    let settings = crate::data::store::settings_handle(&app)?;
    let shown = Versions { terms: terms_version, privacy: privacy_version };
    if shown != crate::legal_versions::required(&settings.snapshot()?) {
        return Err("consent_version_conflict".into());
    }
    if settings
        .get(DELETE_PENDING)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return Err("Data deletion is still pending".into());
    }
    let id = get_install_id(app.clone()).await?;
    let secret = legal_secret(&app).await?;
    if secret.len() != 64 {
        return Err("The installation secret is unavailable".into());
    }
    let accepted_at = chrono::Utc::now().timestamp_millis();
    // An explicit acceptance may be sent before consent is enabled. Nothing
    // else can use this exception, and a server conflict must fail closed.
    let result = match crate::api::verenu::url("/v1/legal/accept") {
        Some(url) => post_acceptance(&url, &id, &secret, &shown, accepted_at).await,
        None => AcceptanceResult::Pending,
    };
    if result == AcceptanceResult::Conflict {
        // Ask for the newer versions instead of ending the prompt. An outdated earlier
        // acceptance unlocks nothing, so it is kept rather than wiped.
        if adopt_newer_versions(&app).await || has_outdated_acceptance(&settings.snapshot()?) {
            return Err("consent_version_conflict".into());
        }
        return match skip_legal_locked(app.clone()).await {
            Ok(_) => Err("consent_version_conflict".into()),
            Err(error) => Err(format!("consent_version_conflict: {error}")),
        };
    }
    settings.save_values([
        (ACCEPTED_TERMS, serde_json::json!(shown.terms)),
        (ACCEPTED_PRIVACY, serde_json::json!(shown.privacy)),
        (ACCEPTED_AT, serde_json::json!(accepted_at)),
        (SKIPPED, serde_json::json!(false)),
        (SYNC_PENDING, serde_json::json!(result != AcceptanceResult::Synced)),
        (EVER_ACCEPTED, serde_json::json!(true)),
    ])?;
    log::info!(
        "legal: acceptance saved locally; server record {}",
        match result {
            AcceptanceResult::Synced => "confirmed",
            AcceptanceResult::Pending => "pending retry",
            AcceptanceResult::Conflict => "conflict",
        }
    );
    FORCED_OFF.store(false, Ordering::Release);
    {
        use tauri::Manager;
        if let Some(sync) = app.try_state::<crate::sync::SyncManager>() {
            if let Err(error) = sync.resume_discovery().await { log::warn!("sync: discovery resume failed: {error}"); }
        }
    }
    crate::analytics::refresh(&app);
    get_consent_state(app).await
}

fn has_outdated_acceptance(settings: &SettingsSnapshot) -> bool {
    settings.get(ACCEPTED_AT).and_then(|value| value.as_i64()).is_some() && !permits_network(settings)
}

/// Told to reload the consent state when it changes without a user action.
pub(crate) const CONSENT_CHANGED_EVENT: &str = "verenu:consent-changed";

/// Follows up a refused acceptance, which already contacted the service. Returns true when newer
/// versions are now required. The caller holds `SYNC_LOCK`.
async fn adopt_newer_versions(app: &AppHandle) -> bool {
    let Some(url) = crate::legal_versions::endpoint() else { return false; };
    let Ok(settings) = crate::data::store::settings_snapshot(app) else { return false; };
    match crate::legal_versions::check(&url, &crate::legal_versions::required(&settings)).await {
        Check::Newer(versions) => {
            require_newer_versions(app, versions);
            true
        }
        Check::Same | Check::Failed(_) => false,
    }
}

/// Puts the app in the same state as an update that ships new terms. The stored acceptance stays.
/// The caller holds `SYNC_LOCK`, so an acceptance cannot interleave.
fn require_newer_versions(app: &AppHandle, versions: Versions) {
    use tauri::Emitter;
    log::info!("legal: review needed for terms {} and privacy {}", versions.terms, versions.privacy);
    crate::legal_versions::announce(versions);
    crate::analytics::refresh(app);
    let _ = app.emit(CONSENT_CHANGED_EVENT, ());
}

fn dictation_active(app: &AppHandle) -> bool {
    use tauri::Manager;
    app.try_state::<crate::pipeline::SharedState>().is_some_and(|state| {
        !state.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).lifecycle.is_idle()
    })
}

/// Looks for new terms once per launch, retrying with growing gaps until the server answers.
#[derive(Default)]
struct LaunchCheck {
    done: bool,
    failures: u32,
    not_before: Option<std::time::Instant>,
}

impl LaunchCheck {
    /// Without a current acceptance the prompt is already up or was skipped, and no request may be sent.
    fn allowed(settings: &SettingsSnapshot) -> bool {
        let service_checks = settings.get(crate::data::store::VERENU_SERVICE_CHECKS_ENABLED)
            .and_then(|value| value.as_bool()).unwrap_or(true);
        service_checks && permits_network(settings)
    }

    fn due(&self, now: std::time::Instant) -> bool {
        !self.done && self.not_before.is_none_or(|time| now >= time)
    }

    fn failed(&mut self, now: std::time::Instant) {
        let minutes = 1u64 << self.failures.min(6);
        self.failures += 1;
        self.not_before = Some(now + std::time::Duration::from_secs(60 * minutes.min(60)));
    }

    async fn run(&mut self, app: &AppHandle) {
        if !self.due(std::time::Instant::now()) { return; }
        let Some(url) = crate::legal_versions::endpoint() else {
            self.done = true;
            return;
        };
        let Ok(settings) = crate::data::store::settings_snapshot(app) else { return; };
        if !Self::allowed(&settings) { return; }
        let result = {
            let Ok(_permit) = verenu_permit().await else { return; };
            crate::legal_versions::check(&url, &crate::legal_versions::required(&settings)).await
        };
        match result {
            Check::Same => self.done = true,
            Check::Failed(reason) => {
                log::info!("legal: version check changed nothing: {reason}");
                self.failed(std::time::Instant::now());
            }
            Check::Newer(versions) => {
                // The review screen covers the window, so let the current dictation finish.
                let _sync_guard = loop {
                    let guard = SYNC_LOCK.lock().await;
                    if !dictation_active(app) { break guard; }
                    drop(guard);
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                };
                // The person may have turned the check off or skipped the terms in the meantime.
                if !crate::data::store::settings_snapshot(app).is_ok_and(|settings| Self::allowed(&settings)) { return; }
                require_newer_versions(app, versions);
                self.done = true;
            }
        }
    }
}

/// Checks for new terms and retries an acceptance the server has not recorded yet.
pub(crate) fn start_background(app: AppHandle) {
    let interval = std::time::Duration::from_secs(if crate::is_dev_session() { 1 } else { 60 });
    tauri::async_runtime::spawn(async move {
        let mut launch_check = LaunchCheck::default();
        loop {
            launch_check.run(&app).await;
            // A refusal alone clears nothing. Only a valid newer pair asks for a new review.
            if !crate::is_dev_session() && retry_pending_acceptance(&app).await { launch_check.done = false; }
            tokio::time::sleep(interval).await;
        }
    });
}

async fn sync_acceptance(
    settings: &crate::data::store::SettingsHandle,
    id: &str,
    secret: &str,
    accepted_at: i64,
) -> bool {
    let Some(url) = crate::api::verenu::url("/v1/legal/accept") else { return false; };
    sync_acceptance_to(settings, id, secret, accepted_at, &url).await
}

async fn sync_acceptance_to(
    settings: &crate::data::store::SettingsHandle,
    id: &str,
    secret: &str,
    accepted_at: i64,
    endpoint: &str,
) -> bool {
    let Ok(_permit) = verenu_permit().await else { return false; };
    let Ok(snapshot) = settings.snapshot() else { return false; };
    // Permitted, so the accepted pair is the required one.
    match post_acceptance(endpoint, id, secret, &crate::legal_versions::required(&snapshot), accepted_at).await {
        AcceptanceResult::Conflict => true,
        AcceptanceResult::Synced => {
            let _ = settings.save_value(SYNC_PENDING, serde_json::json!(false));
            false
        }
        AcceptanceResult::Pending => false,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum AcceptanceResult { Synced, Pending, Conflict }

async fn post_acceptance(endpoint: &str, id: &str, secret: &str, versions: &Versions, accepted_at: i64) -> AcceptanceResult {
    let client = match crate::api::client::builder()
        .timeout(std::time::Duration::from_secs(5))
        .build()
    {
        Ok(client) => client,
        Err(_) => return AcceptanceResult::Pending,
    };
    let result = client.post(endpoint)
        .bearer_auth(secret)
        .json(&serde_json::json!({ "userId": id, "termsVersion": versions.terms, "privacyVersion": versions.privacy, "acceptedAt": accepted_at }))
        .send().await;
    match result {
        Ok(response) if response.status() == reqwest::StatusCode::CONFLICT => AcceptanceResult::Conflict,
        Ok(response) if response.status().is_success() => AcceptanceResult::Synced,
        _ => AcceptanceResult::Pending,
    }
}

/// Returns true when the server refused the acceptance as outdated.
async fn retry_pending_acceptance(app: &AppHandle) -> bool {
    let _sync_guard = SYNC_LOCK.lock().await;
    let Ok(settings) = crate::data::store::settings_handle(app) else {
        return false;
    };
    let Ok(snapshot) = settings.snapshot() else {
        return false;
    };
    if !permits_network(&snapshot)
        || !snapshot
            .get(SYNC_PENDING)
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    {
        return false;
    }
    let Some(id) = snapshot.get(INSTALL_ID).and_then(|v| v.as_str()) else {
        return false;
    };
    let Some(accepted_at) = snapshot.get(ACCEPTED_AT).and_then(|v| v.as_i64()) else {
        return false;
    };
    let Ok(secret) = legal_secret(app).await else {
        return false;
    };
    secret.len() == 64 && sync_acceptance(&settings, id, &secret, accepted_at).await
}

#[tauri::command]
pub(crate) async fn get_install_id(app: AppHandle) -> Result<String, String> {
    if let Some(id) = crate::legal_deletion::read_marker(&crate::app_data_dir())? {
        return Ok(id);
    }
    #[cfg(target_os = "android")]
    {
        let identity = crate::android::security_plugin::legal_identity(&app).await?;
        let settings = crate::data::store::settings_handle(&app)?;
        if let Some(existing) = settings
            .get(INSTALL_ID)
            .and_then(|value| value.as_str().map(str::to_owned))
        {
            if existing != identity.id {
                return Err("Installation identity does not match secure storage".into());
            }
        } else {
            settings.save_values([
                (INSTALL_ID, identity.id.clone().into()),
                (EVER_ACCEPTED, serde_json::json!(false)),
            ])?;
        }
        Ok(identity.id)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _guard = IDENTITY_LOCK
            .lock()
            .map_err(|_| "Installation identity lock failed")?;
        let settings = crate::data::store::settings_handle(&app)?;
        if let Some(id) = settings
            .get(INSTALL_ID)
            .and_then(|value| value.as_str().map(str::to_owned))
        {
            return Ok(id);
        }
        let mut bytes = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut bytes);
        let secret: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        if crate::is_dev_session() {
            use std::io::Write;
            let path = crate::app_data_dir().join("dev-legal-secret");
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            { use std::os::unix::fs::OpenOptionsExt; options.mode(0o600); }
            match options.open(&path) {
                Ok(mut file) => {
                    file.write_all(secret.as_bytes()).map_err(|error| error.to_string())?;
                    file.sync_all().map_err(|error| error.to_string())?;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    let existing = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
                    if existing.len() != 64 || !existing.bytes().all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase()) {
                        return Err("Invalid dev-session installation secret".into());
                    }
                }
                Err(error) => return Err(error.to_string()),
            }
        } else {
            crate::data::credentials::save(&app, crate::data::store::LEGAL_INSTALL_SECRET, &secret)?;
        }
        let id = uuid::Uuid::new_v4().to_string();
        if let Err(error) = settings.save_values([
            (INSTALL_ID, id.clone().into()),
            (EVER_ACCEPTED, serde_json::json!(false)),
        ]) {
            if crate::is_dev_session() { let _ = std::fs::remove_file(crate::app_data_dir().join("dev-legal-secret")); }
            return Err(error);
        }
        Ok(id)
    }
}

async fn legal_secret(app: &AppHandle) -> Result<String, String> {
    if crate::is_dev_session() {
        return std::fs::read_to_string(crate::app_data_dir().join("dev-legal-secret")).map_err(|error| error.to_string());
    }
    #[cfg(target_os = "android")]
    {
        Ok(crate::android::security_plugin::legal_identity(app)
            .await?
            .secret)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(crate::data::credentials::get(
            crate::data::store::LEGAL_INSTALL_SECRET,
        ))
    }
}

/// Fail closed when either document changes or deletion is pending.
pub(crate) fn permits_network(settings: &SettingsSnapshot) -> bool {
    let required = crate::legal_versions::required(settings);
    settings.get(ACCEPTED_TERMS).and_then(|v| v.as_str()) == Some(required.terms.as_str())
        && settings.get(ACCEPTED_PRIVACY).and_then(|v| v.as_str()) == Some(required.privacy.as_str())
        && !settings.get(SKIPPED).and_then(|v| v.as_bool()).unwrap_or(false)
        && !settings
            .get(DELETE_PENDING)
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
}

/// Analytics is on once the current terms are accepted, unless the user turned
/// it off. Skipping the terms counts as turning it off.
pub(crate) fn analytics_state(settings: &SettingsSnapshot) -> crate::analytics::AnalyticsState {
    use crate::analytics::AnalyticsState;
    let flag = |key: &str| settings.get(key).and_then(|value| value.as_bool());
    if flag(crate::data::store::ANALYTICS_ENABLED) == Some(false)
        || flag(SKIPPED) == Some(true)
        || flag(DELETE_PENDING) == Some(true)
    {
        AnalyticsState::OptedOut
    } else if permits_network(settings) {
        AnalyticsState::Enabled
    } else {
        AnalyticsState::Paused
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn analytics_turns_on_with_acceptance_and_respects_an_explicit_choice() {
        use crate::analytics::AnalyticsState;
        let accepted = [
            (ACCEPTED_TERMS, json!(TERMS_VERSION)),
            (ACCEPTED_PRIVACY, json!(PRIVACY_VERSION)),
        ];
        let state = |values: &[(&str, serde_json::Value)]| {
            analytics_state(&SettingsSnapshot::from_pairs(
                values.iter().map(|(key, value)| ((*key).to_owned(), value.clone())),
            ))
        };
        let with = |key: &'static str, value: serde_json::Value| {
            let mut values = accepted.to_vec();
            values.push((key, value));
            state(&values)
        };
        assert_eq!(state(&[]), AnalyticsState::Paused);
        assert_eq!(state(&[(crate::data::store::ANALYTICS_ENABLED, json!(true))]), AnalyticsState::Paused);
        assert_eq!(state(&accepted), AnalyticsState::Enabled);
        assert_eq!(with(crate::data::store::ANALYTICS_ENABLED, json!(true)), AnalyticsState::Enabled);
        assert_eq!(with(crate::data::store::ANALYTICS_ENABLED, json!(false)), AnalyticsState::OptedOut);
        assert_eq!(with(SKIPPED, json!(true)), AnalyticsState::OptedOut);
        assert_eq!(with(DELETE_PENDING, json!(true)), AnalyticsState::OptedOut);
        // New terms pause analytics without throwing the identity away.
        assert_eq!(with(ACCEPTED_TERMS, json!("2020-01-01")), AnalyticsState::Paused);
    }

    #[test]
    fn local_download_toggle_blocks_downloads() {
        enable_test_consent();
        set_local_downloads_allowed(false);
        let error = require_local_download().expect_err("toggle off must block downloads");
        assert!(error.to_string().contains("Local model downloads are turned off"));
        set_local_downloads_allowed(true);
        require_local_download().expect("toggle on allows downloads");
    }

    use super::*;
    use serde_json::json;

    /// The announced pair is process-wide, so these cases run in their own process.
    #[tokio::test]
    async fn new_terms_pause_the_app_until_accepted_and_failed_checks_do_not() {
        const CHILD: &str = "VERENU_LEGAL_VERSIONS_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "legal_consent::tests::new_terms_pause_the_app_until_accepted_and_failed_checks_do_not"])
                .env(CHILD, "1")
                .status().unwrap();
            assert!(status.success());
            return;
        }
        use crate::legal_versions::{announce, check, required, tests::{http, serve_once}};
        let test_dir = std::env::temp_dir().join(format!("verenu-legal-versions-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&test_dir).unwrap();
        let settings = crate::data::store::SettingsHandle::empty_for_test(test_dir.join("settings.json"));
        settings.set(ACCEPTED_TERMS, json!(TERMS_VERSION)).unwrap();
        settings.set(ACCEPTED_PRIVACY, json!(PRIVACY_VERSION)).unwrap();
        settings.set(ACCEPTED_AT, json!(1)).unwrap();
        install_network_settings(settings.clone());
        require_consent().unwrap();

        let ask = |status: &'static str, body: String| {
            let settings = settings.clone();
            async move {
                let (url, server) = serve_once(http(status, &body));
                let result = check(&url, &required(&settings.snapshot().unwrap())).await;
                server.join().unwrap();
                result
            }
        };
        let pair = |terms: &str, privacy: &str| json!({ "termsVersion": terms, "privacyVersion": privacy }).to_string();

        // Same, older, and garbage answers leave the acceptance and the network alone.
        assert_eq!(ask("200 OK", pair(TERMS_VERSION, PRIVACY_VERSION)).await, Check::Same);
        for (status, body) in [("200 OK", pair("2020-01-01", "2020-01-01")), ("200 OK", "garbage".into()), ("503 Down", String::new())] {
            assert!(matches!(ask(status, body).await, Check::Failed(_)));
        }
        require_consent().unwrap();
        assert!(!has_outdated_acceptance(&settings.snapshot().unwrap()));

        let Check::Newer(newer) = ask("200 OK", pair(TERMS_VERSION, "2026-11-03.2")).await else { panic!("expected newer versions") };
        announce(newer.clone());
        assert!(require_consent().is_err());
        require_network().expect("new terms pause only analytics and Verenu's service");
        let snapshot = settings.snapshot().unwrap();
        assert!(has_outdated_acceptance(&snapshot));
        assert_eq!(analytics_state(&snapshot), crate::analytics::AnalyticsState::Paused);
        assert_eq!(snapshot.get(ACCEPTED_PRIVACY), Some(&json!(PRIVACY_VERSION)), "the earlier acceptance is kept");
        assert_eq!(required(&snapshot), newer);

        settings.set(ACCEPTED_PRIVACY, json!("2026-11-03.2")).unwrap();
        require_consent().unwrap();
        // The unsent acceptance reports the versions that were accepted, not the built-in ones.
        let (url, server) = serve_once(http("409 Conflict", ""));
        assert!(sync_acceptance_to(&settings, "synthetic-id", "synthetic-secret", 1, &url).await);
        assert!(server.join().unwrap().starts_with("POST"));
        require_consent().expect("a refusal alone does not clear the acceptance");
        // A server that later falls back does not ask again.
        assert!(matches!(ask("200 OK", pair(TERMS_VERSION, PRIVACY_VERSION)).await, Check::Failed(_)));
        require_consent().unwrap();
        std::fs::remove_dir_all(test_dir).unwrap();
    }

    #[test]
    fn the_launch_check_backs_off_and_stops_after_an_answer() {
        let start = std::time::Instant::now();
        let mut launch_check = LaunchCheck::default();
        assert!(launch_check.due(start));
        for minutes in [1, 2, 4, 8, 16, 32, 60, 60] {
            launch_check.failed(start);
            let wait = std::time::Duration::from_secs(60 * minutes);
            assert!(!launch_check.due(start + wait - std::time::Duration::from_secs(1)));
            assert!(launch_check.due(start + wait));
        }
        launch_check.done = true;
        assert!(!launch_check.due(start + std::time::Duration::from_secs(86_400)));
    }

    #[test]
    fn the_launch_check_needs_consent_and_service_checks() {
        let allowed = |extra: Option<(&str, bool)>| {
            LaunchCheck::allowed(&SettingsSnapshot::from_pairs(
                [(ACCEPTED_TERMS.to_owned(), json!(TERMS_VERSION)), (ACCEPTED_PRIVACY.to_owned(), json!(PRIVACY_VERSION))]
                    .into_iter()
                    .chain(extra.map(|(key, value)| (key.to_owned(), json!(value)))),
            ))
        };
        assert!(allowed(None));
        assert!(!allowed(Some((crate::data::store::VERENU_SERVICE_CHECKS_ENABLED, false))));
        assert!(!allowed(Some((SKIPPED, true))));
        assert!(!LaunchCheck::allowed(&SettingsSnapshot::from_pairs([])));
    }

    #[tokio::test]
    async fn acceptance_conflict_is_detected_before_local_acceptance() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 2048];
            loop {
                let count = socket.read(&mut chunk).unwrap();
                request.extend_from_slice(&chunk[..count]);
                if String::from_utf8_lossy(&request).contains(PRIVACY_VERSION) { break; }
                assert!(count > 0);
            }
            let request = String::from_utf8(request).unwrap();
            assert!(request.contains(TERMS_VERSION));
            assert!(request.contains(PRIVACY_VERSION));
            socket.write_all(b"HTTP/1.1 409 Conflict\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        let result = post_acceptance(&format!("http://{address}"), "synthetic-id", "synthetic-secret", &Versions::built_in(), 1).await;
        server.join().unwrap();
        assert_eq!(result, AcceptanceResult::Conflict);
        assert!(!permits_network(&SettingsSnapshot::from_pairs([])));
    }

    #[test]
    fn deletion_distinguishes_new_skippers_from_legacy_identities() {
        assert!(!possible_prior_acceptance(&SettingsSnapshot::from_pairs([])));
        assert!(!possible_prior_acceptance(&SettingsSnapshot::from_pairs([
            (INSTALL_ID.into(), json!("synthetic-id")),
            (EVER_ACCEPTED.into(), json!(false)),
        ])));
        assert!(possible_prior_acceptance(&SettingsSnapshot::from_pairs([
            (INSTALL_ID.into(), json!("legacy-id")),
        ])));
        assert!(possible_prior_acceptance(&SettingsSnapshot::from_pairs([
            (EVER_ACCEPTED.into(), json!(false)),
            (ACCEPTED_AT.into(), json!(1)),
        ])));
    }

    #[test]
    fn consent_requires_both_current_versions_and_no_pending_deletion() {
        let snapshot = |terms: &str, privacy: &str, pending: bool| {
            SettingsSnapshot::from_pairs([
                (ACCEPTED_TERMS.into(), json!(terms)),
                (ACCEPTED_PRIVACY.into(), json!(privacy)),
                (DELETE_PENDING.into(), json!(pending)),
            ])
        };
        assert!(!permits_network(&SettingsSnapshot::from_pairs([])));
        assert!(!permits_network(&snapshot("old", PRIVACY_VERSION, false)));
        assert!(!permits_network(&snapshot(TERMS_VERSION, "old", false)));
        assert!(!permits_network(&snapshot(TERMS_VERSION, "2026-11-03", false)));
        assert!(!permits_network(&snapshot(
            TERMS_VERSION,
            PRIVACY_VERSION,
            true
        )));
        assert!(permits_network(&snapshot(
            TERMS_VERSION,
            PRIVACY_VERSION,
            false
        )));
        assert!(!permits_network(&SettingsSnapshot::from_pairs([
            (ACCEPTED_TERMS.into(), json!(TERMS_VERSION)),
            (ACCEPTED_PRIVACY.into(), json!(PRIVACY_VERSION)),
            (SKIPPED.into(), json!(true)),
        ])));
    }

    #[test]
    fn consent_gate_prevents_mock_transport_when_skipped() {
        let calls = std::cell::Cell::new(0);
        let send = |settings: &SettingsSnapshot| {
            if consent_result(permits_network(settings)).is_ok() {
                calls.set(calls.get() + 1);
            }
        };
        send(&SettingsSnapshot::from_pairs([]));
        assert_eq!(calls.get(), 0);
        send(&SettingsSnapshot::from_pairs([
            (ACCEPTED_TERMS.into(), json!(TERMS_VERSION)),
            (ACCEPTED_PRIVACY.into(), json!(PRIVACY_VERSION)),
        ]));
        assert_eq!(calls.get(), 1);
    }

    #[tokio::test]
    async fn only_analytics_and_verenu_service_transport_need_consent() {
        const CHILD: &str = "VERENU_CONSENT_TRANSPORT_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "legal_consent::tests::only_analytics_and_verenu_service_transport_need_consent"])
                .env(CHILD, "1")
                .status().unwrap();
            assert!(status.success());
            return;
        }
        use std::io::{Read, Write};
        let test_dir = std::env::temp_dir().join(format!("verenu-consent-transport-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&test_dir).unwrap();
        std::env::set_var("VERENU_APP_DATA_DIR_OVERRIDE", &test_dir);
        let settings = crate::data::store::SettingsHandle::empty_for_test(test_dir.join("settings.json"));
        settings.set(SKIPPED, json!(true)).unwrap();
        install_network_settings(settings.clone());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let analytics_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        analytics_listener.set_nonblocking(true).unwrap();
        let analytics_url = format!("http://{}/capture", analytics_listener.local_addr().unwrap());
        let analytics_enabled = AtomicBool::new(true);
        let cleanup_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        cleanup_listener.set_nonblocking(true).unwrap();
        let acceptance_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        acceptance_listener.set_nonblocking(true).unwrap();
        let acceptance_url = format!("http://{}/accept", acceptance_listener.local_addr().unwrap());
        let provider = crate::api::custom::CustomProvider {
            id: crate::api::custom::new_custom_id(), name: "fixture".into(),
            protocol: crate::api::custom::CustomProtocol::Openai,
            base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
            requires_key: false, supports_transcription: true, supports_cleanup: true,
            auth_header: None, extra_headers: Default::default(), body_overrides: None,
            transcription_models: vec![], cleanup_models: vec![],
        };
        let vocabulary = crate::local_stt::vocabulary::Vocabulary::default();
        let request = || crate::api::transcription::transcribe(bytes::Bytes::from_static(b"fixture"), crate::api::Target::Custom(Box::new(provider.clone())), "", "en", "fixture", 0, &vocabulary);
        let mut cleanup_provider = provider.clone();
        cleanup_provider.base_url = format!("http://{}/v1", cleanup_listener.local_addr().unwrap());
        cleanup_provider.supports_cleanup = true;
        let cleanup_request = || crate::api::cleanup::cleanup_with_alternate_and_evidence(
            "synthetic", crate::api::Target::Custom(Box::new(cleanup_provider.clone())), "", "fixture", "formal", "medium", "", "", None, None, None, 0,
        );
        assert!(crate::analytics::deliver_analytics(&analytics_url, "token", &[&json!({"event": "synthetic"})], &analytics_enabled).await.is_none());
        assert_eq!(analytics_listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
        assert!(!sync_acceptance_to(&settings, "synthetic-id", "synthetic-secret", 1, &acceptance_url).await);
        assert_eq!(acceptance_listener.accept().unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
        assert_eq!(crate::api::service_status::fetch_raw().await.unwrap_err().to_string(), "consent_required");
        // The terms are still skipped, and the person's own providers keep working.
        assert!(crate::commands::check_domain_exists("127.0.0.1".into()).await.unwrap());
        let cleanup_server = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let mut socket = loop {
                match cleanup_listener.accept() {
                    Ok((socket, _)) => { socket.set_nonblocking(false).unwrap(); break socket }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(10)),
                    Err(e) => panic!("mock cleanup transport failed: {e}"),
                }
            };
            socket.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 4096];
            loop {
                let size = socket.read(&mut buffer).unwrap();
                assert!(size > 0);
                request.extend_from_slice(&buffer[..size]);
                if let Some(end) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&request[..end]);
                    let length = headers.lines().filter_map(|line| line.split_once(':'))
                        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                        .and_then(|(_, value)| value.trim().parse::<usize>().ok()).unwrap();
                    if request.len() >= end + 4 + length { break; }
                }
                assert!(request.len() < 1024 * 1024);
            }
            let body = r#"{"choices":[{"message":{"content":"fixture"}}]}"#;
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
        });
        assert_eq!(cleanup_request().await.unwrap(), "fixture");
        cleanup_server.join().unwrap();
        FORCED_OFF.store(true, Ordering::Release);
        settings.set(ACCEPTED_TERMS, json!(TERMS_VERSION)).unwrap();
        settings.set(ACCEPTED_PRIVACY, json!(PRIVACY_VERSION)).unwrap();
        settings.set(SKIPPED, json!(false)).unwrap();
        assert!(verenu_permit().await.is_err());
        FORCED_OFF.store(false, Ordering::Release);
        settings.set(SYNC_PENDING, json!(true)).unwrap();
        let acceptance_server = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let mut socket = loop {
                match acceptance_listener.accept() {
                    Ok((socket, _)) => { socket.set_nonblocking(false).unwrap(); break socket }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(10)),
                    Err(e) => panic!("mock acceptance transport failed: {e}"),
                }
            };
            socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 4096];
            while !String::from_utf8_lossy(&request).contains("2026-11-03.1") {
                let size = socket.read(&mut buffer).unwrap();
                assert!(size > 0);
                request.extend_from_slice(&buffer[..size]);
            }
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        assert!(!sync_acceptance_to(&settings, "synthetic-id", "synthetic-secret", 1, &acceptance_url).await);
        acceptance_server.join().unwrap();
        assert_eq!(settings.get(SYNC_PENDING), Some(json!(false)));
        let analytics_server = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let mut socket = loop {
                match analytics_listener.accept() {
                    Ok((socket, _)) => { socket.set_nonblocking(false).unwrap(); break socket }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(10)),
                    Err(e) => panic!("mock analytics transport failed: {e}"),
                }
            };
            let mut buffer = [0; 4096];
            let _ = socket.read(&mut buffer);
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        assert!(crate::analytics::deliver_analytics(&analytics_url, "token", &[&json!({"event": "synthetic"})], &analytics_enabled).await.unwrap().is_ok());
        analytics_server.join().unwrap();
        let server = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let mut socket = loop {
                match listener.accept() {
                    Ok((socket, _)) => { socket.set_nonblocking(false).unwrap(); break socket }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(10)),
                    Err(e) => panic!("mock transport failed: {e}"),
                }
            };
            socket.set_read_timeout(Some(std::time::Duration::from_secs(10))).unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 4096];
            loop {
                let size = socket.read(&mut buffer).unwrap();
                assert!(size > 0);
                request.extend_from_slice(&buffer[..size]);
                if let Some(end) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&request[..end]);
                    let length = headers.lines().filter_map(|line| line.split_once(':'))
                        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                        .and_then(|(_, value)| value.trim().parse::<usize>().ok()).unwrap();
                    if request.len() >= end + 4 + length { break; }
                }
                assert!(request.len() < 1024 * 1024);
            }
            let body = r#"{"text":"fixture"}"#;
            write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body).unwrap();
        });
        assert_eq!(request().await.unwrap(), "fixture");
        server.join().unwrap();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let download = tokio::spawn(async move {
            let _permit = network_permit().await.unwrap();
            started_tx.send(()).unwrap();
            while_network_allowed(std::future::pending::<()>()).await
        });
        started_rx.await.unwrap();
        settings.set(ACCEPTED_TERMS, serde_json::Value::Null).unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert!(!download.is_finished(), "outdated terms do not stop a download");
        settings.set(DELETE_PENDING, json!(true)).unwrap();
        assert!(tokio::time::timeout(std::time::Duration::from_secs(2), download).await.unwrap().unwrap().is_err());
        std::fs::remove_dir_all(test_dir).unwrap();
    }
}
