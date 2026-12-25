//! Sends benchmark jobs through the app's own cleanup code. `scripts/prompt-benchmark.mjs`
//! writes the jobs and scores the answers. It is the only intended caller.
use super::{cleanup, cleanup_capture, live_regression_tests::credential_for, prompts, Target};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Deserialize)]
struct Style {
    cleanup: Option<String>,
    tone: Option<String>,
}

#[derive(Clone, Deserialize)]
struct Job {
    case: String,
    run: u32,
    prompt: String,
    model: String,
    spoken: String,
    alternate: Option<String>,
    profile: String,
    intensity: String,
    instructions: String,
    evidence: String,
    template: Option<String>,
    style: Option<Style>,
}

impl Job {
    /// Saved style instructions wrap whichever template is being tested, as in the app.
    fn template(&self) -> Option<String> {
        match &self.style {
            Some(style) if style.cleanup.is_some() || style.tone.is_some() => Some(prompts::with_style_instructions(
                self.template.as_deref(), style.cleanup.as_deref(), style.tone.as_deref(),
            )),
            _ => self.template.clone(),
        }
    }
}

async fn answer(job: &Job, key: &str) -> Value {
    let (provider, model) = job.model.split_once('/').expect("the script checks PROVIDER/MODEL");
    let mut line = json!({"case": job.case, "run": job.run, "prompt": job.prompt, "model": job.model, "output": null, "error": null});
    let Some(target) = Target::resolve(provider, &[]) else {
        line["error"] = json!("unknown provider");
        return line;
    };
    if key.is_empty() {
        line["error"] = json!("no saved API key for this provider");
        return line;
    }
    let template = job.template();
    for attempt in 0..3u64 {
        let calls: cleanup_capture::Calls = Default::default();
        let started = Instant::now();
        let result = cleanup_capture::scope(Some(calls.clone()), cleanup_capture::attempt(provider, model, "benchmark",
            cleanup::cleanup_with_alternate_and_evidence(
                &job.spoken, target.clone(), key, model, &job.profile, &job.intensity, &job.instructions,
                &job.evidence, None, template.as_deref(), job.alternate.as_deref(), attempt + 1,
            ))).await;
        line["latency_ms"] = json!(started.elapsed().as_millis() as u64);
        match result {
            Ok(output) => {
                let call = calls.lock().unwrap().last().cloned().unwrap_or_default();
                line["input_tokens"] = call["input_tokens"].clone();
                line["output_tokens"] = call["output_tokens"].clone();
                line["guard"] = json!(crate::pipeline::cleanup_output_is_unusable_against_candidates(&job.intensity, &job.spoken, job.alternate.as_deref(), &output));
                line["output"] = json!(output);
                line["error"] = Value::Null;
                return line;
            }
            Err(error) => {
                let message = crate::system::logger::redact_message(&error.to_string());
                let retry = super::is_quota_error(&error);
                line["error"] = json!(message.chars().take(300).collect::<String>());
                if !retry { return line; }
                if attempt < 2 { tokio::time::sleep(Duration::from_secs(20)).await; }
            }
        }
    }
    line
}

#[tokio::test]
#[ignore = "sends benchmark cases to the chosen providers and may incur API cost"]
async fn prompt_benchmark_runner() {
    // The script asks before anything private is sent, and the test process has no app settings to read.
    crate::legal_consent::enable_test_consent();
    let path = |name: &str| std::env::var_os(name).unwrap_or_else(|| panic!("{name} is set by scripts/prompt-benchmark.mjs"));
    let jobs: Vec<Job> = serde_json::from_slice(&std::fs::read(path("VERENU_BENCHMARK_JOBS")).unwrap()).unwrap();
    let file = std::fs::OpenOptions::new().append(true).open(path("VERENU_BENCHMARK_ANSWERS")).unwrap();
    let out = Arc::new(Mutex::new((file, 0usize)));
    let mut keys = HashMap::new();
    let mut by_model: BTreeMap<String, Vec<Job>> = BTreeMap::new();
    for job in jobs {
        let provider = job.model.split('/').next().unwrap_or_default().to_owned();
        keys.entry(provider.clone()).or_insert_with(|| credential_for(&provider));
        by_model.entry(job.model.clone()).or_default().push(job);
    }
    // One request at a time per model, so requests do not slow each other down.
    let runs = by_model.into_values().map(|jobs| {
        let (out, keys) = (out.clone(), keys.clone());
        tokio::spawn(async move {
            // The same quota serves the user's own dictations, so stop once waiting does not help.
            let mut quota_spent = false;
            for job in jobs {
                let key = &keys[job.model.split('/').next().unwrap_or_default()];
                let line = if quota_spent {
                    json!({"case": job.case, "run": job.run, "prompt": job.prompt, "model": job.model, "output": null, "error": "not sent: the provider's quota was reached"})
                } else {
                    answer(&job, key).await
                };
                quota_spent |= line["error"].as_str().is_some_and(|error| error.starts_with("QUOTA_EXCEEDED:"));
                let mut out = out.lock().unwrap();
                writeln!(out.0, "{line}").unwrap();
                out.1 += 1;
                println!("VERENU_BENCHMARK_PROGRESS={}", out.1);
            }
        })
    }).collect::<Vec<_>>();
    for run in runs {
        run.await.unwrap();
    }
}

#[test]
fn a_candidate_template_keeps_saved_style_instructions() {
    let mut job: Job = serde_json::from_value(json!({
        "case": "a", "run": 1, "prompt": "candidate", "model": "groq/x", "spoken": "hi", "alternate": null, "profile": "casual",
        "intensity": "light", "instructions": "", "evidence": "", "template": "CANDIDATE {{ cleanup_preset }}", "style": {"cleanup": null, "tone": "Use my tone."},
    })).unwrap();
    let combined = job.template().unwrap();
    assert!(combined.starts_with("CANDIDATE") && combined.contains("Use my tone."));
    job.style = None;
    assert_eq!(job.template().unwrap(), "CANDIDATE {{ cleanup_preset }}");
}
