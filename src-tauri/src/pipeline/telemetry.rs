use crate::analytics::{Analytics, FailureCategory, Stage, StageResult};
use crate::app_dictation::{AppSession, CancelReason, Failure as AppFailure};
use super::steps::StepFeed;
use crate::system::dictation_records::{self, DictationRecord, Failure, ProviderProblem, StageTiming};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

pub(super) struct PipelineTelemetry {
    analytics: Option<Analytics>,
    run_id: Option<String>,
    stage: Mutex<(Stage, Instant)>,
    /// Cleanup often has nothing to do, so it counts as skipped until it starts.
    cleanup_result: Mutex<StageResult>,
    finished: AtomicBool,
    started: Instant,
    log_stages: Mutex<Vec<serde_json::Value>>,
    log_failures: Mutex<Vec<serde_json::Value>>,
    usage: crate::api::usage::Collector,
    archive: Option<crate::data::archive::Draft>,
    /// The app waiting for this dictation. Every way a run can end passes through here,
    /// so the app always gets an outcome.
    app: Option<AppSession>,
    transcription_error: AtomicBool,
    record: Mutex<DictationRecord>,
    /// The pill's hover card, for dictations that show a pill.
    steps: Option<StepFeed>,
}

impl PipelineTelemetry {
    pub(super) fn new(analytics: Option<Analytics>, run_id: Option<String>) -> Self {
        Self {
            analytics,
            run_id,
            stage: Mutex::new((Stage::Capture, Instant::now())),
            cleanup_result: Mutex::new(StageResult::Skipped),
            finished: AtomicBool::new(false),
            started: Instant::now(),
            log_stages: Mutex::new(Vec::new()),
            log_failures: Mutex::new(Vec::new()),
            usage: Default::default(),
            archive: None,
            app: None,
            transcription_error: AtomicBool::new(false),
            record: Mutex::new(DictationRecord {
                started_at_ms: chrono::Utc::now().timestamp_millis().max(0) as u64,
                ..Default::default()
            }),
            steps: None,
        }
    }

    pub(super) fn with_steps(mut self, app: &tauri::AppHandle) -> Self {
        self.steps = Some(StepFeed::start(app));
        self
    }

    pub(super) fn steps(&self, report: impl FnOnce(&StepFeed)) {
        if let Some(steps) = &self.steps {
            report(steps);
        }
    }

    /// A provider is about to be asked.
    pub(super) fn attempt(&self, stage: Stage, provider: &str) {
        self.steps(|steps| steps.attempt(stage, provider));
    }

    /// A provider answered, which does not have to end the stage.
    pub(super) fn answered(&self, stage: Stage, provider: &str) {
        self.steps(|steps| steps.answered(stage, provider));
    }

    pub(super) fn for_app(mut self, app: Option<AppSession>) -> Self {
        if let Some(label) = app.as_ref().map(AppSession::label) {
            self.steps(|steps| steps.hand_to(label));
        }
        self.app = app;
        self
    }

    pub(super) fn app(&self) -> Option<&AppSession> {
        self.app.as_ref()
    }

    fn app_failed(&self, failure: AppFailure) {
        if let Some(app) = &self.app {
            app.fail(failure);
        }
    }

    /// Adds to the text-free record that agents can read with `diagnostics.dictations`.
    pub(super) fn record(&self, update: impl FnOnce(&mut DictationRecord)) {
        if let Ok(mut record) = self.record.lock() {
            update(&mut record);
        }
    }

    fn record_end(&self, outcome: &'static str, failure: Option<(Stage, FailureCategory)>) {
        self.record(|record| {
            record.outcome = outcome;
            record.failure = failure.map(|(stage, category)| Failure { stage: stage.as_str(), category: category.as_str() });
        });
    }

    fn record_provider(&self, stage: Stage, provider: &str, model: &str, category: FailureCategory, called: bool) {
        self.record(|record| record.provider_problems.push(ProviderProblem {
            stage: stage.as_str(),
            provider: dictation_records::id(provider),
            model: dictation_records::id(model),
            category: category.as_str(),
            called,
        }));
    }

    pub(super) fn with_archive(mut self, archive: Option<crate::data::archive::Draft>) -> Self {
        self.archive = archive;
        self
    }

