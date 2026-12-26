//! Records the exact cleanup requests a dictation sends, for the opt-in dictation archive.
//!
//! Only request bodies are captured. API keys travel in headers and URLs built by
//! the client, which never reach this module.
use serde_json::{json, Value};
use std::future::Future;
use std::sync::{Arc, Mutex};

pub(crate) type Calls = Arc<Mutex<Vec<Value>>>;

tokio::task_local! {
    static CURRENT: Calls;
}

pub(crate) async fn scope<F: Future>(calls: Option<Calls>, future: F) -> F::Output {
    match calls {
        Some(calls) => CURRENT.scope(calls, future).await,
        None => future.await,
    }
}

/// Runs one cleanup attempt. A dropped attempt (timeout or cancel) stays in the
/// record without a result, so it cannot look like a success.
pub(crate) async fn attempt<F>(provider: &str, model: &str, purpose: &str, future: F) -> anyhow::Result<String>
where
    F: Future<Output = anyhow::Result<String>>,
{
    let Ok(calls) = CURRENT.try_with(Arc::clone) else {
        return future.await;
    };
    calls.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(json!({
        "provider": provider,
        "model": model,
        "purpose": purpose,
        "request": null,
        "output": null,
        "error": ABANDONED,
        "started_ms": now_ms(),
    }));
    let _timer = Timer;
    let result = future.await;
    // The last call is this attempt, or its own retry: a dictation runs one at a time.
    update_last(|call| match &result {
        Ok(output) => {
            call["output"] = json!(output);
            call["error"] = Value::Null;
        }
        Err(error) => call["error"] = json!(crate::system::logger::redact_message(&error.to_string())),
    });
    result
}

const ABANDONED: &str = "The attempt was abandoned before it finished (timeout or cancel).";

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn stop_clock(call: &mut Value) {
    call["duration_ms"] = json!((now_ms() - call["started_ms"].as_i64().unwrap_or_default()).max(0));
}

struct Timer;

impl Drop for Timer {
    fn drop(&mut self) {
        update_last(stop_clock);
    }
}

/// Closes the current call because its reply was rejected, and opens one for sending the
/// same request again inside the same attempt.
pub(crate) fn resend(rejected_output: Option<&str>, reason: &str) {
    let _ = CURRENT.try_with(|calls| {
        if let Ok(mut calls) = calls.lock() {
            let Some(rejected) = calls.last_mut() else { return };
            let mut next = rejected.clone();
            rejected["output"] = json!(rejected_output);
            rejected["error"] = json!(format!("Rejected: {reason}"));
            stop_clock(rejected);
            next["purpose"] = json!("resend_after_rejection");
            next["started_ms"] = json!(now_ms());
            calls.push(next);
        }
    });
}

fn update_last(update: impl FnOnce(&mut Value)) {
    let _ = CURRENT.try_with(|calls| {
        if let Ok(mut calls) = calls.lock() {
            if let Some(call) = calls.last_mut() {
                update(call);
            }
        }
    });
}

/// Attaches the body that is about to be sent. The closure only runs while recording.
pub(crate) fn request(body: impl FnOnce() -> Value) {
    update_last(|call| call["request"] = body());
}

pub(crate) fn usage(input: Option<u64>, output: Option<u64>) {
    update_last(|call| {
        call["input_tokens"] = json!(input);
        call["output_tokens"] = json!(output);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn abandoned_failed_and_finished_attempts_are_told_apart() {
        let calls: Calls = Default::default();
        scope(Some(calls.clone()), async {
            let slow = attempt("groq", "slow", "cleanup", async {
                request(|| json!({"messages": []}));
                std::future::pending::<()>().await;
                Ok(String::new())
            });
            assert!(tokio::time::timeout(std::time::Duration::from_millis(5), slow).await.is_err());
            let _ = attempt("groq", "bad", "cleanup", async {
                Err(anyhow::anyhow!("HTTP 401 Authorization: synthetic-secret"))
            }).await;
            let _ = attempt("groq", "good", "retry", async {
                usage(Some(12), Some(3));
                Ok("Done.".into())
            }).await;
        }).await;
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[0]["request"], json!({"messages": []}));
        assert!(calls[0]["error"].as_str().unwrap().contains("abandoned"));
        assert!(calls[0]["duration_ms"].is_u64());
        assert!(!calls[1].to_string().contains("synthetic-secret"));
        assert_eq!(calls[2]["output"], "Done.");
        assert_eq!(calls[2]["error"], Value::Null);
        assert_eq!(calls[2]["input_tokens"], 12);
    }

    #[tokio::test]
    async fn a_resend_inside_one_attempt_is_a_second_call() {
        let calls: Calls = Default::default();
        scope(Some(calls.clone()), attempt("local", "small", "cleanup", async {
            request(|| json!({"messages": ["same"]}));
            resend(Some("Cut o"), "looks truncated");
            Ok("Cut off no more.".into())
        })).await.unwrap();
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!((&calls[0]["output"], &calls[0]["error"]), (&json!("Cut o"), &json!("Rejected: looks truncated")));
        assert_eq!((&calls[1]["output"], &calls[1]["error"]), (&json!("Cut off no more."), &Value::Null));
        assert_eq!(calls[0]["request"], calls[1]["request"]);
        assert!(calls.iter().all(|call| call["duration_ms"].is_u64()));
    }

    #[tokio::test]
    async fn nothing_is_built_when_recording_is_off() {
        scope(None, async {
            let result = attempt("groq", "model", "cleanup", async {
                request(|| panic!("a body was built while recording was off"));
                Ok("ok".into())
            }).await;
            assert_eq!(result.unwrap(), "ok");
        }).await;
    }
}
