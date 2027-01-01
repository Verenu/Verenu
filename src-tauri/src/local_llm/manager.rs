use super::binary::{ensure_llama_server_binary, LocalLlmRuntimeEventPayload, LocalLlmRuntimeInfo};
use super::download::{
    cleanup_failed_download_artifacts, download_model, LocalLlmModelEventPayload,
};
use super::model::{built_in_model_manifests, manifest_by_id, LocalLlmModelInfo};
use super::runtime::{
    read_prompt_ahead, request_cleanup, request_cleanup_with_alternate, start_server,
    ManagedLocalLlmServer,
};
use std::future::Future;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

#[derive(Clone)]
pub struct LocalLlmManager {
    server: Arc<Mutex<Option<ManagedLocalLlmServer>>>,
    pub current_model_id: Arc<Mutex<Option<String>>>,
    pub last_activity_ms: Arc<AtomicU64>,
    pub is_loading: Arc<Mutex<bool>>,
    pub loading_condvar: Arc<Condvar>,
    pub shutdown_signal: Arc<AtomicBool>,
    download_task: Arc<Mutex<Option<DownloadTaskState>>>,
    runtime_download: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    active_requests: Arc<AtomicU32>,
    request_start_gate: Arc<Mutex<()>>,
    pub(crate) preload_gate: Arc<tokio::sync::RwLock<()>>,
}

#[derive(Clone)]
struct DownloadTaskState {
    model_id: String,
    cancel: Arc<AtomicBool>,
}

struct LoadSlotGuard {
    is_loading: Arc<Mutex<bool>>,
    loading_condvar: Arc<Condvar>,
}

impl Drop for LoadSlotGuard {
    fn drop(&mut self) {
        if let Ok(mut loading) = self.is_loading.lock() {
            *loading = false;
        }
        self.loading_condvar.notify_all();
    }
}

struct ActiveRequestGuard<'a>(&'a AtomicU32);

impl Drop for ActiveRequestGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct LocalLlmState {
    pub current_model_id: Option<String>,
    pub is_loaded: bool,
    pub is_loading: bool,
    pub is_downloading: bool,
    pub downloading_model_id: Option<String>,
    pub endpoint: Option<String>,
}

impl LocalLlmManager {
    pub fn new() -> Self {
        Self {
            server: Arc::new(Mutex::new(None)),
            current_model_id: Arc::new(Mutex::new(None)),
            last_activity_ms: Arc::new(AtomicU64::new(now_ms())),
            is_loading: Arc::new(Mutex::new(false)),
            loading_condvar: Arc::new(Condvar::new()),
            shutdown_signal: Arc::new(AtomicBool::new(false)),
            download_task: Arc::new(Mutex::new(None)),
            runtime_download: Arc::new(Mutex::new(None)),
            active_requests: Arc::new(AtomicU32::new(0)),
            request_start_gate: Arc::new(Mutex::new(())),
            preload_gate: Arc::new(tokio::sync::RwLock::new(())),
        }
    }

    pub fn shared_models_root() -> PathBuf {
        crate::app_data_dir().join("models")
    }

    pub fn models_root() -> PathBuf {
        Self::shared_models_root().join("cleanup")
    }

    pub fn prepare_models_dir(&self) -> anyhow::Result<PathBuf> {
        let root = Self::models_root();
        std::fs::create_dir_all(&root)?;
        Ok(root)
    }

    pub fn list_models(&self) -> anyhow::Result<Vec<LocalLlmModelInfo>> {
        let root = self.prepare_models_dir()?;
        let downloading_model_id = self
            .download_task
            .lock()
            .map_err(|_| anyhow::anyhow!("download state lock poisoned"))?
            .as_ref()
            .map(|state| state.model_id.clone());

        Ok(built_in_model_manifests()
            .into_iter()
            .map(|manifest| {
                manifest.to_info(&root, downloading_model_id.as_deref() == Some(manifest.id))
            })
            .collect())
    }

    pub fn state(&self) -> LocalLlmState {
        let current_model_id = self
            .current_model_id
            .lock()
            .ok()
            .and_then(|guard| guard.clone());
        let server_guard = self.server.lock().ok();
        let endpoint = server_guard
            .as_ref()
            .and_then(|guard| guard.as_ref().map(|server| server.endpoint.clone()));
        let is_loaded = server_guard.as_ref().is_some_and(|guard| guard.is_some());
        let is_loading = self.is_loading.lock().map(|guard| *guard).unwrap_or(false);
        let download_state = self
            .download_task
            .lock()
            .ok()
            .and_then(|guard| guard.clone());
        LocalLlmState {
            current_model_id,
            is_loaded,
            is_loading,
            is_downloading: download_state.is_some(),
            downloading_model_id: download_state.map(|state| state.model_id),
            endpoint,
        }
    }

