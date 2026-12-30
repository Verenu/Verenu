use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

const DEFAULT_MAX_LOGS: usize = 4_000;
const DEFAULT_MAX_FAILURES: usize = 256;
const DEFAULT_MAX_FAILURE_GROUPS: usize = 128;
const DEFAULT_MAX_TRACES: usize = 64;
const DEFAULT_MAX_SPANS_PER_TRACE: usize = 96;
const DEFAULT_MAX_OPERATIONS: usize = 256;
const DEFAULT_MAX_DURATION_SAMPLES: usize = 128;
const DEFAULT_MAX_RESOURCE_SAMPLES: usize = 240;
const DEFAULT_MAX_CHILD_PROCESSES: usize = 16;
const DEFAULT_MAX_MEASUREMENTS: usize = 16;
const DEFAULT_MAX_FLAGS: usize = 16;

const MAX_LABEL_CHARS: usize = 96;
pub(super) const MAX_MESSAGE_CHARS: usize = 512;
const MAX_CAUSE_CHARS: usize = 512;
const MAX_FINGERPRINT_INPUT_CHARS: usize = 384;
const ROLLING_CALL_WINDOW_MS: u64 = 60_000;

static STORE: OnceLock<Mutex<DiagnosticsStore>> = OnceLock::new();
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticsConfig {
    pub max_logs: usize,
    pub max_failures: usize,
    pub max_failure_groups: usize,
    pub max_traces: usize,
    pub max_spans_per_trace: usize,
    pub max_operations: usize,
    pub max_duration_samples: usize,
    pub max_resource_samples: usize,
    pub max_child_processes: usize,
    pub max_measurements: usize,
    pub max_flags: usize,
}

impl Default for DiagnosticsConfig {
    fn default() -> Self {
        Self {
            max_logs: DEFAULT_MAX_LOGS,
            max_failures: DEFAULT_MAX_FAILURES,
            max_failure_groups: DEFAULT_MAX_FAILURE_GROUPS,
            max_traces: DEFAULT_MAX_TRACES,
            max_spans_per_trace: DEFAULT_MAX_SPANS_PER_TRACE,
            max_operations: DEFAULT_MAX_OPERATIONS,
            max_duration_samples: DEFAULT_MAX_DURATION_SAMPLES,
            max_resource_samples: DEFAULT_MAX_RESOURCE_SAMPLES,
            max_child_processes: DEFAULT_MAX_CHILD_PROCESSES,
            max_measurements: DEFAULT_MAX_MEASUREMENTS,
            max_flags: DEFAULT_MAX_FLAGS,
        }
    }
}

