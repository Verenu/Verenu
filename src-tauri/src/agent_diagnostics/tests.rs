use super::*;
use crate::system::diagnostics::{self, FailureInput};
use crate::system::dictation_records::{Failure, ProviderProblem, StageTiming};

/// Invented words, with a quote inside so a redactor that stops at `"` would leak it.
/// The number is long, because a timestamp can contain a short one.
pub(crate) const CANARY: &str = "velvet \"otter\" parade 48213957 at zebra";

/// Everything the `diagnostics` permission can read, as one string.
pub(crate) fn every_answer(database: &db::Db) -> String {
    let range = || serde_json::from_value(json!({"start": "2000-01-01", "end": "2100-01-01"})).unwrap();
    let page = |value: Value| dictations(database, serde_json::from_value(value).unwrap()).unwrap();
    [
        activity(&diagnostics::snapshot()),
        dictation_summary(&dictation_records::recent()),
        diagnostics::query_logs(serde_json::from_value(json!({"limit": 1000})).unwrap()).unwrap(),
        page(json!({"limit": 100})),
        page(json!({"limit": 100, "problems_only": true})),
        db::diagnostic_top(database, range()).unwrap(),
    ]
    .map(|answer| answer.to_string())
    .join("\n")
}

pub(crate) fn assert_no_canary(answer: &str) {
    let answer = answer.to_lowercase();
    for word in ["velvet", "otter", "parade", "48213957", "zebra"] {
        if let Some(at) = answer.find(word) {
            let around: String = answer.chars().skip(answer[..at].chars().count().saturating_sub(40)).take(90).collect();
            panic!("dictated word `{word}` reached a diagnostics answer: {around}");
        }
    }
}

#[tokio::test]
#[allow(clippy::await_holding_lock)]
async fn logs_and_failures_never_carry_dictated_text() {
    let _guard = diagnostics::TEST_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let _logs = diagnostics::reset_for_test();
    crate::system::logger::register_for_test();
    let was_verbose = crate::system::logger::is_verbose();
    crate::system::logger::set_verbose(true);

    log::debug!("synthetic: raw_preview=\"{}\" final_preview=\"{}\"", CANARY, CANARY);
    log::debug!("synthetic: before_full={:?}", CANARY);
    log::info!("synthetic: window title={} words={}", CANARY, 7);
    log::warn!("synthetic: cleanup failed provider={} model={} error={}", "groq", CANARY, CANARY);
    log::error!("synthetic: transcription failed provider={} attempt={} error={}", "groq", 2, CANARY);
    log::error!("{CANARY}");
    let dependency = format!("body: {CANARY}");
    log::logger().log(
        &log::Record::builder().level(log::Level::Error).target("hyper::proto")
            .file_static(Some("/registry/hyper/src/proto.rs")).line(Some(1))
            .args(format_args!("{dependency}")).build(),
    );
    commands::frontend_log("error".into(), "window.error".into(), CANARY.into()).unwrap();
    let failed: Result<(), String> = commands::run_blocking("synthetic_command", || Err(format!("bad value {CANARY}"))).await;
    assert!(failed.is_err());
    diagnostics::record_failure(FailureInput { subsystem: "cleanup".into(), cause: CANARY.into(), ..Default::default() });

    let database = db::open(":memory:").unwrap();
    let answer = every_answer(&database);
    crate::system::logger::set_verbose(was_verbose);
    assert_no_canary(&answer);
    // The facts around the hidden text are still there.
    assert!(answer.contains("synthetic: transcription failed provider=groq attempt=2 error=…"));
    assert!(answer.contains("synthetic: cleanup failed provider=groq model=… error=…"));
    assert!(answer.contains("webview source=window.error error=…"));
    assert!(answer.contains("synthetic_command"));
}

#[test]
fn a_fingerprint_does_not_depend_on_the_text() {
    let fingerprint = |cause: &str| public_log::failure(None, "pipeline", Some("cleanup"), cause).fingerprint;
    assert_eq!(fingerprint(CANARY), fingerprint("some other sentence"));
    assert_ne!(fingerprint(CANARY), fingerprint("Request timed out"));
}

