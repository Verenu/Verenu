use super::*;
use std::io::{Read, Write};

/// A stand-in provider's cleanup reply. `CutOff` holds the reported reason.
#[derive(Clone, Copy)]
enum Reply {
    CutOff(&'static str),
    Complete(Option<&'static str>),
}

struct Dictation {
    spoken: String,
    cleaned: String,
    chars_per_token: f64,
}

fn english(sentences: usize) -> Dictation {
    let cleaned = (1..=sentences)
        .map(|n| format!("Item {n} moves to week {} because the design team needs more time to finish it.", n * 3))
        .collect::<Vec<_>>()
        .join(" ");
    Dictation {
        spoken: format!("um {cleaned}"),
        cleaned,
        chars_per_token: 5.0,
    }
}

fn chinese(sentences: usize) -> Dictation {
    let cleaned = (1..=sentences)
        .map(|n| format!("第{n}项改到第{}周，因为设计团队还需要时间完成文件。", n * 3))
        .collect::<String>();
    Dictation {
        spoken: format!("嗯，{cleaned}"),
        cleaned,
        chars_per_token: 1.6,
    }
}

/// Serves transcription, Anthropic cleanup, and the local model server. A
/// cut-off reply stops at the request's own `max_tokens`. The last reply repeats.
fn provider(dictation: &Dictation, replies: Vec<Reply>) -> (String, Arc<Mutex<Vec<String>>>) {
    crate::legal_consent::enable_test_consent();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let models = Arc::new(Mutex::new(Vec::new()));
    let seen = models.clone();
    let (spoken, cleaned) = (dictation.spoken.clone(), dictation.cleaned.clone());
    let chars_per_token = dictation.chars_per_token;
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 8192];
            let (head, body) = loop {
                let size = stream.read(&mut buffer).unwrap();
                assert!(size > 0, "request ended before its body");
                request.extend_from_slice(&buffer[..size]);
                let Some(end) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") else {
                    continue;
                };
                let head = String::from_utf8_lossy(&request[..end]).to_lowercase();
                let length: usize = head
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length:"))
                    .map_or(0, |value| value.trim().parse().unwrap());
                if request.len() >= end + 4 + length {
                    break (head, request[end + 4..].to_vec());
                }
            };
            let response = if head.starts_with("post /v1/audio/transcriptions") {
                serde_json::json!({ "text": spoken })
            } else {
                let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
                let mut seen = seen.lock().unwrap();
                let reply = replies[seen.len().min(replies.len() - 1)];
                seen.push(body["model"].as_str().unwrap().to_owned());
                let (text, reason) = match reply {
                    Reply::Complete(reason) => (cleaned.clone(), reason),
                    Reply::CutOff(reason) => {
                        let limit = body["max_tokens"].as_u64().unwrap() as f64;
                        let kept = (limit * chars_per_token) as usize;
                        assert!(kept < cleaned.chars().count(), "reply fits its limit");
                        (cleaned.chars().take(kept).collect(), Some(reason))
                    }
                };
                if head.starts_with("post /v1/messages") {
                    let mut response =
                        serde_json::json!({ "content": [{ "type": "text", "text": text }] });
                    if let Some(reason) = reason {
                        response["stop_reason"] = reason.into();
                    }
                    response
                } else {
                    serde_json::json!({
                        "choices": [{ "message": { "content": text }, "finish_reason": reason }]
                    })
                }
            }
            .to_string();
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                response.len()
            )
            .unwrap();
        }
    });
    (url, models)
}

/// Dictates through transcription, cleanup, history, and insertion on Medium.
/// Returns the pasted text and the model of every cleanup call.
async fn dictate(dictation: &Dictation, on_device: bool, replies: Vec<Reply>) -> (String, Vec<String>) {
    let _local_models = install_local_cleanup_models(&["gemma-4-e2b"]);
    reset();
    crate::testing::set_injection_capture_enabled(true);
    let (url, models) = provider(dictation, replies);
    let custom = |protocol: &str| -> crate::api::custom::CustomProvider {
        serde_json::from_value(serde_json::json!({
            "id": crate::api::custom::new_custom_id(), "name": "Fixture", "protocol": protocol,
            "base_url": format!("{url}/v1"), "requires_key": false,
            "supports_cleanup": true, "supports_transcription": protocol == "openai",
        }))
        .unwrap()
    };
    let (speech, cleanup) = (custom("openai"), custom("anthropic"));
    let mut config = base_config();
    config.transcription_default_model = format!("{}/speech", speech.id);
    if on_device {
        crate::testing::set_local_cleanup_endpoint(url.clone());
        config.cleanup_default_model = "local/gemma-4-e2b".into();
    } else {
        config.cleanup_default_model = format!("{}/first", cleanup.id);
        config.cleanup_fallback_models =
            vec![format!("{}/second", cleanup.id), format!("{}/third", cleanup.id)];
    }
    config.custom_providers = vec![speech, cleanup];
    let result = run_pipeline_fixture(base_request(config)).await.unwrap();
    let pasted = take_injections();
    assert_eq!(pasted.len(), 1);
    assert_eq!(result.history_entry.clean_text, pasted[0].text);
    reset();
    let models = models.lock().unwrap().clone();
    (pasted[0].text.clone(), models)
}

#[tokio::test(flavor = "current_thread")]
async fn cut_off_cleanup_replies_paste_the_whole_dictation() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    let anthropic: &[&str] = &["first", "second", "third"];
    let on_device: &[&str] = &["gemma-4-e2b", "gemma-4-e2b"];
    let cases = [
        ("Anthropic, Chinese", chinese(22), false, "max_tokens", anthropic),
        ("Anthropic, English", english(75), false, "max_tokens", anthropic),
        ("Anthropic, context window", english(75), false, "model_context_window_exceeded", anthropic),
        ("On-device, Chinese", chinese(22), true, "length", on_device),
        ("On-device, English", english(75), true, "length", on_device),
    ];
    let mut failures = Vec::new();
    for (name, dictation, local, reason, expected_calls) in cases {
        let (pasted, calls) = dictate(&dictation, local, vec![Reply::CutOff(reason)]).await;
        println!(
            "{name}: spoken={} pasted={} calls={}",
            dictation.spoken.chars().count(),
            pasted.chars().count(),
            calls.len()
        );
        if pasted != dictation.spoken || calls != expected_calls {
            failures.push(name);
        }
    }
    assert!(failures.is_empty(), "text or fallback calls lost for {failures:?}");
}

#[tokio::test(flavor = "current_thread")]
async fn complete_cleanup_replies_are_still_pasted() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    let cut = Reply::CutOff;
    let done = Reply::Complete;
    let cases: [(&str, bool, Vec<Reply>, &[&str]); 4] = [
        ("Anthropic, end_turn", false, vec![done(Some("end_turn"))], &["first"]),
        ("Anthropic, no stop_reason", false, vec![done(None)], &["first"]),
        ("Anthropic, next model", false, vec![cut("max_tokens"), done(Some("end_turn"))], &["first", "second"]),
        ("On-device, retry", true, vec![cut("length"), done(Some("stop"))], &["gemma-4-e2b", "gemma-4-e2b"]),
    ];
    for (name, local, replies, expected_calls) in cases {
        let dictation = english(75);
        let (pasted, calls) = dictate(&dictation, local, replies).await;
        println!("{name}: pasted={} calls={}", pasted.chars().count(), calls.len());
        assert!(pasted == dictation.cleaned, "{name}: cleaned text was not pasted");
        assert_eq!(calls, expected_calls, "{name}");
    }
}