impl DiagnosticsConfig {
    fn bounded(&self) -> Self {
        Self {
            max_logs: self.max_logs.max(1),
            max_failures: self.max_failures.max(1),
            max_failure_groups: self.max_failure_groups.max(1),
            max_traces: self.max_traces.max(1),
            max_spans_per_trace: self.max_spans_per_trace.max(1),
            max_operations: self.max_operations.max(1),
            max_duration_samples: self.max_duration_samples.max(1),
            max_resource_samples: self.max_resource_samples.max(1),
            max_child_processes: self.max_child_processes.max(1),
            max_measurements: self.max_measurements.max(1),
            max_flags: self.max_flags.max(1),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OperationOutcome {
    Running,
    Success,
    Failure,
    Cancelled,
    Skipped,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CacheStatus {
    Hit,
    Miss,
    Bypassed,
    Unknown,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StructuredFields {
    pub operation: Option<String>,
    pub stage: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub trace_id: Option<String>,
    pub session_id: Option<String>,
    pub duration_ms: Option<u64>,
    pub outcome: Option<OperationOutcome>,
    pub retry_number: Option<u32>,
    pub fallback_number: Option<u32>,
    pub cache: Option<CacheStatus>,
    pub error_category: Option<String>,
    pub error_fingerprint: Option<String>,
    pub measurements: BTreeMap<String, f64>,
    pub flags: BTreeMap<String, bool>,
}

/// Source file and line of the log call. Agents see a message only through the format
/// string found there, see `public_log`.
pub type Origin = Option<(&'static str, u32)>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StructuredLogEntry {
    #[serde(skip)]
    pub origin: Origin,
    pub timestamp_ms: u64,
    pub level: LogLevel,
    pub subsystem: String,
    pub operation: Option<String>,
    pub stage: Option<String>,
    pub message: String,
    pub trace_id: Option<String>,
    pub session_id: Option<String>,
    pub duration_ms: Option<u64>,
    pub outcome: Option<OperationOutcome>,
    pub retry_number: Option<u32>,
    pub fallback_number: Option<u32>,
    pub cache: Option<CacheStatus>,
    pub error_category: Option<String>,
    pub error_fingerprint: Option<String>,
    pub measurements: BTreeMap<String, f64>,
    pub flags: BTreeMap<String, bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FailureEventInput {
    #[serde(skip)]
    pub origin: Origin,
    pub subsystem: String,
    pub operation: Option<String>,
    pub stage: Option<String>,
    pub cause: String,
    pub duration_ms: Option<u64>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub trace_id: Option<String>,
    pub session_id: Option<String>,
    pub error_category: Option<String>,
    pub retry_number: Option<u32>,
    pub fallback_number: Option<u32>,
    pub measurements: BTreeMap<String, f64>,
    pub flags: BTreeMap<String, bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FailureEvent {
    #[serde(skip)]
    pub origin: Origin,
    pub id: String,
    pub timestamp_ms: u64,
    pub subsystem: String,
    pub operation: Option<String>,
    pub stage: Option<String>,
    pub cause: String,
    pub duration_ms: Option<u64>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub trace_id: Option<String>,
    pub session_id: Option<String>,
    pub fingerprint: String,
    pub error_category: Option<String>,
    pub retry_number: Option<u32>,
    pub fallback_number: Option<u32>,
    pub measurements: BTreeMap<String, f64>,
    pub flags: BTreeMap<String, bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FailureGroup {
    #[serde(skip)]
    pub origin: Origin,
    pub fingerprint: String,
    pub count: u64,
    pub first_seen_ms: u64,
    pub last_seen_ms: u64,
    pub subsystem: String,
    pub operation: Option<String>,
    pub stage: Option<String>,
    pub error_category: Option<String>,
    pub representative_cause: String,
    pub last_trace_id: Option<String>,
    pub provider: Option<String>,
    pub model: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PipelineTrace {
    pub trace_id: String,
    pub session_id: Option<String>,
    pub root_operation: String,
    pub started_at_ms: u64,
    pub ended_at_ms: Option<u64>,
    pub duration_ms: Option<u64>,
    pub outcome: OperationOutcome,
    pub spans: Vec<Span>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Span {
    pub span_id: String,
    pub trace_id: String,
    pub parent_span_id: Option<String>,
    pub parallel_group: Option<String>,
    pub operation: String,
    pub stage: Option<String>,
    pub started_at_ms: u64,
    pub ended_at_ms: Option<u64>,
    pub duration_ms: Option<u64>,
    pub outcome: OperationOutcome,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub retry_number: Option<u32>,
    pub fallback_number: Option<u32>,
    pub cache: Option<CacheStatus>,
    pub error_category: Option<String>,
    pub error_fingerprint: Option<String>,
    pub measurements: BTreeMap<String, f64>,
    pub flags: BTreeMap<String, bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SpanFinish {
    pub outcome: OperationOutcome,
    pub duration_ms: Option<u64>,
    pub provider: Option<String>,
    pub model: Option<String>,
    pub retry_number: Option<u32>,
    pub fallback_number: Option<u32>,
    pub cache: Option<CacheStatus>,
    pub error_category: Option<String>,
    pub error_fingerprint: Option<String>,
    pub measurements: BTreeMap<String, f64>,
    pub flags: BTreeMap<String, bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OperationMetric {
    pub operation: String,
    pub calls: u64,
    pub success_count: u64,
    pub failure_count: u64,
    pub cancelled_count: u64,
    pub skipped_count: u64,
    pub total_duration_ms: u64,
    pub average_duration_ms: Option<f64>,
    pub recent_duration_ms: Option<u64>,
    pub p95_duration_ms: Option<u64>,
    pub max_duration_ms: Option<u64>,
    pub calls_per_minute: u64,
    pub currently_running: u64,
    pub last_called_at_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ResourceSnapshot {
    pub observed_at_ms: u64,
    pub cpu_percent: Option<f64>,
    pub resident_bytes: Option<u64>,
    pub private_bytes: Option<u64>,
    pub peak_resident_bytes: Option<u64>,
    pub process_count: Option<u32>,
    /// Verenu itself. With `child_processes` it accounts for `resident_bytes`.
    #[serde(default)]
    pub main_process: Option<ChildProcessSnapshot>,
    pub child_processes: Vec<ChildProcessSnapshot>,
    pub read_bytes_total: Option<u64>,
    pub write_bytes_total: Option<u64>,
    pub read_bytes_per_sec: Option<f64>,
    pub write_bytes_per_sec: Option<f64>,
    pub thread_count: Option<u32>,
    pub handle_count: Option<u64>,
    pub gpu_memory_bytes: Option<u64>,
    pub gpu_total_memory_bytes: Option<u64>,
    pub uptime_ms: Option<u64>,
    pub local_stt_state: Option<String>,
    pub local_llm_state: Option<String>,
    pub collector_duration_us: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ChildProcessSnapshot {
    pub label: String,
    pub pid: Option<u32>,
    pub cpu_percent: Option<f64>,
    pub resident_bytes: Option<u64>,
    pub private_bytes: Option<u64>,
    pub read_bytes_total: Option<u64>,
    pub write_bytes_total: Option<u64>,
    pub thread_count: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ResourceSample {
    pub sequence: u64,
    pub observed_at_ms: u64,
    pub snapshot: ResourceSnapshot,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticsHealth {
    pub initialized: bool,
    pub profiler_enabled: bool,
    pub profiler_started_at_ms: Option<u64>,
    pub profiler_elapsed_ms: Option<u64>,
    pub retained_log_count: usize,
    pub retained_failure_count: usize,
    pub retained_trace_count: usize,
    pub retained_operation_count: usize,
    pub retained_resource_sample_count: usize,
    pub active_trace_count: usize,
    pub active_span_count: usize,
    pub total_logs_recorded: u64,
    pub total_failures_recorded: u64,
    pub total_traces_started: u64,
    pub total_traces_completed: u64,
    pub total_operations_recorded: u64,
    pub dropped_logs: u64,
    pub dropped_failures: u64,
    pub dropped_traces: u64,
    pub dropped_spans: u64,
    pub dropped_resource_samples: u64,
    pub collector_samples: u64,
    pub collector_duration_us_total: u64,
    pub collector_duration_us_average: Option<f64>,
    pub last_event_at_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticsSnapshot {
    pub generated_at_ms: u64,
    pub profiler_enabled: bool,
    pub profiling_recording: bool,
    pub current_resource: Option<ResourceSnapshot>,
    pub resource_samples: Vec<ResourceSample>,
    pub latest_failures: Vec<FailureEvent>,
    pub failure_groups: Vec<FailureGroup>,
    pub active_pipelines: Vec<PipelineTrace>,
    pub recent_pipelines: Vec<PipelineTrace>,
    pub logs: Vec<StructuredLogEntry>,
    pub operations: Vec<OperationMetric>,
    pub runtime: DiagnosticsRuntime,
    pub health: DiagnosticsHealth,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DiagnosticsRuntime {
    pub local_stt: Option<serde_json::Value>,
    pub local_llm: Option<serde_json::Value>,
    pub sync: Option<serde_json::Value>,
    pub auto_learn: Option<serde_json::Value>,
    pub cleanup_cache: Option<serde_json::Value>,
    pub audio: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_chrome: Option<serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceHandle {
    pub trace_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpanHandle {
    pub trace_id: String,
    pub span_id: String,
}

#[derive(Debug)]
pub struct OperationHandle {
    operation: String,
    started: Instant,
    tracked: bool,
}

struct SpanState {
    span: Span,
    started: Instant,
}

struct TraceState {
    trace_id: String,
    session_id: Option<String>,
    root_operation: String,
    started_at_ms: u64,
    started: Instant,
    ended_at_ms: Option<u64>,
    duration_ms: Option<u64>,
    outcome: OperationOutcome,
    spans: Vec<SpanState>,
}

struct OperationMetricState {
    metric: OperationMetric,
    durations: VecDeque<u64>,
    call_times: VecDeque<u64>,
}

struct DiagnosticsStore {
    config: DiagnosticsConfig,
    logs: VecDeque<StructuredLogEntry>,
    failures: VecDeque<FailureEvent>,
    failure_groups: Vec<FailureGroup>,
    traces: VecDeque<TraceState>,
    operations: Vec<OperationMetricState>,
    resource_samples: VecDeque<ResourceSample>,
    current_resource: Option<ResourceSnapshot>,
    profiler_enabled: bool,
    profiling_recording: bool,
    profiler_started_at_ms: Option<u64>,
    profiler_started: Option<Instant>,
    peak_resident_bytes: Option<u64>,
    next_resource_sequence: u64,
    total_logs_recorded: u64,
    total_failures_recorded: u64,
    total_traces_started: u64,
    total_traces_completed: u64,
    total_operations_recorded: u64,
    dropped_logs: u64,
    dropped_failures: u64,
    dropped_traces: u64,
    dropped_spans: u64,
    dropped_resource_samples: u64,
    collector_samples: u64,
    collector_duration_us_total: u64,
    last_event_at_ms: Option<u64>,
}

impl DiagnosticsStore {
    fn new(config: DiagnosticsConfig) -> Self {
        Self {
            config: config.bounded(),
            logs: VecDeque::new(),
            failures: VecDeque::new(),
            failure_groups: Vec::new(),
            traces: VecDeque::new(),
            operations: Vec::new(),
            resource_samples: VecDeque::new(),
            current_resource: None,
            profiler_enabled: false,
            profiling_recording: false,
            profiler_started_at_ms: None,
            profiler_started: None,
            peak_resident_bytes: None,
            next_resource_sequence: 0,
            total_logs_recorded: 0,
            total_failures_recorded: 0,
            total_traces_started: 0,
            total_traces_completed: 0,
            total_operations_recorded: 0,
            dropped_logs: 0,
            dropped_failures: 0,
            dropped_traces: 0,
            dropped_spans: 0,
            dropped_resource_samples: 0,
            collector_samples: 0,
            collector_duration_us_total: 0,
            last_event_at_ms: None,
        }
    }

    fn touch(&mut self, at_ms: u64) {
        self.last_event_at_ms = Some(at_ms);
    }
}

fn store() -> &'static Mutex<DiagnosticsStore> {
    STORE.get_or_init(|| Mutex::new(DiagnosticsStore::new(DiagnosticsConfig::default())))
}

fn with_store<T>(f: impl FnOnce(&mut DiagnosticsStore) -> T) -> T {
    let mut guard = store()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    f(&mut guard)
}

/// What the Developer page has shown so far, for a fresh copy of the process.
#[cfg(target_os = "linux")]
#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
pub(crate) struct Kept {
    next_id: u64,
    logs: Vec<StructuredLogEntry>,
    failures: Vec<FailureEvent>,
    failure_groups: Vec<FailureGroup>,
    traces: Vec<PipelineTrace>,
    operations: Vec<(OperationMetric, VecDeque<u64>, VecDeque<u64>)>,
    totals: [u64; 5],
}

/// The log files have the rest.
#[cfg(target_os = "linux")]
const KEPT_LOGS: usize = 500;

#[cfg(target_os = "linux")]
pub(crate) fn kept() -> Kept {
    with_store(|state| Kept {
        next_id: NEXT_ID.load(Ordering::Relaxed),
        logs: state.logs.iter().skip(state.logs.len().saturating_sub(KEPT_LOGS)).cloned().collect(),
        failures: state.failures.iter().cloned().collect(),
        failure_groups: state.failure_groups.clone(),
        traces: state.traces.iter().filter(|trace| trace.ended_at_ms.is_some()).map(public_trace).collect(),
        operations: state.operations.iter().map(|one| (one.metric.clone(), one.durations.clone(), one.call_times.clone())).collect(),
        totals: [state.total_logs_recorded, state.total_failures_recorded, state.total_traces_started, state.total_traces_completed, state.total_operations_recorded],
    })
}

/// Goes before what this copy has recorded already.
#[cfg(target_os = "linux")]
pub(crate) fn restore_kept(kept: Kept) {
    NEXT_ID.fetch_max(kept.next_id, Ordering::Relaxed);
    let started = Instant::now();
    with_store(|state| {
        kept.logs.into_iter().rev().for_each(|entry| state.logs.push_front(entry));
        kept.failures.into_iter().rev().for_each(|event| state.failures.push_front(event));
        state.failure_groups.splice(0..0, kept.failure_groups);
        for trace in kept.traces.into_iter().rev() {
            state.traces.push_front(TraceState {
                trace_id: trace.trace_id,
                session_id: trace.session_id,
                root_operation: trace.root_operation,
                started_at_ms: trace.started_at_ms,
                started,
                ended_at_ms: trace.ended_at_ms,
                duration_ms: trace.duration_ms,
                outcome: trace.outcome,
                spans: trace.spans.into_iter().map(|span| SpanState { span, started }).collect(),
            });
        }
        for (mut metric, durations, call_times) in kept.operations {
            metric.currently_running = 0;
            state.operations.push(OperationMetricState { metric, durations, call_times });
        }
        let [logs, failures, started, completed, operations] = kept.totals;
        state.total_logs_recorded += logs;
        state.total_failures_recorded += failures;
        state.total_traces_started += started;
        state.total_traces_completed += completed;
        state.total_operations_recorded += operations;
    });
}

pub fn init() {
    let _ = store();
}

#[allow(dead_code)]
pub fn init_with_config(config: DiagnosticsConfig) {
    let _ = STORE.get_or_init(|| Mutex::new(DiagnosticsStore::new(config)));
}

pub fn set_profiler_enabled(enabled: bool) {
    with_store(|state| {
        if state.profiler_enabled == enabled {
            if !enabled && !state.profiling_recording {
                state.profiler_started = None;
            }
            return;
        }
        state.profiler_enabled = enabled;
        if enabled {
            start_resource_window(state);
        } else if !state.profiling_recording {
            state.profiler_started = None;
        }
        state.touch(now_ms());
    });
}

#[allow(dead_code)]
pub fn enable_profiler(enabled: bool) {
    set_profiler_enabled(enabled);
}

#[allow(dead_code)]
pub fn profiler_enabled() -> bool {
    with_store(|state| state.profiler_enabled)
}

pub fn set_profiling_recording(enabled: bool) {
    with_store(|state| {
        state.profiling_recording = enabled;
        if enabled {
            start_resource_window(state);
        } else if !state.profiler_enabled {
            state.profiler_started = None;
        }
        state.touch(now_ms());
    });
}

#[allow(dead_code)]
pub fn profiling_recording() -> bool {
    with_store(|state| state.profiling_recording)
}

pub fn should_sample_resources() -> bool {
    with_store(|state| state.profiler_enabled || state.profiling_recording)
}

pub fn record_log(level: &str, subsystem: &str, message: &str, origin: Origin) -> Option<StructuredLogEntry> {
    #[cfg(test)]
    if !LOGS_REACH_STORE.load(std::sync::atomic::Ordering::SeqCst) {
        return None;
    }
    Some(record_log_with_fields(
        parse_log_level(level),
        subsystem,
        message,
        origin,
        StructuredFields::default(),
    ))
}

pub fn record_log_with_fields(
    level: LogLevel,
    subsystem: &str,
    message: &str,
    origin: Origin,
    fields: StructuredFields,
) -> StructuredLogEntry {
    let entry = StructuredLogEntry {
        origin,
        timestamp_ms: now_ms(),
        level,
        subsystem: safe_label(subsystem),
        operation: safe_option_label(fields.operation),
        stage: safe_option_label(fields.stage),
        message: redact_and_limit(message, MAX_MESSAGE_CHARS),
        trace_id: safe_option_id(fields.trace_id),
        session_id: safe_option_id(fields.session_id),
        duration_ms: fields.duration_ms,
        outcome: fields.outcome,
        retry_number: fields.retry_number,
        fallback_number: fields.fallback_number,
        cache: fields.cache,
        error_category: safe_option_label(fields.error_category),
        error_fingerprint: safe_option_id(fields.error_fingerprint),
        measurements: bound_measurements(fields.measurements, DEFAULT_MAX_MEASUREMENTS),
        flags: bound_flags(fields.flags, DEFAULT_MAX_FLAGS),
    };
    record_log_entry(entry)
}

fn parse_log_level(level: &str) -> LogLevel {
    match level.to_ascii_lowercase().as_str() {
        "trace" => LogLevel::Trace,
        "debug" => LogLevel::Debug,
        "warn" | "warning" => LogLevel::Warn,
        "error" => LogLevel::Error,
        _ => LogLevel::Info,
    }
}

pub fn record_log_entry(mut entry: StructuredLogEntry) -> StructuredLogEntry {
    entry.timestamp_ms = if entry.timestamp_ms == 0 {
        now_ms()
    } else {
        entry.timestamp_ms
    };
    entry.subsystem = safe_label(&entry.subsystem);
    entry.operation = safe_option_label(entry.operation);
    entry.stage = safe_option_label(entry.stage);
    entry.message = redact_and_limit(&entry.message, MAX_MESSAGE_CHARS);
    entry.trace_id = safe_option_id(entry.trace_id);
    entry.session_id = safe_option_id(entry.session_id);
    entry.error_category = safe_option_label(entry.error_category);
    entry.error_fingerprint = safe_option_id(entry.error_fingerprint);

    with_store(|state| {
        state.total_logs_recorded = state.total_logs_recorded.saturating_add(1);
        entry.measurements = bound_measurements(
            std::mem::take(&mut entry.measurements),
            state.config.max_measurements,
        );
        entry.flags = bound_flags(std::mem::take(&mut entry.flags), state.config.max_flags);
        if state.logs.len() >= state.config.max_logs {
            let _ = state.logs.pop_front();
            state.dropped_logs = state.dropped_logs.saturating_add(1);
        }
        state.logs.push_back(entry.clone());
        state.touch(entry.timestamp_ms);
    });
    entry
}

pub fn record_failure(input: FailureEventInput) -> FailureEvent {
    let timestamp_ms = now_ms();
    let subsystem = safe_label(&input.subsystem);
    let operation = safe_option_label(input.operation);
    let stage = safe_option_label(input.stage);
    let error_category = safe_option_label(input.error_category);
    let cause = redact_and_limit(&input.cause, MAX_CAUSE_CHARS);
    let fingerprint = failure_fingerprint(
        &subsystem,
        operation.as_deref(),
        stage.as_deref(),
        error_category.as_deref(),
        &cause,
    );
    let event = FailureEvent {
        origin: input.origin,
        id: next_id("failure"),
        timestamp_ms,
        subsystem: subsystem.clone(),
        operation: operation.clone(),
        stage: stage.clone(),
        cause: cause.clone(),
        duration_ms: input.duration_ms,
        provider: safe_option_label(input.provider),
        model: safe_option_label(input.model),
        trace_id: safe_option_id(input.trace_id),
        session_id: safe_option_id(input.session_id),
        fingerprint: fingerprint.clone(),
        error_category: error_category.clone(),
        retry_number: input.retry_number,
        fallback_number: input.fallback_number,
        measurements: input.measurements,
        flags: input.flags,
    };

    let event = with_store(|state| {
        let mut event = event;
        event.measurements = bound_measurements(
            std::mem::take(&mut event.measurements),
            state.config.max_measurements,
        );
        event.flags = bound_flags(std::mem::take(&mut event.flags), state.config.max_flags);
        state.total_failures_recorded = state.total_failures_recorded.saturating_add(1);
        if state.failures.len() >= state.config.max_failures {
            let _ = state.failures.pop_front();
            state.dropped_failures = state.dropped_failures.saturating_add(1);
        }
        state.failures.push_back(event.clone());

        if let Some(group) = state
            .failure_groups
            .iter_mut()
            .find(|group| group.fingerprint == fingerprint)
        {
            group.count = group.count.saturating_add(1);
            group.last_seen_ms = timestamp_ms;
            group.last_trace_id = event.trace_id.clone();
            group.provider = event.provider.clone();
            group.model = event.model.clone();
        } else {
            if state.failure_groups.len() >= state.config.max_failure_groups {
                let oldest = state
                    .failure_groups
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, group)| group.last_seen_ms)
                    .map(|(index, _)| index)
                    .unwrap_or(0);
                state.failure_groups.remove(oldest);
            }
            state.failure_groups.push(FailureGroup {
                origin: event.origin,
                fingerprint,
                count: 1,
                first_seen_ms: timestamp_ms,
                last_seen_ms: timestamp_ms,
                subsystem,
                operation,
                stage,
                error_category,
                representative_cause: cause,
                last_trace_id: event.trace_id.clone(),
                provider: event.provider.clone(),
                model: event.model.clone(),
            });
        }
        state.touch(timestamp_ms);
        event
    });
    super::diagnostic_journal::record(&event);
    event
}

pub type FailureInput = FailureEventInput;

pub fn normalize_failure_cause(cause: &str) -> String {
    let redacted = redact_and_limit(cause, MAX_FINGERPRINT_INPUT_CHARS);
    normalize_failure_text(&redacted)
}

pub fn failure_fingerprint(
    subsystem: &str,
    operation: Option<&str>,
    stage: Option<&str>,
    error_category: Option<&str>,
    cause: &str,
) -> String {
    let identity = format!(
        "{}\u{1f}{}\u{1f}{}\u{1f}{}\u{1f}{}",
        normalize_identity(subsystem),
        normalize_identity(operation.unwrap_or("")),
        normalize_identity(stage.unwrap_or("")),
        normalize_identity(error_category.unwrap_or("")),
        normalize_failure_cause(cause),
    );
    format!("f-{hash:016x}", hash = fnv1a64(identity.as_bytes()))
}

pub fn start_trace(root_operation: &str, session_id: Option<&str>) -> TraceHandle {
    let trace_id = next_id("trace");
    let started = Instant::now();
    let started_at_ms = now_ms();
    with_store(|state| {
        if state.traces.len() >= state.config.max_traces {
            let _ = state.traces.pop_front();
            state.dropped_traces = state.dropped_traces.saturating_add(1);
        }
        state.traces.push_back(TraceState {
            trace_id: trace_id.clone(),
            session_id: session_id.map(sanitize_id),
            root_operation: safe_label(root_operation),
            started_at_ms,
            started,
            ended_at_ms: None,
            duration_ms: None,
            outcome: OperationOutcome::Running,
            spans: Vec::new(),
        });
        state.total_traces_started = state.total_traces_started.saturating_add(1);
        state.touch(started_at_ms);
    });
    TraceHandle { trace_id }
}

pub fn start_span(
    trace_id: &str,
    operation: &str,
    stage: Option<&str>,
    parent_span_id: Option<&str>,
) -> Option<SpanHandle> {
    start_span_inner(trace_id, operation, stage, parent_span_id, None)
}

pub fn start_parallel_span(
    trace_id: &str,
    operation: &str,
    stage: Option<&str>,
    parent_span_id: Option<&str>,
    parallel_group: Option<&str>,
) -> Option<SpanHandle> {
    start_span_inner(trace_id, operation, stage, parent_span_id, parallel_group)
}

fn start_span_inner(
    trace_id: &str,
    operation: &str,
    stage: Option<&str>,
    parent_span_id: Option<&str>,
    parallel_group: Option<&str>,
) -> Option<SpanHandle> {
    let span_id = next_id("span");
    let started = Instant::now();
    let started_at_ms = now_ms();
    with_store(|state| {
        let max_spans_per_trace = state.config.max_spans_per_trace;
        let trace = state
            .traces
            .iter_mut()
            .find(|trace| trace.trace_id == trace_id && trace.ended_at_ms.is_none())?;
        if trace.spans.len() >= max_spans_per_trace {
            state.dropped_spans = state.dropped_spans.saturating_add(1);
            return None;
        }
        trace.spans.push(SpanState {
            span: Span {
                span_id: span_id.clone(),
                trace_id: trace_id.to_owned(),
                parent_span_id: parent_span_id.map(sanitize_id),
                parallel_group: parallel_group.map(safe_label),
                operation: safe_label(operation),
                stage: stage.map(safe_label),
                started_at_ms,
                ended_at_ms: None,
                duration_ms: None,
                outcome: OperationOutcome::Running,
                provider: None,
                model: None,
                retry_number: None,
                fallback_number: None,
                cache: None,
                error_category: None,
                error_fingerprint: None,
                measurements: BTreeMap::new(),
                flags: BTreeMap::new(),
            },
            started,
        });
        state.touch(started_at_ms);
        Some(SpanHandle {
            trace_id: trace_id.to_owned(),
            span_id,
        })
    })
}

pub fn finish_span(handle: &SpanHandle, outcome: OperationOutcome) -> bool {
    finish_span_with(
        handle,
        SpanFinish {
            outcome,
            ..SpanFinish::default()
        },
    )
}

pub fn finish_span_with(handle: &SpanHandle, finish: SpanFinish) -> bool {
    let ended_at_ms = now_ms();
    with_store(|state| {
        let max_measurements = state.config.max_measurements;
        let max_flags = state.config.max_flags;
        let trace = state
            .traces
            .iter_mut()
            .find(|trace| trace.trace_id == handle.trace_id)?;
        let span = trace
            .spans
            .iter_mut()
            .find(|span| span.span.span_id == handle.span_id && span.span.ended_at_ms.is_none())?;
        span.span.ended_at_ms = Some(ended_at_ms);
        span.span.duration_ms = Some(
            finish
                .duration_ms
                .unwrap_or_else(|| elapsed_ms(span.started.elapsed())),
        );
        span.span.outcome = finish.outcome;
        span.span.provider = finish.provider.map(|value| safe_label(&value));
        span.span.model = finish.model.map(|value| safe_label(&value));
        span.span.retry_number = finish.retry_number;
        span.span.fallback_number = finish.fallback_number;
        span.span.cache = finish.cache;
        span.span.error_category = finish.error_category.map(|value| safe_label(&value));
        span.span.error_fingerprint = finish.error_fingerprint.map(|value| sanitize_id(&value));
        span.span.measurements = bound_measurements(finish.measurements, max_measurements);
        span.span.flags = bound_flags(finish.flags, max_flags);
        state.touch(ended_at_ms);
        Some(true)
    })
    .unwrap_or(false)
}

pub fn finish_trace(trace_id: &str, outcome: OperationOutcome) -> bool {
    let ended_at_ms = now_ms();
    with_store(|state| {
        let trace = state
            .traces
            .iter_mut()
            .find(|trace| trace.trace_id == trace_id)?;
        if trace.ended_at_ms.is_some() {
            return Some(false);
        }
        for span in &mut trace.spans {
            if span.span.ended_at_ms.is_none() {
                span.span.ended_at_ms = Some(ended_at_ms);
                span.span.duration_ms = Some(elapsed_ms(span.started.elapsed()));
                span.span.outcome = OperationOutcome::Cancelled;
            }
        }
        trace.ended_at_ms = Some(ended_at_ms);
        trace.duration_ms = Some(elapsed_ms(trace.started.elapsed()));
        trace.outcome = outcome;
        state.total_traces_completed = state.total_traces_completed.saturating_add(1);
        state.touch(ended_at_ms);
        Some(true)
    })
    .unwrap_or(false)
}

pub fn start_operation(operation: &str) -> OperationHandle {
    let operation = safe_label(operation);
    let started = Instant::now();
    let started_at_ms = now_ms();
    let tracked = with_store(|state| {
        let max_duration_samples = state.config.max_duration_samples;
        let tracked = if let Some(metric) = operation_metric_mut(state, &operation, true) {
            metric.metric.calls = metric.metric.calls.saturating_add(1);
            metric.metric.currently_running = metric.metric.currently_running.saturating_add(1);
            metric.metric.last_called_at_ms = Some(started_at_ms);
            metric.call_times.push_back(started_at_ms);
            trim_call_times(metric, started_at_ms, max_duration_samples);
            true
        } else {
            false
        };
        if tracked {
            state.total_operations_recorded = state.total_operations_recorded.saturating_add(1);
            state.touch(started_at_ms);
        }
        tracked
    });
    OperationHandle {
        operation,
        started,
        tracked,
    }
}

pub fn finish_operation(handle: OperationHandle, outcome: OperationOutcome) -> bool {
    if !handle.tracked {
        return false;
    }
    record_operation_duration(
        &handle.operation,
        elapsed_ms(handle.started.elapsed()),
        outcome,
        true,
    )
}

pub fn operation_started(operation: &'static str) -> OperationHandle {
    start_operation(operation)
}

impl OperationHandle {
    pub fn finish(self, success: bool) {
        let _ = finish_operation(
            self,
            if success {
                OperationOutcome::Success
            } else {
                OperationOutcome::Failure
            },
        );
    }
}

#[allow(dead_code)]
pub fn record_operation(operation: &str, duration_ms: u64, outcome: OperationOutcome) -> bool {
    let operation = safe_label(operation);
    with_store(|state| {
        let max_duration_samples = state.config.max_duration_samples;
        let called_at_ms = now_ms();
        let recorded = if let Some(metric) = operation_metric_mut(state, &operation, true) {
            metric.metric.calls = metric.metric.calls.saturating_add(1);
            metric.metric.last_called_at_ms = Some(called_at_ms);
            metric.call_times.push_back(called_at_ms);
            trim_call_times(metric, called_at_ms, max_duration_samples);
            update_operation_metric(metric, duration_ms, outcome, max_duration_samples);
            true
        } else {
            false
        };
        if recorded {
            state.total_operations_recorded = state.total_operations_recorded.saturating_add(1);
            state.touch(called_at_ms);
        }
        recorded
    })
}

fn record_operation_duration(
    operation: &str,
    duration_ms: u64,
    outcome: OperationOutcome,
    was_running: bool,
) -> bool {
    with_store(|state| {
        let max_duration_samples = state.config.max_duration_samples;
        let Some(metric) = operation_metric_mut(state, operation, false) else {
            return false;
        };
        if was_running {
            metric.metric.currently_running = metric.metric.currently_running.saturating_sub(1);
        }
        update_operation_metric(metric, duration_ms, outcome, max_duration_samples);
        state.touch(now_ms());
        true
    })
}

pub fn record_resource_sample(mut resource: ResourceSnapshot) -> bool {
    with_store(|state| {
        if !(state.profiler_enabled || state.profiling_recording) {
            return false;
        }
        resource.cpu_percent = resource
            .cpu_percent
            .filter(|value| value.is_finite() && *value >= 0.0);
        resource.read_bytes_per_sec = resource
            .read_bytes_per_sec
            .filter(|value| value.is_finite() && *value >= 0.0);
        resource.write_bytes_per_sec = resource
            .write_bytes_per_sec
            .filter(|value| value.is_finite() && *value >= 0.0);
        resource.observed_at_ms = if resource.observed_at_ms == 0 {
            now_ms()
        } else {
            resource.observed_at_ms
        };
        if let Some(resident) = resource.resident_bytes {
            state.peak_resident_bytes = Some(
                state
                    .peak_resident_bytes
                    .map_or(resident, |peak| peak.max(resident)),
            );
        }
        resource.peak_resident_bytes = state.peak_resident_bytes;
        resource
            .child_processes
            .truncate(state.config.max_child_processes);
        for child in &mut resource.child_processes {
            child.label = safe_label(&child.label);
            child.cpu_percent = child
                .cpu_percent
                .filter(|value| value.is_finite() && *value >= 0.0);
        }
        if let Some(duration_us) = resource.collector_duration_us {
            state.collector_samples = state.collector_samples.saturating_add(1);
            state.collector_duration_us_total = state
                .collector_duration_us_total
                .saturating_add(duration_us);
        }
        state.next_resource_sequence = state.next_resource_sequence.saturating_add(1);
        let sample = ResourceSample {
            sequence: state.next_resource_sequence,
            observed_at_ms: resource.observed_at_ms,
            snapshot: resource.clone(),
        };
        if state.resource_samples.len() >= state.config.max_resource_samples {
            let _ = state.resource_samples.pop_front();
            state.dropped_resource_samples = state.dropped_resource_samples.saturating_add(1);
        }
        state.current_resource = Some(resource);
        state.resource_samples.push_back(sample);
        state.touch(
            state
                .current_resource
                .as_ref()
                .map_or(now_ms(), |r| r.observed_at_ms),
        );
        true
    })
}

fn start_resource_window(state: &mut DiagnosticsStore) {
    if state.profiler_started.is_some() {
        return;
    }
    let now = Instant::now();
    state.profiler_started = Some(now);
    state.profiler_started_at_ms = Some(now_ms());
    state.peak_resident_bytes = None;
    state.resource_samples.clear();
    state.current_resource = None;
    state.next_resource_sequence = 0;
}

pub fn snapshot() -> DiagnosticsSnapshot {
    with_store(|state| snapshot_locked(state, now_ms()))
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogQuery {
    pub since_ms: Option<u64>,
    pub until_ms: Option<u64>,
    pub subsystem: Option<String>,
    pub level: Option<LogLevel>,
    pub limit: Option<usize>,
}

/// Log entries for agents. Free text stays in the app, see `public_log`.
pub fn query_logs(query: LogQuery) -> Result<serde_json::Value, String> {
    if query.limit.is_some_and(|limit| !(1..=1000).contains(&limit)) {
        return Err("limit must be between 1 and 1000".into());
    }
    if query.since_ms.zip(query.until_ms).is_some_and(|(start, end)| start >= end) {
        return Err("since_ms must be less than until_ms".into());
    }
    Ok(with_store(|state| {
        let matching: Vec<_> = state.logs.iter().filter(|entry| {
            query.since_ms.is_none_or(|start| entry.timestamp_ms >= start)
                && query.until_ms.is_none_or(|end| entry.timestamp_ms < end)
                && query.subsystem.as_ref().is_none_or(|subsystem| entry.subsystem.contains(subsystem))
                && query.level.is_none_or(|level| entry.level == level)
        }).collect();
        let limit = query.limit.unwrap_or(200);
        let omitted = matching.len().saturating_sub(limit);
        serde_json::json!({
            "logs": matching[omitted..].iter().map(|entry| super::public_log::log_entry(entry)).collect::<Vec<_>>(),
            "matching_retained": matching.len(),
            "omitted_by_limit": omitted,
            "retained": state.logs.len(),
            "oldest_retained_ms": state.logs.front().map(|entry| entry.timestamp_ms),
            "newest_retained_ms": state.logs.back().map(|entry| entry.timestamp_ms),
            "evicted_since_reset": state.dropped_logs,
            "parser_warnings_suppressed_this_process": super::logger::suppressed_parser_warnings(),
            "dependency_info_filtered_this_process": super::logger::filtered_dependency_info(),
            "file_records_dropped_this_process": super::log_files::dropped_total(),
            "scope": "current process, since diagnostics reset; timestamps are UTC milliseconds"
        })
    }))
}

pub fn snapshot_for_ui() -> DiagnosticsSnapshot {
    let mut snapshot = snapshot();
    snapshot.logs = snapshot.logs.into_iter().rev().take(800).collect();
    snapshot.logs.reverse();
    snapshot.latest_failures = snapshot
        .latest_failures
        .into_iter()
        .rev()
        .take(64)
        .collect();
    snapshot.latest_failures.reverse();
    snapshot.resource_samples = snapshot
        .resource_samples
        .into_iter()
        .rev()
        .take(120)
        .collect();
    snapshot.resource_samples.reverse();
    snapshot.recent_pipelines = snapshot
        .recent_pipelines
        .into_iter()
        .rev()
        .take(32)
        .collect();
    snapshot.recent_pipelines.reverse();
    snapshot
}

#[allow(dead_code)]
pub fn reset_for_tests() {
    with_store(|state| {
        let config = state.config.clone();
        let profiler_enabled = state.profiler_enabled;
        let profiling_recording = state.profiling_recording;
        let profiler_started_at_ms = state.profiler_started_at_ms;
        let profiler_started = state.profiler_started;
        *state = DiagnosticsStore::new(config);
        state.profiler_enabled = profiler_enabled;
        state.profiling_recording = profiling_recording;
        state.profiler_started_at_ms = profiler_started_at_ms;
        state.profiler_started = profiler_started;
    });
}

#[allow(dead_code)]
pub fn reset() {
    reset_for_tests();
}

fn snapshot_locked(state: &DiagnosticsStore, now: u64) -> DiagnosticsSnapshot {
    let mut active_pipelines = Vec::new();
    let mut recent_pipelines = Vec::new();
    for trace in &state.traces {
        let public_trace = public_trace(trace);
        if trace.ended_at_ms.is_none() {
            active_pipelines.push(public_trace);
        } else {
            recent_pipelines.push(public_trace);
        }
    }
    let operations = state
        .operations
        .iter()
        .map(|metric| public_operation_metric(metric, now))
        .collect();
    let profiler_elapsed_ms = state
        .profiler_started
        .map(|started| elapsed_ms(started.elapsed()));
    DiagnosticsSnapshot {
        generated_at_ms: now,
        profiler_enabled: state.profiler_enabled,
        profiling_recording: state.profiling_recording,
        current_resource: state.current_resource.clone(),
        resource_samples: state.resource_samples.iter().cloned().collect(),
        latest_failures: state.failures.iter().cloned().collect(),
        failure_groups: state.failure_groups.clone(),
        active_pipelines,
        recent_pipelines,
        logs: state.logs.iter().cloned().collect(),
        operations,
        runtime: DiagnosticsRuntime::default(),
        health: DiagnosticsHealth {
            initialized: true,
            profiler_enabled: state.profiler_enabled,
            profiler_started_at_ms: state.profiler_started_at_ms,
            profiler_elapsed_ms,
            retained_log_count: state.logs.len(),
            retained_failure_count: state.failures.len(),
            retained_trace_count: state.traces.len(),
            retained_operation_count: state.operations.len(),
            retained_resource_sample_count: state.resource_samples.len(),
            active_trace_count: state
                .traces
                .iter()
                .filter(|trace| trace.ended_at_ms.is_none())
                .count(),
            active_span_count: state
                .traces
                .iter()
                .flat_map(|trace| trace.spans.iter())
                .filter(|span| span.span.ended_at_ms.is_none())
                .count(),
            total_logs_recorded: state.total_logs_recorded,
            total_failures_recorded: state.total_failures_recorded,
            total_traces_started: state.total_traces_started,
            total_traces_completed: state.total_traces_completed,
            total_operations_recorded: state.total_operations_recorded,
            dropped_logs: state.dropped_logs,
            dropped_failures: state.dropped_failures,
            dropped_traces: state.dropped_traces,
            dropped_spans: state.dropped_spans,
            dropped_resource_samples: state.dropped_resource_samples,
            collector_samples: state.collector_samples,
            collector_duration_us_total: state.collector_duration_us_total,
            collector_duration_us_average: (state.collector_samples > 0)
                .then_some(state.collector_duration_us_total as f64 / state.collector_samples as f64),
            last_event_at_ms: state.last_event_at_ms,
        },
    }
}

fn public_trace(trace: &TraceState) -> PipelineTrace {
    let spans = trace
        .spans
        .iter()
        .map(|state| {
            let mut span = state.span.clone();
            if span.ended_at_ms.is_none() {
                span.duration_ms = Some(elapsed_ms(state.started.elapsed()));
            }
            span
        })
        .collect();
    PipelineTrace {
        trace_id: trace.trace_id.clone(),
        session_id: trace.session_id.clone(),
        root_operation: trace.root_operation.clone(),
        started_at_ms: trace.started_at_ms,
        ended_at_ms: trace.ended_at_ms,
        duration_ms: trace
            .duration_ms
            .or_else(|| Some(elapsed_ms(trace.started.elapsed()))),
        outcome: trace.outcome,
        spans,
    }
}

fn operation_metric_mut<'a>(
    state: &'a mut DiagnosticsStore,
    operation: &str,
    create: bool,
) -> Option<&'a mut OperationMetricState> {
    if let Some(index) = state
        .operations
        .iter()
        .position(|metric| metric.metric.operation == operation)
    {
        return state.operations.get_mut(index);
    }
    if !create || state.operations.len() >= state.config.max_operations {
        return None;
    }
    state.operations.push(OperationMetricState {
        metric: OperationMetric {
            operation: operation.to_owned(),
            calls: 0,
            success_count: 0,
            failure_count: 0,
            cancelled_count: 0,
            skipped_count: 0,
            total_duration_ms: 0,
            average_duration_ms: None,
            recent_duration_ms: None,
            p95_duration_ms: None,
            max_duration_ms: None,
            calls_per_minute: 0,
            currently_running: 0,
            last_called_at_ms: None,
        },
        durations: VecDeque::new(),
        call_times: VecDeque::new(),
    });
    state.operations.last_mut()
}

fn update_operation_metric(
    state: &mut OperationMetricState,
    duration_ms: u64,
    outcome: OperationOutcome,
    max_duration_samples: usize,
) {
    state.metric.total_duration_ms = state.metric.total_duration_ms.saturating_add(duration_ms);
    state.metric.recent_duration_ms = Some(duration_ms);
    state.metric.max_duration_ms = Some(
        state
            .metric
            .max_duration_ms
            .map_or(duration_ms, |max| max.max(duration_ms)),
    );
    state.durations.push_back(duration_ms);
    while state.durations.len() > max_duration_samples {
        let _ = state.durations.pop_front();
    }
    match outcome {
        OperationOutcome::Success => {
            state.metric.success_count = state.metric.success_count.saturating_add(1)
        }
        OperationOutcome::Failure => {
            state.metric.failure_count = state.metric.failure_count.saturating_add(1)
        }
        OperationOutcome::Cancelled => {
            state.metric.cancelled_count = state.metric.cancelled_count.saturating_add(1)
        }
        OperationOutcome::Skipped => {
            state.metric.skipped_count = state.metric.skipped_count.saturating_add(1)
        }
        OperationOutcome::Running | OperationOutcome::Unknown => {}
    }
    state.metric.average_duration_ms = (state.metric.calls > 0)
        .then_some(state.metric.total_duration_ms as f64 / state.metric.calls as f64);
    state.metric.p95_duration_ms = percentile_95(&state.durations);
}

fn public_operation_metric(state: &OperationMetricState, now: u64) -> OperationMetric {
    let mut metric = state.metric.clone();
    metric.calls_per_minute = state
        .call_times
        .iter()
        .skip_while(|at| now.saturating_sub(**at) > ROLLING_CALL_WINDOW_MS)
        .count() as u64;
    metric
}

fn trim_call_times(state: &mut OperationMetricState, now: u64, max_samples: usize) {
    trim_call_times_at(&mut state.call_times, now, max_samples);
}

fn trim_call_times_at(call_times: &mut VecDeque<u64>, now: u64, max_samples: usize) {
    while call_times
        .front()
        .is_some_and(|at| now.saturating_sub(*at) > ROLLING_CALL_WINDOW_MS)
    {
        let _ = call_times.pop_front();
    }
    while call_times.len() > max_samples {
        let _ = call_times.pop_front();
    }
}

fn percentile_95(values: &VecDeque<u64>) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted: Vec<u64> = values.iter().copied().collect();
    let index = ((sorted.len() as f64 * 0.95).ceil() as usize).saturating_sub(1);
    Some(*sorted.select_nth_unstable(index).1)
}

fn bound_measurements(values: BTreeMap<String, f64>, limit: usize) -> BTreeMap<String, f64> {
    values
        .into_iter()
        .filter_map(|(key, value)| {
            if value.is_finite() {
                Some((safe_label(&key), value))
            } else {
                None
            }
        })
        .take(limit)
        .collect()
}

fn bound_flags(values: BTreeMap<String, bool>, limit: usize) -> BTreeMap<String, bool> {
    values
        .into_iter()
        .map(|(key, value)| (safe_label(&key), value))
        .take(limit)
        .collect()
}

fn safe_option_label(value: Option<String>) -> Option<String> {
    value
        .map(|value| safe_label(&value))
        .filter(|value| !value.is_empty())
}

fn safe_option_id(value: Option<String>) -> Option<String> {
    value
        .map(|value| sanitize_id(&value))
        .filter(|value| !value.is_empty())
}

fn safe_label(value: &str) -> String {
    let mut output = String::with_capacity(value.len().min(MAX_LABEL_CHARS));
    for ch in value
        .chars()
        .filter(|ch| !ch.is_control())
        .take(MAX_LABEL_CHARS)
    {
        output.push(ch);
    }
    output.trim().to_owned()
}

fn sanitize_id(value: &str) -> String {
    value
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | ':'))
        .take(MAX_LABEL_CHARS)
        .collect()
}

fn redact_and_limit(value: &str, max_chars: usize) -> String {
    let mut output = value.to_owned();
    for marker in [
        "authorization:",
        "bearer ",
        "api_key=",
        "x-api-key:",
        "x-goog-api-key:",
        "?key=",
        "&key=",
        "raw_full=",
        "input_full=",
        "prompt_full=",
        "output_full=",
        "final_text_full=",
        "app_context_full=",
        "before_full=",
        "after_full=",
        "raw_text=",
        "clean_text=",
        "dictation=",
        "clipboard=",
        "raw=",
        "raw_preview=",
        "final_preview=",
        "\"api_key\":",
        "\"authorization\":",
    ] {
        output = redact_after_marker(&output, marker);
    }
    output = redact_email_and_url_tokens(&output);
    output = output
        .chars()
        .filter(|ch| !ch.is_control() || *ch == '\n' || *ch == '\t')
        .take(max_chars)
        .collect();
    output.trim().to_owned()
}

fn redact_after_marker(input: &str, marker: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let marker_lower = marker.to_ascii_lowercase();
    let mut output = String::with_capacity(input.len());
    let mut cursor = 0usize;
    while let Some(relative) = lower[cursor..].find(&marker_lower) {
        let start = cursor + relative;
        output.push_str(&input[cursor..start + marker.len()]);
        let mut value_start = start + marker.len();
        while value_start < input.len() && input.as_bytes()[value_start].is_ascii_whitespace() {
            output.push(input.as_bytes()[value_start] as char);
            value_start += 1;
        }
        if value_start >= input.len() {
            cursor = value_start;
            break;
        }
        let quoted = input.as_bytes()[value_start] == b'"';
        let content_start = value_start + usize::from(quoted);
        let end = if quoted {
            input[content_start..]
                .find('"')
                .map_or(input.len(), |offset| content_start + offset)
        } else {
            input[value_start..]
                .find(|ch: char| ch.is_whitespace() || matches!(ch, ',' | ';'))
                .map_or(input.len(), |offset| value_start + offset)
        };
        output.push_str("[REDACTED]");
        if quoted && end < input.len() {
            output.push('"');
            cursor = end + 1;
        } else {
            cursor = end;
        }
    }
    output.push_str(&input[cursor..]);
    output
}

fn redact_email_and_url_tokens(input: &str) -> String {
    input
        .split_whitespace()
        .map(|token| {
            let has_email = token.contains('@');
            let has_url = token.contains("://");
            let has_path = token.contains("\\")
                || token.starts_with("/Users/")
                || token.starts_with("/home/")
                || token.starts_with("C:/")
                || token.starts_with("C:\\");
            if has_email {
                "[REDACTED_EMAIL]"
            } else if has_url {
                "[REDACTED_URL]"
            } else if has_path {
                "[REDACTED_PATH]"
            } else {
                token
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn normalize_failure_text(value: &str) -> String {
    let mut normalized = String::new();
    let mut previous_word = String::new();
    for raw_token in value.split_whitespace() {
        let token = raw_token.trim_matches(|ch: char| ch.is_ascii_punctuation());
        if token.is_empty() {
            continue;
        }
        let lower = token.to_ascii_lowercase();
        let normalized_token = if is_uuid(token) || looks_like_timestamp(token) {
            "<volatile>".to_owned()
        } else if looks_like_path(token) {
            "<path>".to_owned()
        } else if let Some((key, _)) = lower.split_once('=') {
            if is_volatile_key(key) {
                format!("{key}=<volatile>")
            } else {
                lower.clone()
            }
        } else if is_volatile_key(&previous_word) && token.chars().all(|ch| ch.is_ascii_digit()) {
            "<volatile>".to_owned()
        } else {
            lower.clone()
        };
        if !normalized.is_empty() {
            normalized.push(' ');
        }
        normalized.push_str(&normalized_token);
        previous_word = lower
            .trim_matches(|ch: char| ch.is_ascii_punctuation())
            .to_owned();
    }
    normalized
        .chars()
        .take(MAX_FINGERPRINT_INPUT_CHARS)
        .collect()
}

fn normalize_identity(value: &str) -> String {
    value
        .to_ascii_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_volatile_key(key: &str) -> bool {
    matches!(
        key.trim_matches(|ch: char| ch.is_ascii_punctuation()),
        "id" | "request"
            | "request_id"
            | "request-id"
            | "trace_id"
            | "trace-id"
            | "span_id"
            | "span-id"
            | "offset"
            | "line"
            | "column"
            | "position"
            | "pid"
            | "file_offset"
            | "file-offset"
    )
}

fn looks_like_path(value: &str) -> bool {
    value.contains('\\')
        || value.starts_with('/')
        || value.starts_with("C:/")
        || value.starts_with("C:\\")
        || value.starts_with("[REDACTED_PATH]")
}

fn looks_like_timestamp(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() >= 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[0..4].iter().all(u8::is_ascii_digit)
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[8..10].iter().all(u8::is_ascii_digit)
}

fn is_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && [8, 13, 18, 23].iter().all(|index| bytes[*index] == b'-')
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| [8, 13, 18, 23].contains(&index) || byte.is_ascii_hexdigit())
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn next_id(prefix: &str) -> String {
    let sequence = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{timestamp:x}-{sequence:x}", timestamp = now_ms())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

fn elapsed_ms(duration: Duration) -> u64 {
    duration.as_millis().min(u128::from(u64::MAX)) as u64
}

/// Tests that read or reset the process-wide store hold this.
#[cfg(test)]
pub(crate) static TEST_LOCK: Mutex<()> = Mutex::new(());

/// The logger is shared by all tests, so its lines stay out of the store
/// unless the test holding `TEST_LOCK` wants them.
#[cfg(test)]
static LOGS_REACH_STORE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(test)]
pub(crate) struct LogsReachStore;

#[cfg(test)]
impl Drop for LogsReachStore {
    fn drop(&mut self) {
        LOGS_REACH_STORE.store(false, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Empties the store and records log lines until the result is dropped. Needs `TEST_LOCK`.
#[cfg(test)]
#[must_use]
pub(crate) fn reset_for_test() -> LogsReachStore {
    with_store(|state| *state = DiagnosticsStore::new(DiagnosticsConfig::default()));
    LOGS_REACH_STORE.store(true, std::sync::atomic::Ordering::SeqCst);
    LogsReachStore
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small_config() -> DiagnosticsConfig {
        DiagnosticsConfig {
            max_logs: 2,
            max_failures: 2,
            max_failure_groups: 2,
            max_traces: 2,
            max_spans_per_trace: 3,
            max_operations: 2,
            max_duration_samples: 3,
            max_resource_samples: 2,
            max_child_processes: 1,
            max_measurements: 1,
            max_flags: 1,
        }
    }

    fn reset() {
        with_store(|state| *state = DiagnosticsStore::new(small_config()));
    }

    #[test]
    fn log_ring_and_fields_are_bounded() {
        let _guard = TEST_LOCK.lock().expect("test lock");
        reset();
        for index in 0..4 {
            let mut fields = StructuredFields::default();
            fields.measurements.insert("one".into(), index as f64);
            fields.measurements.insert("two".into(), 2.0);
            fields.flags.insert("one".into(), true);
            fields.flags.insert("two".into(), false);
            record_log_with_fields(
                LogLevel::Info,
                "pipeline",
                &format!("event {index}"),
                None,
                fields,
            );
        }
        let snapshot = snapshot();
        assert_eq!(snapshot.logs.len(), 2);
        assert_eq!(snapshot.logs[0].message, "event 2");
        assert_eq!(snapshot.logs[0].measurements.len(), 1);
        assert_eq!(snapshot.health.dropped_logs, 2);
    }

    #[test]
    fn agent_log_query_filters_and_reports_coverage() {
        let _guard = TEST_LOCK.lock().expect("test lock");
        init();
        reset();
        for (timestamp, level, subsystem) in [
            (100, LogLevel::Info, "pipeline"),
            (200, LogLevel::Warn, "pipeline"),
            (300, LogLevel::Warn, "audio"),
        ] {
            record_log_with_fields(level, subsystem, "safe event", None, StructuredFields::default());
            with_store(|state| state.logs.back_mut().unwrap().timestamp_ms = timestamp);
        }
        let result = query_logs(LogQuery {
            level: Some(LogLevel::Warn), limit: Some(1), ..Default::default()
        }).unwrap();
        assert_eq!(result["retained"], 2);
        assert_eq!(result["evicted_since_reset"], 1);
        assert_eq!(result["matching_retained"], 2);
        assert_eq!(result["omitted_by_limit"], 1);
        assert_eq!(result["logs"][0]["subsystem"], "audio");
        let filtered = query_logs(LogQuery {
            since_ms: Some(200), until_ms: Some(300), subsystem: Some("pipe".into()),
            ..Default::default()
        }).unwrap();
        assert_eq!(filtered["logs"].as_array().unwrap().len(), 1);
        assert_eq!(filtered["logs"][0]["timestamp_ms"], 200);
        assert!(query_logs(LogQuery { limit: Some(0), ..Default::default() }).is_err());
        assert!(query_logs(LogQuery {
            since_ms: Some(3), until_ms: Some(3), ..Default::default()
        }).is_err());
    }

    #[test]
    fn sensitive_log_text_is_redacted() {
        let _guard = TEST_LOCK.lock().expect("test lock");
        reset();
        let entry = record_log_with_fields(
            LogLevel::Error,
            "provider",
            r#"request_id=abc raw_full="private words" api_key=secret {"api_key":"secret2"} alice@example.com"#,
            None,
            StructuredFields::default(),
        );
        assert!(!entry.message.contains("private words"));
        assert!(!entry.message.contains("secret"));
        assert!(!entry.message.contains("alice@example.com"));
    }

    #[test]
    fn failure_groups_normalize_volatile_values_but_keep_context() {
        let _guard = TEST_LOCK.lock().expect("test lock");
        reset();
        let make = |request_id: &str, subsystem: &str| FailureEventInput {
            subsystem: subsystem.into(),
            operation: Some("request".into()),
            stage: Some("transcription".into()),
            cause: format!("timeout request_id={request_id} offset=12345 at 2026-09-09T10:11:12Z"),
            error_category: Some("timeout".into()),
            ..FailureEventInput::default()
        };
        let first = record_failure(make("one", "provider"));
        let second = record_failure(make("two", "provider"));
        let other = record_failure(make("three", "cleanup"));
        assert_eq!(first.fingerprint, second.fingerprint);
        assert_ne!(first.fingerprint, other.fingerprint);
        let snapshot = snapshot();
        assert_eq!(snapshot.failure_groups.len(), 2);
        assert!(snapshot.failure_groups.iter().any(|group| group.count == 2));
        assert!(normalize_failure_cause(&first.cause).contains("request_id=<volatile>"));
        assert_eq!(
            normalize_failure_cause("request-id: first line: 42"),
            "request-id first line <volatile>"
        );
    }

    #[test]
    fn failure_retention_is_bounded() {
        let _guard = TEST_LOCK.lock().expect("test lock");
        reset();
        for index in 0..4 {
            record_failure(FailureEventInput {
                subsystem: "db".into(),
                cause: format!("failure {index}"),
                ..FailureEventInput::default()
            });
        }
        let snapshot = snapshot();
        assert_eq!(snapshot.latest_failures.len(), 2);
        assert_eq!(snapshot.health.dropped_failures, 2);
    }

    #[test]
    fn trace_and_parallel_span_lifecycle_is_bounded() {
        let _guard = TEST_LOCK.lock().expect("test lock");
        reset();
        let trace = start_trace("dictation", Some("session-1"));
        let capture =
            start_span(&trace.trace_id, "capture", Some("capture"), None).expect("capture span");
        let left = start_parallel_span(
            &trace.trace_id,
            "transcribe",
            Some("transcription"),
            None,
            Some("dual-transcription"),
        )
        .expect("left span");
        let right = start_parallel_span(
            &trace.trace_id,
            "transcribe",
            Some("transcription"),
            None,
            Some("dual-transcription"),
        )
        .expect("right span");
        assert!(finish_span(&capture, OperationOutcome::Success));
        assert!(finish_span(&left, OperationOutcome::Success));
        assert!(finish_span(&right, OperationOutcome::Failure));
        assert!(finish_trace(&trace.trace_id, OperationOutcome::Failure));
        let snapshot = snapshot();
        let trace = &snapshot.recent_pipelines[0];
        assert_eq!(trace.spans.len(), 3);
        assert_eq!(trace.outcome, OperationOutcome::Failure);
        assert!(trace.spans.iter().all(|span| span.ended_at_ms.is_some()));
        assert!(
            trace
                .spans
                .iter()
                .filter_map(|span| span.parallel_group.as_ref())
                .count()
                == 2
        );
    }

    #[test]
    fn operation_metrics_keep_recent_samples_and_p95() {
        let _guard = TEST_LOCK.lock().expect("test lock");
        reset();
        for duration in [10, 20, 30, 40, 100] {
            assert!(record_operation(
                "commands::read",
                duration,
                OperationOutcome::Success
            ));
        }
        let handle = start_operation("commands::read");
        let initial = snapshot();
        assert_eq!(initial.operations[0].calls, 6);
        assert_eq!(initial.operations[0].currently_running, 1);
        assert_eq!(initial.operations[0].p95_duration_ms, Some(100));
        assert!(finish_operation(handle, OperationOutcome::Success));
        let completed_snapshot = snapshot();
        assert_eq!(completed_snapshot.operations[0].currently_running, 0);
        assert_eq!(completed_snapshot.operations[0].success_count, 6);
    }

    #[test]
    fn operation_snapshot_excludes_expired_calls_without_changing_history() {
        let _guard = TEST_LOCK.lock().expect("test lock");
        reset();
        assert!(record_operation(
            "commands::read",
            10,
            OperationOutcome::Success
        ));
        let now = now_ms();
        with_store(|state| {
            state.operations[0].call_times =
                VecDeque::from([now.saturating_sub(ROLLING_CALL_WINDOW_MS + 1), now]);
        });

        let snapshot = with_store(|state| snapshot_locked(state, now));
        let metric = &snapshot.operations[0];
        assert_eq!(metric.calls_per_minute, 1);
        assert_eq!(metric.p95_duration_ms, Some(10));
        with_store(|state| assert_eq!(state.operations[0].call_times.len(), 2));
    }

    #[test]
    fn percentile_selection_matches_sorted_nearest_rank() {
        for len in 1..=100 {
            let values = (0..len)
                .rev()
                .map(|value| (value % 11) as u64)
                .collect::<VecDeque<_>>();
            let mut sorted = values.iter().copied().collect::<Vec<_>>();
            sorted.sort_unstable();
            let index = ((len as f64 * 0.95).ceil() as usize).saturating_sub(1);
            assert_eq!(percentile_95(&values), sorted.get(index).copied());
        }
    }

    #[test]
    fn profiler_gates_samples_and_keeps_unknown_values_null() {
        let _guard = TEST_LOCK.lock().expect("test lock");
        reset();
        let unavailable = ResourceSnapshot {
            observed_at_ms: 1,
            collector_duration_us: Some(4),
            ..ResourceSnapshot::default()
        };
        assert!(!record_resource_sample(unavailable.clone()));
        set_profiling_recording(true);
        assert!(should_sample_resources());
        assert!(record_resource_sample(unavailable.clone()));
        set_profiling_recording(false);
        set_profiler_enabled(true);
        assert!(record_resource_sample(unavailable));
        let snapshot = snapshot();
        assert_eq!(snapshot.resource_samples.len(), 1);
        assert_eq!(snapshot.resource_samples[0].snapshot.cpu_percent, None);
        assert_eq!(snapshot.health.collector_samples, 2);
        let json = serde_json::to_string(&snapshot).expect("serialize snapshot");
        assert!(json.contains("\"cpu_percent\":null"));
        set_profiler_enabled(false);
        assert!(!record_resource_sample(ResourceSnapshot::default()));
        set_profiling_recording(true);
        assert!(record_resource_sample(ResourceSnapshot::default()));
        assert!(profiling_recording());
        set_profiling_recording(false);
        assert!(!should_sample_resources());
    }

    #[test]
    fn resource_and_trace_histories_have_explicit_bounds() {
        let _guard = TEST_LOCK.lock().expect("test lock");
        reset();
        set_profiler_enabled(true);
        for index in 0..4 {
            assert!(record_resource_sample(ResourceSnapshot {
                observed_at_ms: index,
                resident_bytes: Some(index),
                ..ResourceSnapshot::default()
            }));
            let trace = start_trace("trace", None);
            assert!(finish_trace(&trace.trace_id, OperationOutcome::Success));
        }
        let snapshot = snapshot();
        assert_eq!(snapshot.resource_samples.len(), 2);
        assert_eq!(snapshot.recent_pipelines.len(), 2);
        assert_eq!(snapshot.health.dropped_resource_samples, 2);
        assert_eq!(snapshot.health.dropped_traces, 2);
    }
}
