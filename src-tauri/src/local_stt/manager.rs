use super::download::{
    cleanup_failed_download_artifacts, download_model, LocalSttModelEventPayload,
};
use super::engine::{load_engine, LoadedLocalSttEngine};
use super::model::{built_in_model_manifests, manifest_by_id, LocalSttModelInfo};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

#[derive(Clone)]
pub struct LocalTranscriptionManager {
    pub engine: Arc<Mutex<Option<LoadedLocalSttEngine>>>,
    pub current_model_id: Arc<Mutex<Option<String>>>,
    pub last_activity_ms: Arc<AtomicU64>,
    pub is_loading: Arc<Mutex<bool>>,
    pub loading_condvar: Arc<Condvar>,
    pub shutdown_signal: Arc<AtomicBool>,
    pub recording_active: Arc<AtomicBool>,
    pub transcription_active: Arc<AtomicBool>,
    pub(crate) preload_gate: Arc<tokio::sync::RwLock<()>>,
    download_task: Arc<Mutex<Option<DownloadTaskState>>>,
}

pub struct TranscriptionPermit(Arc<AtomicBool>);

impl Drop for TranscriptionPermit {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(Clone)]
struct DownloadTaskState {
    model_id: String,
    cancel: Arc<AtomicBool>,
    completion: Arc<tokio::sync::Notify>,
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

#[derive(Clone, Debug, serde::Serialize)]
pub struct LocalTranscriptionState {
    pub current_model_id: Option<String>,
    pub is_loaded: bool,
    pub is_loading: bool,
    pub is_downloading: bool,
    pub downloading_model_id: Option<String>,
}

impl LocalTranscriptionManager {
    #[cfg(test)]
    pub(crate) fn start_fixture_download(
        &self,
        app: AppHandle,
        manifest: super::model::LocalSttModelManifest,
        root: PathBuf,
    ) -> (Arc<AtomicBool>, tokio::task::JoinHandle<anyhow::Result<()>>) {
        let cancel = Arc::new(AtomicBool::new(false));
        let completion = Arc::new(tokio::sync::Notify::new());
        *self.download_task.lock().unwrap() = Some(DownloadTaskState {
            model_id: manifest.id.into(),
            cancel: cancel.clone(),
            completion: completion.clone(),
        });
        let manager = self.clone();
        let task_cancel = cancel.clone();
        let task = tokio::spawn(async move {
            let result = download_model(&app, &manifest, &root, task_cancel).await;
            *manager.download_task.lock().unwrap() = None;
            completion.notify_waiters();
            result
        });
        (cancel, task)
    }

    pub fn new() -> Self {
        Self {
            engine: Arc::new(Mutex::new(None)),
            current_model_id: Arc::new(Mutex::new(None)),
            last_activity_ms: Arc::new(AtomicU64::new(now_ms())),
            is_loading: Arc::new(Mutex::new(false)),
            loading_condvar: Arc::new(Condvar::new()),
            shutdown_signal: Arc::new(AtomicBool::new(false)),
            recording_active: Arc::new(AtomicBool::new(false)),
            transcription_active: Arc::new(AtomicBool::new(false)),
            preload_gate: Arc::new(tokio::sync::RwLock::new(())),
            download_task: Arc::new(Mutex::new(None)),
        }
    }

    pub fn models_root() -> PathBuf {
        crate::app_data_dir().join("models").join("stt")
    }

    pub fn prepare_models_dir(&self) -> anyhow::Result<PathBuf> {
        let root = Self::models_root();
        std::fs::create_dir_all(&root)?;
        Ok(root)
    }

    pub fn list_models(&self) -> anyhow::Result<Vec<LocalSttModelInfo>> {
        let root = self.prepare_models_dir()?;
        let downloading_model_id = self
            .download_task
            .lock()
            .map_err(|_| anyhow::anyhow!("download state lock poisoned"))?
            .as_ref()
            .map(|state| state.model_id.clone());
        let models: Vec<LocalSttModelInfo> = built_in_model_manifests()
            .into_iter()
            .filter(|manifest| manifest.is_supported())
            .map(|manifest| {
                manifest.to_info(&root, downloading_model_id.as_deref() == Some(manifest.id))
            })
            .collect();
        log::debug!(
            "local-stt: list_models downloading_model_id={:?} downloaded=[{}]",
            downloading_model_id,
            models
                .iter()
                .filter(|m| m.is_downloaded)
                .map(|m| m.id.as_str())
                .collect::<Vec<_>>()
                .join(",")
        );
        Ok(models)
    }