    pub fn touch_activity(&self) {
        self.last_activity_ms.store(now_ms(), Ordering::Relaxed);
    }

    pub fn download_model(&self, app: &AppHandle, model_id: &str) -> anyhow::Result<()> {
        let manifest = manifest_by_id(model_id)
            .ok_or_else(|| anyhow::anyhow!("unknown local cleanup model: {model_id}"))?;
        let root = self.prepare_models_dir()?;
        self.download_runtime(app)?;
        if manifest.is_downloaded(&root) {
            let _ = app.emit(
                "local-llm-model-download-complete",
                LocalLlmModelEventPayload {
                    model_id: model_id.to_string(),
                    error: None,
                },
            );
            return Ok(());
        }

        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut guard = self
                .download_task
                .lock()
                .map_err(|_| anyhow::anyhow!("download state lock poisoned"))?;
            if let Some(active) = guard.as_ref() {
                if active.model_id == model_id {
                    return Ok(());
                }
                anyhow::bail!("another local cleanup model download is already running")
            }
            *guard = Some(DownloadTaskState {
                model_id: model_id.to_string(),
                cancel: Arc::clone(&cancel),
            });
        }

        let manager = self.clone();
        let app_handle = app.clone();
        let report = crate::analytics::ModelDownload::start(app, crate::analytics::DownloadKind::CleanupModel);
        tauri::async_runtime::spawn(async move {
            let started_at = Instant::now();
            let result = download_model(&app_handle, &manifest, &root, Arc::clone(&cancel)).await;
            report.end(&app_handle, &result, cancel.load(Ordering::Relaxed));
            // Free again only after the leftovers are gone, or a new download could lose its first files to that.
            let release = || if let Ok(mut guard) = manager.download_task.lock() { *guard = None; };

            match &result {
                Ok(()) => {
                    release();
                    log::info!(
                        "local-llm: download finished id={} elapsed_ms={}",
                        manifest.id,
                        started_at.elapsed().as_millis()
                    );
                    let _ = app_handle.emit(
                        "local-llm-model-download-complete",
                        LocalLlmModelEventPayload {
                            model_id: manifest.id.to_string(),
                            error: None,
                        },
                    );
                    crate::system::notify::notify_model_download_complete(
                        &app_handle,
                        manifest.name,
                    );
                }
                Err(err) => {
                    let was_cancelled = cancel.load(Ordering::Relaxed);
                    log::error!(
                        "local-llm: download task failed id={} elapsed_ms={} was_cancelled={} error={err:?}",
                        manifest.id,
                        started_at.elapsed().as_millis(),
                        was_cancelled
                    );
                    let cleanup_manifest = manifest.clone();
                    let cleanup_root = root.clone();
                    let _ = tokio::task::spawn_blocking(move || {
                        cleanup_failed_download_artifacts(
                            &cleanup_manifest,
                            &cleanup_root,
                            was_cancelled,
                        );
                    })
                    .await;
                    release();

                    if !was_cancelled {
                        crate::analytics::local_model_failed(&app_handle, err);
                        let _ = app_handle.emit(
                            "verenu:error",
                            format!(
                                "Could not download the cleanup model. {}",
                                crate::api::user_facing_error(err)
                            ),
                        );
                    }

                    let _ = app_handle.emit(
                        "local-llm-model-download-failed",
                        LocalLlmModelEventPayload {
                            model_id: manifest.id.to_string(),
                            error: Some(err.to_string()),
                        },
                    );
                }
            }
        });
        Ok(())
    }

    pub fn runtime_info(&self) -> LocalLlmRuntimeInfo {
        let is_downloading = self
            .runtime_download
            .lock()
            .map(|guard| guard.is_some())
            .unwrap_or(false);
        super::binary::runtime_info(is_downloading)
    }

    pub fn download_runtime(&self, app: &AppHandle) -> anyhow::Result<()> {
        if super::binary::is_runtime_available() {
            let _ = app.emit(
                "local-llm-runtime-download-complete",
                LocalLlmRuntimeEventPayload { error: None },
            );
            return Ok(());
        }

        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut guard = self
                .runtime_download
                .lock()
                .map_err(|_| anyhow::anyhow!("runtime download state lock poisoned"))?;
            if guard.is_some() {
                return Ok(());
            }
            *guard = Some(Arc::clone(&cancel));
        }

        let manager = self.clone();
        let app_handle = app.clone();
        let report = crate::analytics::ModelDownload::start(app, crate::analytics::DownloadKind::CleanupEngine);
        tauri::async_runtime::spawn(async move {
            let started_at = Instant::now();
            let result = ensure_llama_server_binary(&app_handle, &cancel).await;
            report.end(&app_handle, &result, cancel.load(Ordering::Relaxed));
            // Free again only after the leftovers are gone, or a new download could lose its first files to that.
            let release = || if let Ok(mut guard) = manager.runtime_download.lock() { *guard = None; };

            match &result {
                Ok(_) => {
                    release();
                    log::info!(
                        "local-llm: runtime download finished elapsed_ms={}",
                        started_at.elapsed().as_millis()
                    );
                    let _ = app_handle.emit(
                        "local-llm-runtime-download-complete",
                        LocalLlmRuntimeEventPayload { error: None },
                    );
                }
                Err(err) => {
                    let was_cancelled = cancel.load(Ordering::Relaxed);
                    log::error!(
                        "local-llm: runtime download failed elapsed_ms={} was_cancelled={} error={err:?}",
                        started_at.elapsed().as_millis(),
                        was_cancelled
                    );
                    let runtime_root = super::binary::runtime_root();
                    let _ = tokio::task::spawn_blocking(move || {
                        super::binary::cleanup_failed_runtime_download(&runtime_root);
                    })
                    .await;
                    release();

                    if !was_cancelled {
                        crate::analytics::local_model_failed(&app_handle, err);
                        let _ = app_handle.emit(
                            "verenu:error",
                            format!(
                                "Could not download the local cleanup engine. {}",
                                crate::api::user_facing_error(err)
                            ),
                        );
                    }

                    let _ = app_handle.emit(
                        "local-llm-runtime-download-failed",
                        LocalLlmRuntimeEventPayload {
                            error: Some(err.to_string()),
                        },
                    );
                }
            }
        });
        Ok(())
    }

    pub fn cancel_runtime_download(&self) -> anyhow::Result<()> {
        let guard = self
            .runtime_download
            .lock()
            .map_err(|_| anyhow::anyhow!("runtime download state lock poisoned"))?;
        if let Some(cancel) = guard.as_ref() {
            cancel.store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    pub(crate) async fn wait_for_downloads_to_stop(&self) -> anyhow::Result<()> {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let model_active = self.download_task.lock().map_err(|_| anyhow::anyhow!("download state lock poisoned"))?.is_some();
                let runtime_active = self.runtime_download.lock().map_err(|_| anyhow::anyhow!("runtime download state lock poisoned"))?.is_some();
                if !model_active && !runtime_active { return Ok(()); }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }).await.map_err(|_| anyhow::anyhow!("downloads did not stop"))?
    }

    pub async fn delete_runtime(&self, app: &AppHandle) -> anyhow::Result<()> {
        self.cancel_runtime_download()?;
        let _gate = self.preload_gate.write().await;
        self.unload(app);
        super::binary::delete_runtime(&super::binary::runtime_root())?;
        let _ = app.emit(
            "local-llm-runtime-deleted",
            LocalLlmRuntimeEventPayload { error: None },
        );
        Ok(())
    }

    #[cfg_attr(not(desktop), allow(dead_code))]
    pub(crate) fn is_downloading(&self) -> bool {
        self.download_task.lock().is_ok_and(|task| task.is_some())
            || self.runtime_download.lock().is_ok_and(|task| task.is_some())
    }

    pub fn cancel_download(&self, model_id: Option<&str>) -> anyhow::Result<()> {
        let guard = self
            .download_task
            .lock()
            .map_err(|_| anyhow::anyhow!("download state lock poisoned"))?;
        let Some(active) = guard.as_ref() else {
            return Ok(());
        };
        if model_id.is_none_or(|value| value == active.model_id) {
            active.cancel.store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    pub async fn delete_model(&self, app: &AppHandle, model_id: &str) -> anyhow::Result<()> {
        let manifest = manifest_by_id(model_id)
            .ok_or_else(|| anyhow::anyhow!("unknown local cleanup model: {model_id}"))?;
        let root = self.prepare_models_dir()?;
        self.cancel_download(Some(model_id))?;
        let _gate = self.preload_gate.write().await;
        if self
            .current_model_id
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
            .as_deref()
            == Some(model_id)
        {
            self.unload(app);
        }

        let final_path = manifest.final_path(&root);
        if final_path.exists() {
            remove_dir_all_with_retry(&final_path).await?;
        }
        let _ = remove_dir_all_with_retry(&manifest.partial_download_path(&root)).await;
        let _ = app.emit(
            "local-llm-model-deleted",
            LocalLlmModelEventPayload {
                model_id: model_id.to_string(),
                error: None,
            },
        );
        Ok(())
    }

    pub async fn cleanup_with_prompt(
        &self,
        app: &AppHandle,
        model_id: &str,
        raw_text: &str,
        prompt: &str,
        max_tokens: u32,
    ) -> anyhow::Result<String> {
        self.cleanup_with_prompt_and_alternate(app, model_id, raw_text, prompt, None, max_tokens, || {})
            .await
    }

    /// `on_ready` runs once the model is in memory, before it starts on the text.
    #[allow(clippy::too_many_arguments)]
    pub async fn cleanup_with_prompt_and_alternate(
        &self,
        app: &AppHandle,
        model_id: &str,
        primary_text: &str,
        prompt: &str,
        alternate_text: Option<&str>,
        max_tokens: u32,
        on_ready: impl FnOnce(),
    ) -> anyhow::Result<String> {
        let _use_guard = self.preload_gate.read().await;
        let start_gate = self
            .request_start_gate
            .lock()
            .map_err(|_| anyhow::anyhow!("local cleanup request gate poisoned"))?;
        self.active_requests.fetch_add(1, Ordering::SeqCst);
        drop(start_gate);
        let _busy = ActiveRequestGuard(&self.active_requests);

        self.ensure_loaded(app, model_id).await?;
        on_ready();
        self.touch_activity();
        let endpoint = self
            .server
            .lock()
            .map_err(|_| anyhow::anyhow!("local cleanup server lock poisoned"))?
            .as_ref()
            .map(|server| server.endpoint.clone())
            .ok_or_else(|| anyhow::anyhow!("local cleanup model is not loaded"))?;
        let output = if alternate_text.is_some() {
            request_cleanup_with_alternate(
                &endpoint,
                model_id,
                prompt,
                primary_text,
                alternate_text,
                max_tokens,
            )
            .await
        } else {
            request_cleanup(&endpoint, model_id, prompt, primary_text, max_tokens).await
        };
        self.touch_activity();
        output
    }

    /// Loads the model while the user is still speaking. When this call did the
    /// loading and `prompt` is set, the engine also reads that prompt so the
    /// first cleanup only has to read what differs.
    pub(crate) async fn preload_if_idle(
        &self,
        app: &AppHandle,
        model_id: &str,
        prompt: Option<&str>,
        still_recording: impl FnOnce() -> bool,
        still_wanted: impl Fn() -> bool,
    ) -> anyhow::Result<bool> {
        self.try_preload_with(
            still_recording,
            || self.ensure_loaded(app, model_id),
            || async {
                let endpoint = self
                    .server
                    .lock()
                    .ok()
                    .and_then(|guard| guard.as_ref().map(|server| server.endpoint.clone()));
                if let (Some(endpoint), Some(prompt)) = (endpoint, prompt) {
                    read_prompt_ahead(&endpoint, model_id, prompt, still_wanted).await;
                }
            },
        )
        .await
    }

    async fn try_preload_with<L, W>(
        &self,
        still_recording: impl FnOnce() -> bool,
        load: impl FnOnce() -> L,
        after_fresh_load: impl FnOnce() -> W,
    ) -> anyhow::Result<bool>
    where
        L: Future<Output = anyhow::Result<bool>>,
        W: Future<Output = ()>,
    {
        let Ok(gate) = self.preload_gate.try_write() else {
            return Ok(false);
        };
        if !still_recording() {
            return Ok(true);
        }
        let start_gate = self.request_start_gate.lock()
            .map_err(|_| anyhow::anyhow!("local cleanup request gate poisoned"))?;
        self.active_requests.fetch_add(1, Ordering::SeqCst);
        drop(start_gate);
        // Held to the end, so idle unload cannot stop the engine mid-read.
        let _busy = ActiveRequestGuard(&self.active_requests);
        let freshly_loaded = load().await?;
        // A real cleanup waits on this gate, so it must not cover the read.
        drop(gate);
        if freshly_loaded {
            after_fresh_load().await;
        }
        Ok(true)
    }

    pub(crate) fn take_if_idle(&self, app: &AppHandle) -> anyhow::Result<Option<ManagedLocalLlmServer>> {
        let _request_gate = self
            .request_start_gate
            .lock()
            .map_err(|_| anyhow::anyhow!("local cleanup request gate poisoned"))?;
        let active_requests = self.active_requests.load(Ordering::SeqCst);
        if active_requests > 0 {
            return Ok(None);
        }
        let is_loaded = self
            .current_model_id
            .lock()
            .map(|guard| guard.is_some())
            .unwrap_or(false);
        if !is_loaded {
            return Ok(None);
        }
        let settings = crate::data::store::settings_snapshot(app).map_err(anyhow::Error::msg)?;
        let cfg = crate::data::store::load_pipeline_config(&settings);
        let idle_limit = match cfg.local_model_memory_policy.as_str() {
            "keep_loaded" => return Ok(None),
            "unload_after_15m" => Duration::from_secs(15 * 60),
            "unload_immediately" => Duration::from_secs(0),
            _ => Duration::from_secs(5 * 60),
        };
        let last_ms = self.last_activity_ms.load(Ordering::Relaxed);
        let idle_for = Duration::from_millis(now_ms().saturating_sub(last_ms));
        if should_unload_if_idle(active_requests, idle_for, idle_limit) {
            let server = self.server.lock().map_err(|_| anyhow::anyhow!("local cleanup server lock poisoned"))?.take();
            if let Ok(mut id) = self.current_model_id.lock() {
                *id = None;
            }
            let _ = app.emit("local-llm-model-state", serde_json::json!({ "status": "unloaded" }));
            return Ok(server);
        }
        Ok(None)
    }

    pub fn unload(&self, app: &AppHandle) {
        if let Ok(mut guard) = self.server.lock() {
            if let Some(server) = guard.as_mut() {
                let _ = server.stop();
            }
            *guard = None;
        }
        if let Ok(mut guard) = self.current_model_id.lock() {
            let had_model = guard.is_some();
            *guard = None;
            if had_model {
                let _ = app.emit(
                    "local-llm-model-state",
                    serde_json::json!({ "status": "unloaded" }),
                );
            }
        }
    }

    pub fn unload_for_resource_pressure(&self, app: &AppHandle) {
        let Ok(_request_gate) = self.request_start_gate.lock() else {
            log::warn!("local-llm: request gate poisoned; skipping resource-pressure unload");
            return;
        };
        if self.active_requests.load(Ordering::SeqCst) > 0 {
            log::debug!(
                "local-llm: skipping resource-pressure unload, a cleanup request is in flight"
            );
            return;
        }
        let was_loaded = self
            .current_model_id
            .lock()
            .map(|guard| guard.is_some())
            .unwrap_or(false);
        if was_loaded {
            self.unload(app);
        }
    }

    fn wait_for_load_slot(&self, model_id: &str) -> anyhow::Result<Option<LoadSlotGuard>> {
        let mut loading = self
            .is_loading
            .lock()
            .map_err(|_| anyhow::anyhow!("local cleanup loading lock poisoned"))?;
        while *loading {
            loading = self
                .loading_condvar
                .wait(loading)
                .map_err(|_| anyhow::anyhow!("local cleanup loading wait poisoned"))?;
        }
        if self.is_model_loaded(model_id)? {
            return Ok(None);
        }
        *loading = true;
        Ok(Some(LoadSlotGuard {
            is_loading: self.is_loading.clone(),
            loading_condvar: self.loading_condvar.clone(),
        }))
    }

    /// Returns whether this call loaded the model.
    async fn ensure_loaded(&self, app: &AppHandle, model_id: &str) -> anyhow::Result<bool> {
        if self.is_model_loaded(model_id)? {
            return Ok(false);
        }
        let manager = self.clone();
        let model_id_for_slot = model_id.to_owned();
        let should_load =
            tokio::task::spawn_blocking(move || manager.wait_for_load_slot(&model_id_for_slot))
                .await
                .map_err(|err| anyhow::anyhow!("local cleanup loading task failed: {err}"))??;
        let Some(_slot_guard) = should_load else {
            return Ok(false);
        };
        self.load_model_inner(app, model_id).await?;
        Ok(true)
    }

    fn is_model_loaded(&self, model_id: &str) -> anyhow::Result<bool> {
        let server = self
            .server
            .lock()
            .map_err(|_| anyhow::anyhow!("local cleanup server lock poisoned"))?;
        let current_model_id = self
            .current_model_id
            .lock()
            .map_err(|_| anyhow::anyhow!("local cleanup model id lock poisoned"))?;
        Ok(server.is_some() && current_model_id.as_deref() == Some(model_id))
    }

    async fn load_model_inner(&self, app: &AppHandle, model_id: &str) -> anyhow::Result<()> {
        let manifest = manifest_by_id(model_id)
            .ok_or_else(|| anyhow::anyhow!("unknown local cleanup model: {model_id}"))?;
        let root = self.prepare_models_dir()?;
        if !manifest.is_downloaded(&root) {
            anyhow::bail!("Download the selected local cleanup model.")
        }

        self.unload(app);
        let _ = app.emit(
            "local-llm-model-state",
            serde_json::json!({ "status": "loading_started", "model_id": model_id }),
        );
        let server = start_server(app, &manifest, &root).await?;

        if let Ok(mut guard) = self.server.lock() {
            *guard = Some(server);
        }
        if let Ok(mut guard) = self.current_model_id.lock() {
            *guard = Some(model_id.to_string());
        }
        self.touch_activity();
        let _ = app.emit(
            "local-llm-model-state",
            serde_json::json!({ "status": "loaded", "model_id": model_id }),
        );
        Ok(())
    }
}

async fn remove_dir_all_with_retry(path: &std::path::Path) -> std::io::Result<()> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || remove_dir_all_with_retry_blocking(&path))
        .await
        .map_err(std::io::Error::other)?
}