    /// Adds to the opt-in dictation archive. The closure only runs while it is on.
    pub(super) fn archive(&self, record: impl FnOnce(&crate::data::archive::Draft)) {
        if let Some(draft) = &self.archive {
            record(draft);
        }
    }

    pub(super) fn cleanup_calls(&self) -> Option<crate::api::cleanup_capture::Calls> {
        self.archive.as_ref().map(|draft| draft.calls.clone())
    }

    fn archive_error(&self, stage: &str, provider: Option<(&str, &str)>, category: FailureCategory, message: Option<String>) {
        self.archive(|draft| draft.error(serde_json::json!({
            "stage": stage,
            "provider": provider.map(|(provider, _)| provider),
            "model": provider.map(|(_, model)| model),
            "category": category.as_str(),
            "message": message,
        })));
    }

    fn archive_outcome(&self, outcome: &str) {
        self.archive(|draft| draft.set("outcome", serde_json::json!(outcome)));
    }

    fn with_run(&self, f: impl FnOnce(&Analytics, &str)) {
        if let (Some(analytics), Some(run_id)) = (&self.analytics, &self.run_id) {
            if analytics.run_is_open(run_id) {
                f(analytics, run_id);
            }
        }
    }

    pub(super) fn start_stage(&self, stage: Stage) {
        if let Ok(mut current) = self.stage.lock() {
            *current = (stage, Instant::now());
        }
        self.steps(|steps| steps.started(stage));
        self.with_run(|analytics, id| analytics.pipeline_stage_started(id, stage));
    }

    pub(super) fn complete_stage(&self, provider_model: Option<&str>) {
        self.complete_stage_with_duration(provider_model, None);
    }

    pub(super) fn complete_stage_with_duration(&self, provider_model: Option<&str>, duration: Option<std::time::Duration>) {
        if let Ok(current) = self.stage.lock() {
            let elapsed = duration.unwrap_or_else(|| current.1.elapsed());
            self.steps(|steps| steps.completed(current.0, provider_model, duration));
            if let Ok(mut stages) = self.log_stages.lock() {
                let name = if matches!(current.0, Stage::Insertion) { "injection" } else { current.0.as_str() };
                stages.push(serde_json::json!({"stage": name, "duration_ms": elapsed.as_millis().min(u64::MAX as u128) as u64, "status": "ok"}));
            }
            self.record(|record| record.stages.push(StageTiming {
                stage: current.0.as_str(),
                duration_ms: elapsed.as_millis().min(u64::MAX as u128) as u64,
                model: provider_model.filter(|model| !model.is_empty()).map(dictation_records::id),
            }));
            let result = match current.0 {
                Stage::Cleanup => self.cleanup_result.lock().map_or(StageResult::Completed, |result| *result),
                _ => StageResult::Completed,
            };
            self.with_run(|analytics, id| {
                analytics.pipeline_stage_finished(
                    id,
                    current.0,
                    result,
                    elapsed.as_millis(),
                    provider_model,
                );
            });
        }
    }

    /// Everything between the end of the recording and the first step, such as closing the microphone.
    pub(super) fn capture_closed(&self) {
        let duration_ms = self.started.elapsed().as_millis().min(u64::MAX as u128) as u64;
        let stage = Stage::Capture.as_str();
        if let Ok(mut stages) = self.log_stages.lock() {
            stages.push(serde_json::json!({"stage": stage, "duration_ms": duration_ms, "status": "ok"}));
        }
        self.record(|record| record.stages.push(StageTiming { stage, duration_ms, model: None }));
    }

    pub(super) fn recording_finished(&self, duration_ms: u64) {
        self.record(|record| record.audio_ms = Some(duration_ms));
        self.steps(|steps| steps.recorded(duration_ms));
        self.with_run(|analytics, id| analytics.recording_finished(id, duration_ms));
    }

    pub(super) fn context(&self, matched: bool, manual: bool) {
        self.with_run(|analytics, id| {
            analytics.context_outcome(id, matched, if manual { "manual" } else { "automatic" });
        });
    }

    pub(super) fn feature(&self, feature: &'static str) {
        self.with_run(|analytics, id| analytics.feature_used(id, feature));
    }