    pub fn state(&self) -> LocalTranscriptionState {
        let current_model_id = self
            .current_model_id
            .lock()
            .ok()
            .and_then(|guard| guard.clone());
        let is_loaded = current_model_id.is_some();
        let is_loading = self.is_loading.lock().map(|guard| *guard).unwrap_or(false);
        let download_state = self
            .download_task
            .lock()
            .ok()
            .and_then(|guard| guard.clone());
        let state = LocalTranscriptionState {
            current_model_id,
            is_loaded,
            is_loading,
            is_downloading: download_state.is_some(),
            downloading_model_id: download_state.map(|state| state.model_id),
        };
        log::debug!(
            "local-stt: state current_model={:?} is_loaded={} is_loading={} is_downloading={} downloading={:?}",
            state.current_model_id,
            state.is_loaded,
            state.is_loading,
            state.is_downloading,
            state.downloading_model_id
        );
        state
    }

    pub fn touch_activity(&self) {
        self.last_activity_ms.store(now_ms(), Ordering::Relaxed);
    }

    pub fn set_recording_active(&self, active: bool) {
        self.recording_active.store(active, Ordering::Relaxed);
        if active {
            self.touch_activity();
        }
    }

    pub fn try_begin_transcription(&self) -> bool {
        self.transcription_active
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
    }

    pub fn transcription_permit(&self) -> Option<TranscriptionPermit> {
        self.try_begin_transcription()
            .then(|| TranscriptionPermit(Arc::clone(&self.transcription_active)))
    }

    pub fn download_model(&self, app: &AppHandle, model_id: &str) -> anyhow::Result<()> {
        let manifest = manifest_by_id(model_id)
            .ok_or_else(|| anyhow::anyhow!("unknown local model: {model_id}"))?;
        let has_bundle = super::fluid_download::has_bundle(manifest.id);
        anyhow::ensure!(
            manifest.url.is_some() || has_bundle,
            "{} is not available for download yet.",
            manifest.name
        );
        let source = manifest.url.unwrap_or("Hugging Face bundle");
        anyhow::ensure!(
            manifest.is_supported(),
            "This speech engine is unsupported on this platform"
        );
        let root = self.prepare_models_dir()?;

        if manifest.is_downloaded(&root) {
            log::info!(
                "local-stt: download requested for already-installed model id={model_id}, skipping and resyncing state"
            );
            let _ = app.emit(
                "local-stt-model-download-complete",
                LocalSttModelEventPayload {
                    model_id: model_id.to_string(),
                    error: None,
                },
            );
            return Ok(());
        }

        let cancel = Arc::new(AtomicBool::new(false));
        let completion = Arc::new(tokio::sync::Notify::new());

        {
            let mut guard = self
                .download_task
                .lock()
                .map_err(|_| anyhow::anyhow!("download state lock poisoned"))?;
            if let Some(active) = guard.as_ref() {
                if active.model_id == model_id {
                    log::info!(
                        "local-stt: download already in progress for id={model_id}, ignoring duplicate request"
                    );
                    return Ok(());
                }
                log::warn!(
                    "local-stt: refused download id={model_id}, another download is active id={}",
                    active.model_id
                );
                anyhow::bail!("another local model download is already running")
            }
            *guard = Some(DownloadTaskState {
                model_id: model_id.to_string(),
                cancel: Arc::clone(&cancel),
                completion: Arc::clone(&completion),
            });
        }

        log::info!("local-stt: download begin id={} source={}", model_id, source);
        let started_at = Instant::now();
        let manager = self.clone();
        let app_handle = app.clone();
        let report = crate::analytics::ModelDownload::start(app, crate::analytics::DownloadKind::SpeechModel);
        tauri::async_runtime::spawn(async move {
            let result = download_model(&app_handle, &manifest, &root, Arc::clone(&cancel)).await;
            report.end(&app_handle, &result, cancel.load(Ordering::Relaxed));

            if let Ok(mut guard) = manager.download_task.lock() {
                *guard = None;
            }
            completion.notify_waiters();
            log::info!(
                "local-stt: download task cleared active-download guard id={}",
                manifest.id
            );

            match &result {
                Ok(()) => {
                    log::info!(
                        "local-stt: download task finished id={} elapsed_ms={}",
                        manifest.id,
                        started_at.elapsed().as_millis()
                    );
                    let _ = app_handle.emit(
                        "local-stt-model-download-complete",
                        LocalSttModelEventPayload {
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
                        "local-stt: download task failed id={} elapsed_ms={} was_cancelled={} error={err:?}",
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

                    if !was_cancelled {
                        crate::analytics::local_model_failed(&app_handle, err);
                        let _ = app_handle.emit(
                            "verenu:error",
                            format!(
                                "Could not download the transcription model. {}",
                                crate::api::user_facing_error(err)
                            ),
                        );
                    }

                    let _ = app_handle.emit(
                        "local-stt-model-download-failed",
                        LocalSttModelEventPayload {
                            model_id: manifest.id.to_string(),
                            error: Some(err.to_string()),
                        },
                    );
                }
            }
        });
        Ok(())
    }

    #[cfg_attr(not(desktop), allow(dead_code))]
    pub(crate) fn is_downloading(&self) -> bool {
        self.download_task.lock().is_ok_and(|task| task.is_some())
    }

    pub fn cancel_download(&self, model_id: Option<&str>) -> anyhow::Result<()> {
        let guard = self
            .download_task
            .lock()
            .map_err(|_| anyhow::anyhow!("download state lock poisoned"))?;
        let Some(active) = guard.as_ref() else {
            log::info!("local-stt: cancel requested id={model_id:?} but no download is active");
            return Ok(());
        };
        if model_id.is_none_or(|value| value == active.model_id) {
            log::info!(
                "local-stt: cancelling active download id={}",
                active.model_id
            );
            active.cancel.store(true, Ordering::Relaxed);
        } else {
            log::info!(
                "local-stt: cancel requested id={model_id:?} did not match active download id={}",
                active.model_id
            );
        }
        Ok(())
    }

    pub(crate) async fn wait_for_downloads_to_stop(&self) -> anyhow::Result<()> {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let active = self.download_task.lock().map_err(|_| anyhow::anyhow!("download state lock poisoned"))?.is_some();
                if !active { return Ok(()); }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }).await.map_err(|_| anyhow::anyhow!("downloads did not stop"))?
    }

