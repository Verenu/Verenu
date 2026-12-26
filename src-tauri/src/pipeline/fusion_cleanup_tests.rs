use super::*;
use crate::pipeline::stages_cleanup::run_cleanup_and_snippets_for_db;
use crate::pipeline::TranscriptCandidate;
use std::io::{Read, Write};

#[derive(Clone, Copy)]
struct Call {
    max_tokens: usize,
    generated: usize,
}

/// An OpenAI-style provider that merges by returning `merged`, and cuts the
/// reply at the request's `max_tokens` as real providers do.
fn token_limited_provider(merged: String, tokens: usize) -> (String, Arc<Mutex<Vec<Call>>>) {
    crate::legal_consent::enable_test_consent();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = Vec::new();
            let mut buffer = [0; 8192];
            let body: serde_json::Value = loop {
                let size = stream.read(&mut buffer).unwrap();
                assert!(size > 0, "request ended before its body");
                request.extend_from_slice(&buffer[..size]);
                let end = request.windows(4).position(|bytes| bytes == b"\r\n\r\n");
                if let Some(body) =
                    end.and_then(|end| serde_json::from_slice(&request[end + 4..]).ok())
                {
                    break body;
                }
            };
            let max_tokens = body["max_tokens"].as_u64().unwrap() as usize;
            let generated = tokens.min(max_tokens);
            seen.lock().unwrap().push(Call {
                max_tokens,
                generated,
            });
            let kept = merged.chars().count() * generated / tokens;
            let reply = serde_json::json!({
                "choices": [{
                    "message": { "content": merged.chars().take(kept).collect::<String>() },
                    "finish_reason": if generated < tokens { "length" } else { "stop" },
                }],
                "usage": { "prompt_tokens": 1, "completion_tokens": generated },
            })
            .to_string();
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    (url, calls)
}

/// Merges two transcripts that differ in one word through three cleanup models.
async fn merge(spoken: &str, heard: (&str, &str), tokens: usize) -> (String, String, Vec<Call>) {
    let primary = spoken.replacen(heard.0, heard.1, 1);
    assert_ne!(primary, spoken);
    let alternate = TranscriptCandidate {
        text: spoken.to_owned(),
        provider: "fixture".into(),
        model: "alternate".into(),
    };
    run("none", &primary, Some(&alternate), spoken, tokens).await
}

/// Sends `primary` through three cleanup models that would each reply `spoken`.
async fn run(
    intensity: &str,
    primary: &str,
    alternate: Option<&TranscriptCandidate>,
    spoken: &str,
    tokens: usize,
) -> (String, String, Vec<Call>) {
    let (base_url, calls) = token_limited_provider(spoken.to_owned(), tokens);
    let id = crate::api::custom::new_custom_id();
    let mut config = base_config();
    config.cleanup_intensity = intensity.into();
    config.cleanup_cache_enabled = false;
    config.cleanup_default_model = format!("{id}/first");
    config.cleanup_fallback_models = vec![format!("{id}/second"), format!("{id}/third")];
    config.custom_providers = vec![serde_json::from_value(serde_json::json!({
        "id": id, "name": "Fixture", "protocol": "openai", "base_url": base_url,
        "requires_key": false, "supports_cleanup": true,
    }))
    .unwrap()];
    let db = db::open(":memory:").unwrap();
    let result = run_cleanup_and_snippets_for_db(
        &db,
        primary,
        alternate,
        &config,
        "casual",
        None,
        1,
        None,
        None,
        0,
        None,
    )
    .await
    .unwrap();
    let calls = calls.lock().unwrap().clone();
    (result.0, result.4, calls)
}

fn english(words: usize) -> String {
    "we should move the planning review to Thursday because the design team still needs time to finish their part of the document and then share it with everyone "
        .split_whitespace()
        .cycle()
        .take(words)
        .collect::<Vec<_>>()
        .join(" ")
}

#[tokio::test(flavor = "current_thread")]
async fn long_dual_transcripts_merge_in_one_cleanup_call() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    let chinese = "我们应该把计划会议改到星期四因为设计团队还需要时间完成文件".repeat(20);
    let japanese =
        "計画会議は木曜日に変更しましょう設計チームはまだ資料を仕上げています".repeat(20);
    // English averages about 1.3 tokens per word. One token per character is
    // the high end for Chinese and Japanese in current tokenizers.
    let cases = [
        ("English 100", english(100), ("review", "preview"), 130),
        ("English 400", english(400), ("review", "preview"), 520),
        ("English 1000", english(1000), ("review", "preview"), 1300),
        (
            "Chinese",
            chinese.clone(),
            ("会议", "汇议"),
            chinese.chars().count(),
        ),
        (
            "Japanese",
            japanese.clone(),
            ("会議", "怪議"),
            japanese.chars().count(),
        ),
    ];
    let mut failures = Vec::new();
    for (name, spoken, heard, tokens) in cases {
        let (text, model, calls) = merge(&spoken, heard, tokens).await;
        println!(
            "{name}: calls={} limit={} billed_output={}",
            calls.len(),
            calls[0].max_tokens,
            calls.iter().map(|call| call.generated).sum::<usize>()
        );
        if calls.len() != 1 || !model.ends_with("/first") || text != spoken {
            failures.push(name);
        }
    }
    assert!(failures.is_empty(), "merge was cut off for {failures:?}");
}

#[tokio::test(flavor = "current_thread")]
async fn long_light_and_medium_cleanup_finishes_in_one_call() {
    let _guard = harness_test_lock().lock().expect("harness lock");
    reset();
    let chinese: String = "我们应该把计划会议改到星期四，因为设计团队还需要时间完成文件。"
        .chars()
        .cycle()
        .take(599)
        .chain(['。'])
        .collect();
    let cases = [
        ("English 1100", format!("{}.", english(1100)), 1430),
        ("Chinese 600", chinese, 600),
    ];
    for intensity in ["light", "medium"] {
        for (name, spoken, tokens) in &cases {
            let (text, model, calls) = run(intensity, spoken, None, spoken, *tokens).await;
            assert_eq!(calls.len(), 1, "{intensity} {name} was cut off");
            assert_eq!(calls[0].generated, *tokens, "{intensity} {name}");
            assert!(model.ends_with("/first"), "{intensity} {name}");
            assert_eq!(&text, spoken, "{intensity} {name}");
        }
    }
}