    pub(super) fn fallback(&self, kind: &'static str) {
        if let Ok(mut failures) = self.log_failures.lock() {
            failures.push(serde_json::json!({"stage": kind, "message": "A fallback was used."}));
        }
        self.record(|record| record.fallbacks.push(kind));
        self.with_run(|analytics, id| analytics.fallback_used(id, kind));
    }

    pub(super) fn cleanup_ran(&self) {
        self.set_cleanup_result(StageResult::Completed);
    }

    pub(super) fn cleanup_cached(&self) {
        self.set_cleanup_result(StageResult::Cached);
        self.steps(|steps| steps.reused(Stage::Cleanup));
    }

    fn set_cleanup_result(&self, result: StageResult) {
        if let Ok(mut current) = self.cleanup_result.lock() {
            *current = result;
        }
    }

    fn note_transcription_error(&self, stage: Stage) {
        if matches!(stage, Stage::Transcription) {
            self.transcription_error.store(true, Ordering::Release);
        }
    }

    /// Records why a provider that was called gave no result.
    pub(super) fn provider_failed(&self, stage: Stage, provider: &str, model: &str, error: &anyhow::Error) {
        self.note_transcription_error(stage);
        let category = FailureCategory::from_provider_error(provider, error);
        self.archive_error(stage.as_str(), Some((provider, model)), category, Some(crate::system::logger::redact_message(&crate::api::error_with_provider_body(error))));
        self.steps(|steps| steps.failed(stage, provider, category));
        self.record_provider(stage, provider, model, category, true);
        self.with_run(|analytics, id| analytics.provider_failed(id, stage, provider, model, category, true));
    }

    /// Records a called provider whose answer could not be used.
    pub(super) fn provider_unusable(&self, stage: Stage, provider: &str, model: &str, category: FailureCategory) {
        self.archive_error(stage.as_str(), Some((provider, model)), category, None);
        self.steps(|steps| steps.failed(stage, provider, category));
        self.record_provider(stage, provider, model, category, true);
        self.with_run(|analytics, id| analytics.provider_failed(id, stage, provider, model, category, true));
    }

    /// Records a provider that was passed over without being called.
    pub(super) fn provider_skipped(&self, stage: Stage, provider: &str, model: &str, category: FailureCategory) {
        self.note_transcription_error(stage);
        self.archive_error(stage.as_str(), Some((provider, model)), category, Some("Skipped without being called.".into()));
        self.steps(|steps| steps.skipped(stage, provider, category));
        self.record_provider(stage, provider, model, category, false);
        self.with_run(|analytics, id| analytics.provider_failed(id, stage, provider, model, category, false));
    }

    pub(super) fn words(&self, words: usize) {
        self.record(|record| record.words = Some(words as i64));
        self.with_run(|analytics, id| analytics.words_recognized(id, words as i64));
    }

    pub(super) fn cleanup_unavailable(&self) {
        self.set_cleanup_result(StageResult::Failed);
        self.with_run(|analytics, id| analytics.cleanup_unavailable(id));
        if let Ok(mut failures) = self.log_failures.lock() {
            failures.push(serde_json::json!({"stage": "cleanup", "message": "Cleanup was unavailable. Your transcript was preserved."}));
        }
    }

    pub(super) fn retry(&self, attempt: u8, reason: &'static str) {
        if reason == "output_rejected" {
            self.steps(|steps| steps.turned_down(Stage::Cleanup, reason));
        }
        self.record(|record| record.retries.push(reason));
        self.with_run(|analytics, id| analytics.retry_attempted(id, attempt, reason));
    }

    pub(super) fn input_health(&self, outcome: &'static str) {
        self.with_run(|analytics, _| analytics.input_health(outcome));
    }

    pub(super) fn insertion_attempted(&self) {
        self.start_stage(Stage::Insertion);
        self.with_run(|analytics, id| analytics.insertion_attempted(id));
    }

    pub(super) fn delivered(&self, method: &'static str, words: i64) {
        if self.finished.swap(true, Ordering::AcqRel) {
            return;
        }
        self.complete_stage(None);
        self.archive_outcome("delivered");
        self.record_end("delivered", None);
        self.record(|record| {
            record.delivery = Some(method);
            record.words = Some(words);
        });
        self.with_run(|analytics, id| {
            if method == "clipboard_fallback" {
                analytics.fallback_used(id, "clipboard");
            }
            analytics.dictation_inserted(id, method, words);
            analytics.delivery_outcome(id, "success_clean");
        });
    }