    pub async fn delete_model(&self, app: &AppHandle, model_id: &str) -> anyhow::Result<()> {
        log::info!("local-stt: delete requested id={model_id}");
        let manifest = manifest_by_id(model_id)
            .ok_or_else(|| anyhow::anyhow!("unknown local model: {model_id}"))?;
        if manifest.engine_type == super::model::LocalSttEngineType::AppleSpeech {
            anyhow::bail!("Apple Speech language assets are managed by macOS, not Verenu");
        }
        let root = self.prepare_models_dir()?;
        self.cancel_download(Some(model_id))?;
        let completion = self.download_task.lock().ok().and_then(|guard| {
            guard
                .as_ref()
                .filter(|task| task.model_id == model_id)
                .map(|task| Arc::clone(&task.completion))
        });
        if let Some(completion) = completion {
            loop {
                let notified = completion.notified();
                let still_active = self
                    .download_task
                    .lock()
                    .ok()
                    .and_then(|guard| guard.as_ref().map(|task| task.model_id == model_id))
                    .unwrap_or(false);
                if !still_active {
                    break;
                }
                notified.await;
            }
        }
        let _gate = self.preload_gate.write().await;
        if self
            .current_model_id
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
            .as_deref()
            == Some(model_id)
            || manifest.engine_type == super::model::LocalSttEngineType::CtcBooster
        {
            self.unload(app);
        }

        let final_path = manifest.final_path(&root);
        if final_path.exists() {
            if final_path.is_dir() {
                remove_with_retry(|| std::fs::remove_dir_all(&final_path))?;
            } else {
                remove_with_retry(|| std::fs::remove_file(&final_path))?;
            }
        }
        let _ = remove_with_retry(|| std::fs::remove_file(manifest.partial_download_path(&root)));
        let _ = remove_with_retry(|| std::fs::remove_dir_all(manifest.extracting_path(&root)));
        log::info!("local-stt: delete complete id={model_id}");
        let _ = app.emit(
            "local-stt-model-deleted",
            LocalSttModelEventPayload {
                model_id: model_id.to_string(),
                error: None,
            },
        );
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn transcribe_blocking(
        &self,
        app: &AppHandle,
        model_id: &str,
        samples: &[f32],
        sample_rate: u32,
        language: &str,
        vocabulary: &super::vocabulary::Vocabulary,
        force_text: bool,
        cancellation: &std::sync::atomic::AtomicBool,
        on_ready: impl FnOnce(),
    ) -> anyhow::Result<String> {
        let _use_guard = self.preload_gate.blocking_read();
        self.ensure_loaded(app, model_id)?;
        on_ready();
        self.touch_activity();
        let mut guard = self
            .engine
            .lock()
            .map_err(|_| anyhow::anyhow!("local engine lock poisoned"))?;
        let engine = guard
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("local model is not loaded"))?;
        let result = if force_text {
            engine.transcribe_forced(samples, sample_rate, cancellation)
        } else {
            engine.transcribe(samples, sample_rate, language, vocabulary, cancellation)
        };
        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        if result.is_err() && matches!(engine, super::engine::LoadedLocalSttEngine::FluidAudio(_)) {
            *guard = None;
            *self
                .current_model_id
                .lock()
                .map_err(|_| anyhow::anyhow!("local model lock poisoned"))? = None;
        }
        self.touch_activity();
        result
    }