#[test]
fn history_rows_are_read_without_text_or_unknown_log_fields() {
    let database = db::open(":memory:").unwrap();
    let entry = db::insert_transcription_returning(
        &database, CANARY, CANARY, 5, 1200,
        &format!("groq/whisper-large-v3-turbo/transcription;cleanup={CANARY}"),
        Some("chrome-velvet.example__-Default"), None,
    ).unwrap();
    db::save_dictation_log(&database, entry.id, &json!({
        "entry_id": entry.id, "audio_ms": 1200, "total_ms": 900, "raw_text": CANARY,
        "stages": [
            {"stage": "cleanup", "duration_ms": 400, "status": CANARY, "provider": "groq", "model": CANARY, "prompt": CANARY},
            {"stage": CANARY, "duration_ms": 1},
        ],
        "failures": [{"stage": "cleanup", "message": CANARY}, {"stage": CANARY, "message": CANARY}],
    })).unwrap();
    let broken = db::insert_transcription_returning(&database, CANARY, CANARY, 5, 1200, "local/x/transcription", None, None).unwrap();
    db::save_dictation_log(&database, broken.id, &json!({"stages": CANARY})).unwrap();

    let read = |problems_only, skip: &[i64]| db::stored_dictations(&database, 0, 10, problems_only, skip).unwrap();
    let rows = read(false, &[]);
    assert_eq!(rows.len(), 2);
    assert_no_canary(&Value::from(rows.clone()).to_string());
    let row = rows.iter().find(|row| row["history_id"] == entry.id).unwrap();
    assert_eq!(row["words"], entry.words);
    assert_eq!(row["total_ms"], 900);
    assert_eq!(row["app"], "chrome web app");
    assert_eq!(row["models"], json!(["groq/whisper-large-v3-turbo/transcription", "custom"]));
    assert_eq!(row["stages"], json!([{"stage": "cleanup", "duration_ms": 400, "failed": false, "model": "custom"}]));
    assert_eq!(row["fallbacks_or_failures"], json!(["cleanup"]));
    assert_eq!(read(true, &[]).len(), 1);
    assert_eq!(read(true, &[entry.id]).len(), 0);
}

fn record(outcome: &'static str, failure: Option<(&'static str, &'static str)>) -> DictationRecord {
    DictationRecord {
        started_at_ms: 1_000,
        outcome,
        failure: failure.map(|(stage, category)| Failure { stage, category }),
        ..Default::default()
    }
}

fn healthy() -> Value {
    json!({
        "permissions": {"accessibility": "authorized", "microphone": "authorized"},
        "shortcuts": [{"id": "dictation", "active": true, "conflict": false}],
        "microphone": {"selected": "system_default", "selected_available": null, "input_devices": 1},
        "models": {
            "transcription": {"selected": {"id": "groq/whisper", "ready": true, "missing": null}},
            "cleanup": {"enabled": true, "intensity": "medium", "selected": {"id": "groq/llama", "ready": true, "missing": null}},
        },
        "integrations": {"t3": {"paired": false}},
    })
}

fn codes(environment: &Value, records: &[DictationRecord]) -> Vec<String> {
    problems(environment, records, 2_000).iter().map(|problem| problem["code"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn a_healthy_app_reports_no_problems() {
    assert!(codes(&healthy(), &[]).is_empty());
    assert!(codes(&healthy(), &[record("delivered", None), record("cancelled", None)]).is_empty());
}

#[test]
fn problems_name_what_is_wrong_with_errors_first() {
    let mut environment = healthy();
    environment["shortcuts"][0]["conflict"] = json!(true);
    environment["permissions"]["microphone"] = json!("denied");
    environment["microphone"]["selected_available"] = json!(false);
    environment["models"]["cleanup"]["selected"] = json!({"id": "groq/llama", "ready": false, "missing": "api_key"});
    environment["integrations"]["t3"] = json!({"paired": true, "expired": true});
    assert_eq!(
        codes(&environment, &[]),
        ["permission_missing", "selected_microphone_missing", "shortcut_conflict", "model_not_ready", "t3_needs_attention"]
    );
    environment["models"]["cleanup"]["enabled"] = json!(false);
    assert!(!codes(&environment, &[]).contains(&"model_not_ready".to_owned()));
}

#[test]
fn recent_dictations_explain_failures_and_failing_providers() {
    let mut last = record("failed", Some(("transcription", "auth_failed")));
    last.provider_problems.push(ProviderProblem {
        stage: "transcription", provider: "groq".into(), model: "whisper".into(), category: "auth_failed", called: true,
    });
    let mut earlier = record("delivered", None);
    earlier.stages.push(StageTiming { stage: "transcription", duration_ms: 300, model: Some("groq/whisper/transcription".into()) });
    let records = [last, earlier];
    assert_eq!(codes(&healthy(), &records), ["last_dictation_failed", "provider_failing"]);
    let summary = dictation_summary(&records);
    assert_eq!(summary["providers"]["groq/whisper"], json!({"last_result": "auth_failed", "last_used_ms": 1000, "ok": 1, "failed": 1, "skipped": 0}));
    assert_eq!(summary["outcomes"], json!({"delivered": 1, "failed": 1}));

    let quiet = || record("discarded", Some(("vad", "audio_too_quiet")));
    assert_eq!(codes(&healthy(), &[quiet(), quiet(), quiet()]), ["recordings_discarded"]);
}

#[test]
fn dictation_queries_are_bounded_and_strict() {
    let database = db::open(":memory:").unwrap();
    for limit in [0, 101] {
        assert!(dictations(&database, DictationQuery { limit: Some(limit), ..Default::default() }).is_err());
    }
    assert!(serde_json::from_value::<DictationQuery>(json!({"include_text": true})).is_err());
}