    /// Leaves the run open for the Android service, which reports the insertion.
    #[cfg(target_os = "android")]
    pub(super) fn handed_off(&self, words: i64) {
        if self.finished.swap(true, Ordering::AcqRel) {
            return;
        }
        self.complete_stage(None);
        self.archive_outcome("delivered");
        self.record_end("delivered", None);
        self.record(|record| {
            record.delivery = Some("android_handoff");
            record.words = Some(words);
        });
        self.with_run(|analytics, id| {
            crate::android::bridge::track_insertion_run(analytics, id.to_owned(), words);
        });
    }

    /// Ends the run with the provider error that stopped transcription. If every
    /// provider answered but heard nothing, that is an expected rejection.
    pub(super) fn transcription_failed(&self) {
        // Analytics can be off, so the app's reason does not come from there.
        if self.transcription_error.load(Ordering::Acquire) {
            self.app_failed(AppFailure::TranscriptionFailed);
        }
        let mut category = None;
        self.with_run(|analytics, id| category = analytics.stage_failure(id, Stage::Transcription));
        let recorded = self.record.lock().ok().and_then(|record| {
            record.provider_problems.iter().rfind(|problem| problem.stage == Stage::Transcription.as_str()).map(|problem| problem.category)
        });
        match category {
            None | Some(FailureCategory::EmptyResponse) => self.discarded(FailureCategory::EmptyResponse),
            Some(category) => self.failed(category),
        }
        // Without analytics there is no run to ask, and a provider failure would read as silence.
        if let (None, Some(recorded)) = (category, recorded) {
            if recorded != FailureCategory::EmptyResponse.as_str() {
                self.record(|record| {
                    record.outcome = "failed";
                    record.failure = Some(Failure { stage: Stage::Transcription.as_str(), category: recorded });
                });
            }
        }
    }

    pub(super) fn failed_at(&self, stage: Stage, category: FailureCategory) {
        if let Ok(mut current) = self.stage.lock() {
            *current = (stage, Instant::now());
        }
        self.failed(category);
    }

    /// Ends the run because the recording held nothing to insert.
    pub(super) fn discarded(&self, category: FailureCategory) {
        self.app_failed(category.into());
        if self.finished.swap(true, Ordering::AcqRel) {
            return;
        }
        self.archive_outcome("discarded");
        self.record_end("discarded", Some((self.stage.lock().map(|stage| stage.0).unwrap_or(Stage::Unknown), category)));
        self.archive_error("gate", None, category, None);
        self.with_run(|analytics, id| analytics.recording_discarded(id, category));
    }

    /// Ends the run because stopping the microphone gave no recording.
    pub(super) fn capture_ended(&self, category: FailureCategory) {
        if category == FailureCategory::AudioTooShort {
            self.discarded(category);
        } else {
            self.failed_at(Stage::Capture, category);
        }
    }

    pub(super) fn failed(&self, category: FailureCategory) {
        self.app_failed(category.into());
        if self.finished.swap(true, Ordering::AcqRel) {
            return;
        }
        let stage = self.stage.lock().map(|v| v.0).unwrap_or(Stage::Unknown);
        self.archive_outcome("failed");
        self.record_end("failed", Some((stage, category)));
        self.archive_error(stage.as_str(), None, category, None);
        if matches!(stage, Stage::Insertion) {
            if let Ok(mut failures) = self.log_failures.lock() {
                failures.push(serde_json::json!({"stage": "injection", "message": "Verenu could not insert the text."}));
            }
        }
        self.with_run(|analytics, id| {
            analytics.pipeline_failed(id, stage, category);
            analytics.delivery_outcome(id, "failure_terminal");
        });
    }

    pub(super) fn cancelled(&self) {
        if let Some(app) = &self.app {
            app.cancel(CancelReason::ByUser);
        }
        if self.finished.swap(true, Ordering::AcqRel) {
            return;
        }
        self.archive_outcome("cancelled");
        self.record_end("cancelled", None);
        self.with_run(|analytics, id| {
            analytics.dictation_cancelled(id, false);
        });
    }