    pub(crate) fn take_if_idle(&self, app: &AppHandle) -> anyhow::Result<Option<LoadedLocalSttEngine>> {
        if self.recording_active.load(Ordering::Relaxed) {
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
        if should_unload_if_idle(idle_for, idle_limit) {
            log::info!(
                "local-stt: unloading idle model policy={} idle_for_ms={}",
                cfg.local_model_memory_policy,
                idle_for.as_millis()
            );
            let engine = self.engine.lock().map_err(|_| anyhow::anyhow!("local engine lock poisoned"))?.take();
            if let Ok(mut id) = self.current_model_id.lock() {
                *id = None;
            }
            let _ = app.emit("local-stt-model-state", serde_json::json!({ "status": "unloaded" }));
            return Ok(engine);
        }
        Ok(None)
    }

    pub fn unload(&self, app: &AppHandle) {
        if let Ok(mut guard) = self.engine.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = self.current_model_id.lock() {
            let had_model = guard.is_some();
            let unloaded_id = guard.clone();
            *guard = None;
            if had_model {
                log::info!("local-stt: model unloaded id={unloaded_id:?}");
                let _ = app.emit(
                    "local-stt-model-state",
                    serde_json::json!({ "status": "unloaded" }),
                );
            }
        }
    }

    pub fn unload_for_resource_pressure(&self, app: &AppHandle) {
        if self.recording_active.load(Ordering::Relaxed) {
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

    pub(crate) fn preload_if_idle(&self, app: &AppHandle, model_id: &str, still_recording: impl FnOnce() -> bool) -> anyhow::Result<bool> {
        self.try_preload_with(still_recording, || self.ensure_loaded(app, model_id))
    }

    fn try_preload_with(&self, still_recording: impl FnOnce() -> bool, load: impl FnOnce() -> anyhow::Result<()>) -> anyhow::Result<bool> {
        let Ok(_guard) = self.preload_gate.try_write() else {
            return Ok(false);
        };
        if still_recording() {
            load()?;
        }
        Ok(true)
    }

    fn ensure_loaded(&self, app: &AppHandle, model_id: &str) -> anyhow::Result<()> {
        if self.is_model_loaded(model_id)? {
            return Ok(());
        }

        let mut loading = self
            .is_loading
            .lock()
            .map_err(|_| anyhow::anyhow!("local loading lock poisoned"))?;
        while *loading {
            loading = self
                .loading_condvar
                .wait(loading)
                .map_err(|_| anyhow::anyhow!("local loading wait poisoned"))?;
        }
        if self.is_model_loaded(model_id)? {
            return Ok(());
        }
        *loading = true;
        drop(loading);

        let _slot_guard = LoadSlotGuard {
            is_loading: self.is_loading.clone(),
            loading_condvar: self.loading_condvar.clone(),
        };
        self.load_model_inner(app, model_id)
    }

    fn is_model_loaded(&self, model_id: &str) -> anyhow::Result<bool> {
        let engine = self
            .engine
            .lock()
            .map_err(|_| anyhow::anyhow!("local engine lock poisoned"))?;
        let current_model_id = self
            .current_model_id
            .lock()
            .map_err(|_| anyhow::anyhow!("local model id lock poisoned"))?;
        Ok(engine.is_some() && current_model_id.as_deref() == Some(model_id))
    }

    fn load_model_inner(&self, app: &AppHandle, model_id: &str) -> anyhow::Result<()> {
        let manifest = manifest_by_id(model_id)
            .ok_or_else(|| anyhow::anyhow!("unknown local model: {model_id}"))?;
        let root = self.prepare_models_dir()?;
        if !manifest.is_downloaded(&root) {
            log::warn!("local-stt: load requested but model not downloaded id={model_id}");
            anyhow::bail!(super::MODEL_NOT_DOWNLOADED)
        }
        log::info!(
            "local-stt: loading model id={model_id} engine={:?}",
            manifest.engine_type
        );
        let started_at = Instant::now();
        let _ = app.emit(
            "local-stt-model-state",
            serde_json::json!({ "status": "loading_started", "model_id": model_id }),
        );
        let engine = load_engine(&manifest, &manifest.final_path(&root));
        match engine {
            Ok(engine) => {
                if let Ok(mut guard) = self.engine.lock() {
                    *guard = Some(engine);
                }
                if let Ok(mut guard) = self.current_model_id.lock() {
                    *guard = Some(model_id.to_string());
                }
                self.touch_activity();
                log::info!(
                    "local-stt: model loaded id={model_id} elapsed_ms={}",
                    started_at.elapsed().as_millis()
                );
                let _ = app.emit(
                    "local-stt-model-state",
                    serde_json::json!({ "status": "loading_completed", "model_id": model_id }),
                );
                Ok(())
            }
            Err(err) => {
                log::error!(
                    "local-stt: model load failed id={model_id} elapsed_ms={} error={err:?}",
                    started_at.elapsed().as_millis()
                );
                crate::analytics::local_model_failed(app, &err);
                let _ = app.emit(
                    "local-stt-model-state",
                    serde_json::json!({
                        "status": "loading_failed",
                        "model_id": model_id,
                        "error": err.to_string()
                    }),
                );
                Err(err)
            }
        }
    }
}

fn remove_with_retry(mut remove: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    let mut last_err = None;
    for attempt in 0..10 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(100));
        }
        match remove() {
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
        .map(|value| value.as_millis() as u64)
        .unwrap_or(0)
}

fn should_unload_if_idle(idle_for: Duration, idle_limit: Duration) -> bool {
    idle_for >= idle_limit
}

#[cfg(test)]
mod tests {
    use super::{should_unload_if_idle, LocalTranscriptionManager};
    use std::time::Duration;

    #[test]
    fn preload_waits_for_inference_and_rechecks_recording_before_loading() {
        use std::cell::Cell;
        let manager = LocalTranscriptionManager::new();
        let inference = manager.preload_gate.try_read().unwrap();
        let loaded = Cell::new(false);
        assert!(!manager.try_preload_with(|| true, || { loaded.set(true); Ok(()) }).unwrap());
        drop(inference);
        assert!(manager.try_preload_with(|| false, || { loaded.set(true); Ok(()) }).unwrap());
        assert!(!loaded.get());
        assert!(manager.try_preload_with(|| true, || { loaded.set(true); Ok(()) }).unwrap());
        assert!(loaded.get());
    }

    #[test]
    fn local_transcription_is_single_flight_until_worker_releases_it() {
        let manager = LocalTranscriptionManager::new();
        let permit = manager.transcription_permit().expect("first permit");
        assert!(manager.transcription_permit().is_none());
        drop(permit);
        assert!(manager.transcription_permit().is_some());
    }

    #[test]
    fn idle_unload_waits_until_policy_threshold() {
        assert!(!should_unload_if_idle(
            Duration::from_secs(299),
            Duration::from_secs(300)
        ));
        assert!(should_unload_if_idle(
            Duration::from_secs(300),
            Duration::from_secs(300)
        ));
    }
}
