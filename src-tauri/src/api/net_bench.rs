//! One cloud dictation for scripts/cloud-bench.mjs. It uses the real requests and real
//! addresses. The script points those at a fake service on a simulated link.

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::ProviderId;
use crate::local_stt::vocabulary::Vocabulary;

/// Bytes this process has sent and received on the simulated link, headers included.
fn moved() -> [u64; 2] {
    let output = Command::new("nft").args(["-j", "list", "counters"]).output().unwrap();
    let counters: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    ["up", "down"].map(|name| {
        let entry = counters["nftables"].as_array().unwrap().iter().map(|entry| &entry["counter"]).find(|counter| counter["name"] == name);
        entry.unwrap()["bytes"].as_u64().unwrap()
    })
}

/// Speech of about `seconds`, 16 kHz mono, cut from the open recordings in `folder`.
fn speech(folder: &str, seconds: usize, skip: usize) -> Vec<i16> {
    let mut files: Vec<_> = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path()).collect();
    files.sort();
    let mut samples = Vec::new();
    for file in files.iter().cycle().skip(skip) {
        samples.extend(hound::WavReader::open(file).unwrap().samples::<i16>().map(Result::unwrap));
        if samples.len() >= seconds * 16_000 { break; }
    }
    samples.truncate(seconds * 16_000);
    samples
}

#[tokio::test]
#[ignore = "one client for scripts/cloud-bench.mjs"]
async fn dictation() {
    crate::legal_consent::enable_test_consent();
    let setting = |name: &str| std::env::var(format!("VERENU_CLOUD_BENCH_{name}")).unwrap();
    let provider = ProviderId::from_str(&setting("PROVIDER"));
    let models = setting("MODELS");
    let (transcriber, cleaner) = models.split_once(',').unwrap();
    for seconds in setting("SECONDS").split(',').map(|value| value.parse::<usize>().unwrap()) {
        for turn in 0..setting("REPS").parse::<usize>().unwrap() {
            let samples: Vec<f32> = speech(&setting("SPEECH"), seconds, turn * 7).into_iter().map(|sample| f32::from(sample) / 32767.0).collect();
            let audio = crate::pipeline::CapturedAudio::from_samples(samples, 16_000, seconds as u64 * 1000);
            // Long enough for the service to close the last connection.
            tokio::time::sleep(Duration::from_millis(2500)).await;
            let before = moved();
            // The app connects while the user is still talking.
            let talking = Arc::new(AtomicBool::new(true));
            let still = talking.clone();
            tokio::spawn(super::client::keep_open(provider.origin().unwrap(), move || still.load(Ordering::Relaxed)));
            tokio::time::sleep(Duration::from_secs(seconds.min(6) as u64)).await;
            talking.store(false, Ordering::Relaxed);
            let stopped = Instant::now();
            let limit = Duration::from_secs(300);
            let vocabulary = Vocabulary::default();
            let request = super::transcription::transcribe(audio.wav_bytes().unwrap(), provider, "test-key", "en", transcriber, 1, &vocabulary);
            let raw = super::upload::in_time(Duration::from_secs((20 + seconds as u64 * 2).min(120)), request).await;
            let heard = stopped.elapsed();
            let uploaded = moved();
            let mut failure = raw.as_ref().err().map(|error| format!("{error:#}"));
            if let Ok(raw) = &raw {
                let clean = tokio::time::timeout(limit, super::cleanup::cleanup(raw, provider, "test-key", cleaner, "default", "medium", "", Some("Slack"), None, 1)).await;
                failure = clean.map_err(anyhow::Error::from).and_then(|result| result).err().map(|error| format!("{error:#}"));
            }
            let done = stopped.elapsed();
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let after = moved();
            println!("RESULT {}", serde_json::json!({
                "seconds": seconds, "heard_ms": heard.as_millis() as u64, "clean_ms": (done - heard).as_millis() as u64, "ms": done.as_millis() as u64,
                "audio_bytes": uploaded[0] - before[0], "clean_bytes": after[0] - uploaded[0], "down": after[1] - before[1], "failure": failure,
            }));
        }
    }
}