    pub(super) fn history_log(&self, entry_id: i64, audio_ms: u64, calls: &[crate::data::db::ApiCall]) -> serde_json::Value {
        let mut stages = self.log_stages.lock().map(|v| v.clone()).unwrap_or_default();
        let failures = self.log_failures.lock().map(|v| v.clone()).unwrap_or_default();
        if failures.iter().any(|failure| failure["message"] == "Cleanup was unavailable. Your transcript was preserved.") {
            if let Some(stage) = stages.iter_mut().find(|stage| stage["stage"] == "cleanup") {
                stage["status"] = serde_json::json!("failed");
            }
        }
        for call in calls {
            if let Some(stage) = stages.iter_mut().find(|s| s["stage"] == call.task && s.get("model").is_none()) {
                stage["provider"] = serde_json::json!(call.provider);
                stage["model"] = serde_json::json!(call.model);
            } else {
                stages.push(serde_json::json!({"stage": call.task, "provider": call.provider, "model": call.model}));
            }
        }
        if let Ok(usage) = self.usage.lock() {
            let mut totals: Vec<crate::api::usage::Usage> = Vec::new();
            for item in usage.iter() {
                if let Some(total) = totals.iter_mut().find(|entry| entry.stage == item.stage && entry.provider == item.provider && entry.model == item.model) {
                    total.input = total.input.zip(item.input).and_then(|(a, b)| a.checked_add(b));
                    total.output = total.output.zip(item.output).and_then(|(a, b)| a.checked_add(b));
                } else {
                    totals.push(item.clone());
                }
            }
            for item in totals {
                let stage = stages.iter_mut().find(|s| s["stage"] == item.stage && s["provider"] == item.provider && s["model"] == item.model && s.get("input_tokens").is_none() && s.get("output_tokens").is_none());
                if let Some(stage) = stage {
                    stage["input_tokens"] = serde_json::json!(item.input);
                    stage["output_tokens"] = serde_json::json!(item.output);
                } else {
                    stages.push(serde_json::json!({"stage": item.stage, "provider": item.provider, "model": item.model, "input_tokens": item.input, "output_tokens": item.output}));
                }
            }
        }
        serde_json::json!({"entry_id": entry_id, "audio_ms": audio_ms, "total_ms": self.started.elapsed().as_millis().min(u64::MAX as u128) as u64, "stages": stages, "failures": failures})
    }

    pub(super) fn usage_collector(&self) -> crate::api::usage::Collector { self.usage.clone() }
}

