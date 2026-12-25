//! Records the exact cleanup requests a dictation sends, for the opt-in dictation archive.
//!
//! Only request bodies are captured. API keys travel in headers and URLs built by
//! the client, which never reach this module.
use serde_json::{json, Value};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Instant;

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
    let index = {
        let mut calls = calls.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        calls.push(json!({
            "provider": provider,
            "model": model,
            "purpose": purpose,
            "request": null,
            "output": null,
            "error": "The attempt was abandoned before it finished (timeout or cancel).",
        }));
        calls.len() - 1
    };
    let _timer = Timer { calls: calls.clone(), index, started: Instant::now() };
    let result = future.await;
    let mut calls = calls.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    match &result {
        Ok(output) => {
            calls[index]["output"] = json!(output);
            calls[index]["error"] = Value::Null;
        }
        Err(error) => {
            calls[index]["error"] = json!(crate::system::logger::redact_message(&error.to_string()));
        }
    }
    drop(calls);
    result
}

struct Timer {
    calls: Calls,
    index: usize,
    started: Instant,
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Ok(mut calls) = self.calls.lock() {
            calls[self.index]["duration_ms"] = json!(self.started.elapsed().as_millis() as u64);
        }
    }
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