fn remove_dir_all_with_retry_blocking(path: &std::path::Path) -> std::io::Result<()> {
    let mut last_err = None;
    for attempt in 0..10 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(100));
        }
        match std::fs::remove_dir_all(path) {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => last_err = Some(err),
        }
    }
    Err(last_err.expect("loop runs at least once"))
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn should_unload_if_idle(active_requests: u32, idle_for: Duration, idle_limit: Duration) -> bool {
    active_requests == 0 && idle_for >= idle_limit
}

#[cfg(test)]
mod tests {
    use super::{should_unload_if_idle, LocalLlmManager};
    use std::cell::Cell;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    #[tokio::test]
    async fn prompt_is_read_ahead_only_after_a_fresh_load() {
        for (recording, load, expected) in [
            (true, Ok(true), true),
            (true, Ok(false), false),
            (true, Err(()), false),
            (false, Ok(true), false),
        ] {
            let manager = LocalLlmManager::new();
            let read = Cell::new(false);
            let result = manager
                .try_preload_with(
                    || recording,
                    || async move { load.map_err(|()| anyhow::anyhow!("load failed")) },
                    || async { read.set(true) },
                )
                .await;
            assert_eq!(result.is_err(), load.is_err());
            assert_eq!(read.get(), expected, "recording={recording} load={load:?}");
            assert_eq!(manager.active_requests.load(Ordering::SeqCst), 0);
        }
    }

    #[tokio::test]
    async fn reading_ahead_blocks_idle_unload_but_not_a_real_cleanup() {
        let manager = LocalLlmManager::new();
        let checked = Cell::new(false);
        manager
            .try_preload_with(
                || true,
                || async {
                    assert!(manager.preload_gate.try_read().is_err());
                    Ok(true)
                },
                || async {
                    assert!(manager.preload_gate.try_read().is_ok());
                    assert_eq!(manager.active_requests.load(Ordering::SeqCst), 1);
                    checked.set(true);
                },
            )
            .await
            .unwrap();
        assert!(checked.get());
    }

    #[test]
    fn local_cleanup_models_root_uses_cleanup_subdir() {
        let path = LocalLlmManager::models_root();
        assert!(path.to_string_lossy().contains("models"));
        assert!(path.to_string_lossy().contains("cleanup"));
    }

    #[test]
    fn idle_unload_waits_for_active_cleanup_request() {
        assert!(!should_unload_if_idle(
            1,
            Duration::from_secs(60),
            Duration::ZERO
        ));
        assert!(should_unload_if_idle(
            0,
            Duration::from_secs(60),
            Duration::ZERO
        ));
    }
}