impl Drop for PipelineTelemetry {
    fn drop(&mut self) {
        self.failed(FailureCategory::Internal);
        let cleanup = self.cleanup_result.lock().map_or(StageResult::Skipped, |result| *result);
        if let Ok(record) = self.record.get_mut() {
            let mut record = std::mem::take(record);
            record.total_ms = self.started.elapsed().as_millis() as u64;
            record.cleanup = Some(cleanup.as_str());
            dictation_records::push(record);
        }
        if let Some(draft) = self.archive.take() {
            let stages = self.log_stages.lock().map(|v| v.clone()).unwrap_or_default();
            draft.set("timings", serde_json::json!({"total_ms": self.started.elapsed().as_millis() as u64, "stages": stages}));
            draft.set("cleanup_result", serde_json::json!(cleanup.as_str()));
            draft.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run() -> (Analytics, PipelineTelemetry) {
        let path = std::env::temp_dir().join(format!("verenu-telemetry-{}", uuid::Uuid::new_v4()));
        let analytics = Analytics::new(false, path);
        let id = analytics.new_run_id();
        analytics.dictation_started(&id, false, false);
        let telemetry = PipelineTelemetry::new(Some(analytics.clone()), Some(id));
        (analytics, telemetry)
    }

    #[test]
    fn an_app_gets_a_reason_for_every_way_a_run_can_end() {
        fn code(end: impl FnOnce(PipelineTelemetry)) -> String {
            let app = AppSession::fixture();
            end(PipelineTelemetry::new(None, None).for_app(Some(app.clone())));
            serde_json::to_value(app.status()).unwrap()["code"].as_str().unwrap_or("none").to_owned()
        }
        assert_eq!(code(|t| t.capture_ended(FailureCategory::AudioTooShort)), "too_short");
        assert_eq!(code(|t| t.capture_ended(FailureCategory::CaptureFailed)), "capture_failed");
        assert_eq!(code(|t| t.discarded(FailureCategory::VadRejected)), "no_speech");
        assert_eq!(code(|t| t.cancelled()), "cancelled_by_user");
        assert_eq!(code(drop), "internal");
        assert_eq!(code(|t| t.transcription_failed()), "no_speech");
        assert_eq!(code(|t| {
            t.provider_failed(Stage::Transcription, "local", "synthetic", &anyhow::anyhow!("synthetic"));
            t.transcription_failed();
        }), "transcription_failed");
    }

    #[test]
    fn history_log_uses_overlapped_vad_duration_and_freezes_at_delivery() {
        let (_, telemetry) = run();
        telemetry.start_stage(Stage::Vad);
        telemetry.complete_stage_with_duration(None, Some(std::time::Duration::from_millis(250)));
        telemetry.insertion_attempted();
        telemetry.delivered("direct_insertion", 1);
        let log_at_delivery = telemetry.history_log(1, 1000, &[]);
        std::thread::sleep(std::time::Duration::from_millis(40));
        assert_eq!(log_at_delivery["stages"][0]["duration_ms"], 250);
        assert!(telemetry.history_log(1, 1000, &[])["total_ms"].as_u64().unwrap() >= log_at_delivery["total_ms"].as_u64().unwrap() + 35);
        assert_eq!(telemetry.history_log(1, 1000, &[])["stages"][1]["duration_ms"], log_at_delivery["stages"][1]["duration_ms"]);
    }

    #[test]
    fn history_log_counts_the_time_it_took_to_close_the_recording() {
        let (_, telemetry) = run();
        std::thread::sleep(std::time::Duration::from_millis(40));
        telemetry.capture_closed();
        telemetry.start_stage(Stage::Vad);
        telemetry.complete_stage(None);
        let log = telemetry.history_log(1, 1000, &[]);
        assert_eq!(log["stages"][0]["stage"], "capture");
        let counted: u64 = log["stages"].as_array().unwrap().iter().filter_map(|stage| stage["duration_ms"].as_u64()).sum();
        assert!(counted >= 40 && log["total_ms"].as_u64().unwrap() - counted < 20, "{log}");
    }

    #[test]
    fn history_log_aggregates_retry_usage_and_records_cleanup_failure() {
        let (_, telemetry) = run();
        {
            let mut usage = telemetry.usage.lock().unwrap();
            for (input, output) in [(10, 2), (20, 4)] {
                usage.push(crate::api::usage::Usage { stage: "cleanup".into(), provider: "test".into(), model: "model".into(), input: Some(input), output: Some(output) });
            }
        }
        telemetry.start_stage(Stage::Cleanup);
        telemetry.complete_stage(None);
        telemetry.cleanup_unavailable();
        let log = telemetry.history_log(1, 1000, &[]);
        assert_eq!(log["stages"][0]["status"], "failed");
        assert_eq!(log["stages"][1]["input_tokens"], 30);
        assert_eq!(log["stages"][1]["output_tokens"], 6);
        assert_eq!(log["failures"].as_array().unwrap().len(), 1);
        assert_eq!(log["failures"][0]["message"], "Cleanup was unavailable. Your transcript was preserved.");
    }

    #[test]
    fn delivered_run_keeps_correlation_and_has_one_final_outcome() {
        let (analytics, telemetry) = run();
        telemetry.recording_finished(4000);
        telemetry.start_stage(Stage::Transcription);
        telemetry.complete_stage(Some("groq/whisper-large-v3/transcription"));
        telemetry.insertion_attempted();
        telemetry.delivered("event_only", 42);
        telemetry.delivered("direct_insertion", 99);
        drop(telemetry);
        let events = analytics.captured_events();
        let run_id = &events[0].1["run_id"];
        for (_, properties) in &events {
            assert_eq!(&properties["run_id"], run_id);
        }
        let outcomes: Vec<_> = events
            .iter()
            .filter(|e| e.0 == "dictation_outcome")
            .collect();
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].1["status"], "success");
        assert_eq!(outcomes[0].1["word_count"], 42);
        assert_eq!(outcomes[0].1["recording_duration_ms"], 4000);
        assert_eq!(outcomes[0].1["transcription_provider"], "groq");
        assert_eq!(
            events
                .iter()
                .filter(|e| e.0 == "dictation_inserted")
                .count(),
            1
        );
    }

    #[test]
    fn early_return_cancel_and_rejection_each_close_the_run() {
        for expected in ["failure", "cancelled", "rejected"] {
            let (analytics, telemetry) = run();
            match expected {
                "cancelled" => telemetry.cancelled(),
                "rejected" => telemetry.discarded(FailureCategory::VadRejected),
                _ => {}
            }
            drop(telemetry);
            let events = analytics.captured_events();
            let outcomes: Vec<_> = events
                .iter()
                .filter(|e| e.0 == "dictation_outcome")
                .collect();
            assert_eq!(outcomes.len(), 1);
            assert_eq!(outcomes[0].1["status"], expected);
            assert!(!events.iter().any(|e| e.0 == "dictation_inserted"));
            assert_eq!(events.iter().any(|e| e.0 == "pipeline_failed"), expected == "failure");
            if expected == "failure" {
                let failure = events.iter().find(|e| e.0 == "pipeline_failed").unwrap();
                assert_eq!(failure.1["stage"], "capture");
            }
        }
    }

    #[test]
    fn external_cancellation_prevents_late_delivery_and_drop_failure() {
        let (analytics, telemetry) = run();
        let id = telemetry.run_id.as_deref().unwrap();
        analytics.dictation_cancelled(id, true);
        analytics.delivery_outcome(id, "cancelled_user");
        telemetry.fallback("cleanup");
        telemetry.retry(2, "timeout");
        telemetry.delivered("direct_insertion", 7);
        drop(telemetry);
        let events = analytics.captured_events();
        assert_eq!(
            events.iter().filter(|e| e.0 == "dictation_outcome").count(),
            1
        );
        assert!(!events.iter().any(|e| matches!(
            e.0,
            "dictation_inserted" | "pipeline_failed" | "fallback_used" | "retry_attempted"
        )));
    }

    #[test]
    fn provider_recovery_keeps_original_run_when_a_new_take_starts() {
        let (analytics, telemetry) = run();
        let original = telemetry.run_id.as_deref().unwrap();
        let next = analytics.new_run_id();
        analytics.dictation_started(&next, false, false);
        telemetry.fallback("transcription");
        telemetry.fallback("cleanup");
        telemetry.retry(2, "timeout");
        telemetry.delivered("direct_insertion", 7);
        let events = analytics.captured_events();
        let recovery: Vec<_> = events
            .iter()
            .filter(|e| matches!(e.0, "fallback_used" | "retry_attempted"))
            .collect();
        assert_eq!(recovery.len(), 3);
        assert!(recovery.iter().all(|e| e.1["run_id"] == original));
        assert!(analytics.run_is_open(&next));
        let outcome = events.iter().find(|e| e.0 == "dictation_outcome").unwrap();
        assert_eq!(outcome.1["run_id"], original);
        assert_eq!(outcome.1["transcription_fallback_used"], true);
        assert_eq!(outcome.1["cleanup_fallback_used"], true);
    }

    #[test]
    fn clipboard_fallback_is_recovered_success_and_failed_copy_is_not_delivery() {
        let (analytics, telemetry) = run();
        telemetry.insertion_attempted();
        telemetry.delivered("clipboard_fallback", 7);
        drop(telemetry);
        let events = analytics.captured_events();
        let outcome = events.iter().find(|e| e.0 == "dictation_outcome").unwrap();
        assert_eq!(outcome.1["outcome"], "success_after_clipboard_fallback");
        assert_eq!(outcome.1["recovered"], true);

        let (analytics, telemetry) = run();
        telemetry.failed(FailureCategory::InsertionFailed);
        telemetry.delivered("clipboard_fallback", 7);
        drop(telemetry);
        assert!(!analytics
            .captured_events()
            .iter()
            .any(|e| e.0 == "dictation_inserted"));
    }
}
