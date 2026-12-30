//! A recording on its way to a transcription service.
//!
//! It travels as FLAC, which holds exactly the same samples as WAV in about half the
//! bytes. A slow upload is allowed to finish as long as it keeps moving.

use std::collections::HashSet;
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use anyhow::Result;
use bytes::Bytes;
use reqwest::multipart;

use super::{ProviderId, Target};

/// No single upload runs longer than this.
const LONGEST: Duration = Duration::from_secs(180);
/// The request limit is only a safety net. `in_time` decides earlier.
pub(super) const REQUEST_LIMIT: Duration = Duration::from_secs(300);
/// How long an upload runs before its speed says anything.
const JUDGE_AFTER: Duration = Duration::from_secs(10);
const CHUNK: usize = 4 * 1024;
/// The system may hold this much that it has not sent yet, and a weak signal carries this
/// many bytes a second.
const HELD: u64 = 128 * 1024;
const WEAK_SIGNAL: u64 = 1500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Format {
    Wav,
    Flac,
}

impl Format {
    pub fn name(self) -> &'static str {
        match self { Self::Wav => "wav", Self::Flac => "flac" }
    }

    pub fn mime(self) -> &'static str {
        match self { Self::Wav => "audio/wav", Self::Flac => "audio/flac" }
    }

    fn file_name(self) -> &'static str {
        match self { Self::Wav => "audio.wav", Self::Flac => "audio.flac" }
    }
}

#[derive(Clone, Debug)]
pub(super) struct Audio {
    pub bytes: Bytes,
    pub format: Format,
}

impl Audio {
    pub fn wav(bytes: Bytes) -> Self { Self { bytes, format: Format::Wav } }

    pub fn len(&self) -> usize { self.bytes.len() }

    pub fn part(self) -> Result<multipart::Part> {
        let length = self.len() as u64;
        Ok(multipart::Part::stream_with_length(body(self.bytes), length)
            .file_name(self.format.file_name())
            .mime_str(self.format.mime())?)
    }
}

/// Models that answered FLAC with an error and then accepted WAV.
static ONLY_WAV: Mutex<Option<HashSet<String>>> = Mutex::new(None);

#[cfg(target_os = "linux")]
pub(crate) fn only_wav() -> Vec<String> {
    ONLY_WAV.lock().unwrap_or_else(PoisonError::into_inner).iter().flatten().cloned().collect()
}

#[cfg(target_os = "linux")]
pub(crate) fn restore_only_wav(models: Vec<String>) {
    if !models.is_empty() {
        *ONLY_WAV.lock().unwrap_or_else(PoisonError::into_inner) = Some(models.into_iter().collect());
    }
}

fn known_as(target: &Target, model: &str) -> String { format!("{}/{model}", target.id_str()) }

/// Every service named here documents FLAC. OpenRouter passes the file on to the maker of the
/// model, and some of those only take WAV. A custom server may be anything.
fn takes_flac(target: &Target, model: &str) -> bool {
    let documented = match target {
        Target::Builtin(ProviderId::Groq | ProviderId::OpenAI | ProviderId::Google | ProviderId::AssemblyAi | ProviderId::Xai) => true,
        Target::Builtin(ProviderId::OpenRouter) => ["openai/", "google/", "x-ai/"].iter().any(|maker| model.starts_with(maker)),
        _ => false,
    };
    documented && !ONLY_WAV.lock().unwrap_or_else(PoisonError::into_inner).as_ref().is_some_and(|models| models.contains(&known_as(target, model)))
}

/// Sends a recording in its smallest form. A service that refuses the file gets it as WAV.
pub(super) async fn deliver<F: std::future::Future<Output = Result<String>>>(
    wav: Bytes,
    target: &Target,
    model: &str,
    send: impl Fn(Audio) -> F,
) -> Result<String> {
    let audio = pack(wav.clone(), target, model).await;
    let packed = audio.format != Format::Wav;
    let error = match send(audio).await {
        Err(error) if packed && refused_file(&error) => error,
        result => return result,
    };
    log::warn!("transcription: {} refused FLAC, trying WAV", target.id_str());
    let Ok(text) = send(Audio::wav(wav)).await else { return Err(error) };
    ONLY_WAV.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default().insert(known_as(target, model));
    Ok(text)
}

async fn pack(wav: Bytes, target: &Target, model: &str) -> Audio {
    if !takes_flac(target, model) { return Audio::wav(wav); }
    let samples = wav.clone();
    match tokio::task::spawn_blocking(move || flac(&samples)).await {
        Ok(Some(bytes)) if bytes.len() < wav.len() => Audio { bytes: bytes.into(), format: Format::Flac },
        _ => Audio::wav(wav),
    }
}

fn flac(wav: &[u8]) -> Option<Vec<u8>> {
    use flacenc::component::BitRepr;
    use flacenc::error::Verify;
    /// 72 ms of speech. Longer blocks are a little bigger.
    const BLOCK: usize = 1152;
    let mut reader = hound::WavReader::new(wav).ok()?;
    let spec = reader.spec();
    if spec.bits_per_sample != 16 || spec.sample_format != hound::SampleFormat::Int { return None; }
    let samples = reader.samples::<i16>().map(|sample| sample.map(i32::from)).collect::<Result<Vec<_>, _>>().ok()?;
    let mut config = flacenc::config::Encoder::default();
    config.block_size = BLOCK;
    let source = flacenc::source::MemSource::from_samples(&samples, spec.channels.into(), 16, spec.sample_rate as usize);
    let mut stream = flacenc::encode_with_fixed_block_size(&config.into_verified().ok()?, source, BLOCK).ok()?;
    // The header must not count a short last block. Strict readers refuse sizes below 16.
    stream.stream_info_mut().set_block_sizes(BLOCK, BLOCK).ok()?;
    let mut sink = flacenc::bitsink::ByteSink::new();
    stream.write(&mut sink).ok()?;
    Some(sink.into_inner())
}

/// The error of a service that took the upload and could not read the file afterwards.
#[derive(Debug)]
pub(super) struct UnreadableFile(pub String);

impl std::error::Error for UnreadableFile {}

impl std::fmt::Display for UnreadableFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) }
}

/// Whether the service may have refused the file itself, not the key, model or amount.
fn refused_file(error: &anyhow::Error) -> bool {
    error.is::<UnreadableFile>() || error.chain().filter_map(|cause| cause.downcast_ref::<reqwest::Error>()).filter_map(reqwest::Error::status)
        .any(|status| matches!(status.as_u16(), 400 | 415 | 422))
}

tokio::task_local! { static PROGRESS: Arc<Progress>; }

/// How far the current upload is. Times are milliseconds since `start`.
struct Progress { start: Instant, began: AtomicU64, moved: AtomicU64, taken: AtomicU64, total: AtomicU64 }

impl Progress {
    fn new() -> Self {
        Self { start: Instant::now(), began: AtomicU64::new(0), moved: AtomicU64::new(0), taken: AtomicU64::new(0), total: AtomicU64::new(0) }
    }

    fn now(&self) -> u64 { self.start.elapsed().as_millis() as u64 }

    fn begin(&self, total: u64) {
        self.began.store(self.now(), Ordering::Relaxed);
        self.moved.store(self.now(), Ordering::Relaxed);
        self.taken.store(0, Ordering::Relaxed);
        self.total.store(total, Ordering::Relaxed);
    }

    fn moved(&self, bytes: u64) {
        self.taken.fetch_add(bytes, Ordering::Relaxed);
        self.moved.store(self.now(), Ordering::Relaxed);
    }

    fn hopeless(&self, now: u64, limit: Duration, weak_signal: bool) -> bool {
        let read = |value: &AtomicU64| value.load(Ordering::Relaxed);
        let (taken, total, spent) = (read(&self.taken), read(&self.total), now.saturating_sub(read(&self.began)));
        let held = if weak_signal { total.min(HELD) * 1000 / WEAK_SIGNAL } else { 0 };
        if now.saturating_sub(read(&self.moved)) >= limit.as_millis() as u64 + held { return true; }
        // The system takes some bytes ahead of sending them, so this guess is on the short side.
        taken < total && spent >= JUDGE_AFTER.as_millis() as u64
            && u128::from(spent) * u128::from(total) > LONGEST.as_millis() * u128::from(taken.max(1))
    }
}

/// Runs a transcription request. It ends early when nothing has moved for `limit`, or when the
/// upload is so slow that another model should get its turn.
pub(crate) async fn in_time(limit: Duration, request: impl std::future::Future<Output = Result<String>>) -> Result<String> {
    let progress = Arc::new(Progress::new());
    let watched = progress.clone();
    let hopeless = async {
        while !watched.hopeless(watched.now(), limit, super::client::extra_seconds_for_slow_link() > 0) { tokio::time::sleep(Duration::from_millis(250)).await; }
    };
    tokio::select! {
        biased;
        result = PROGRESS.scope(progress, request) => result,
        () = hopeless => Err(anyhow::anyhow!("cloud transcription timeout")),
    }
}

/// A request body that notes when some of it was sent.
pub(super) fn body(bytes: Bytes) -> reqwest::Body {
    let Ok(progress) = PROGRESS.try_with(Arc::clone) else { return bytes.into() };
    progress.begin(bytes.len() as u64);
    reqwest::Body::wrap(Watched { left: bytes, progress })
}

/// Builds a JSON request with a recording inside.
pub(super) fn json_request<T: serde::Serialize>(
    request: reqwest::RequestBuilder,
    content: &T,
    audio_bytes: usize,
    text_bytes: usize,
) -> Result<reqwest::RequestBuilder> {
    super::base64_audio::json_request(request.timeout(REQUEST_LIMIT), content, audio_bytes, text_bytes, body)
}

struct Watched { left: Bytes, progress: Arc<Progress> }

impl http_body::Body for Watched {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Result<http_body::Frame<Bytes>, Infallible>>> {
        if self.left.is_empty() { return Poll::Ready(None); }
        let size = self.left.len().min(CHUNK);
        let chunk = self.left.split_to(size);
        self.progress.moved(size as u64);
        Poll::Ready(Some(Ok(http_body::Frame::data(chunk))))
    }

    fn is_end_stream(&self) -> bool { self.left.is_empty() }
    fn size_hint(&self) -> http_body::SizeHint { http_body::SizeHint::with_exact(self.left.len() as u64) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// Something like a voice: a changing pitch with overtones, pauses and a little hiss.
    fn voice(seconds: usize) -> Vec<f32> {
        let mut hiss = 1u32;
        (0..seconds * 16_000).map(|index| {
            let at = index as f32 / 16_000.0;
            let phase = at * 130.0 + (at * 2.3).sin() * 3.0;
            let tone: f32 = (1..12).map(|over| (phase * over as f32 * std::f32::consts::TAU).sin() / (over * over) as f32).sum();
            hiss = hiss.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let loud = (at * 1.7).sin().max(0.0);
            tone * loud * 0.25 + (hiss >> 16) as f32 / 65_536.0 * 0.004
        }).collect()
    }

    fn wav(samples: &[f32]) -> Bytes { crate::media::audio::encode_wav(samples, 16_000, 1).unwrap().into() }

    #[test]
    fn flac_holds_exactly_the_same_samples() {
        let loud: Vec<f32> = (0..5000).map(|index| if index % 7 < 3 { 1.0 } else { -1.0 }).collect();
        for samples in [voice(3), vec![0.0; 16_000], loud, vec![0.5], vec![0.1; 17], voice(1)[..1152].to_vec(), voice(1)[..1153].to_vec()] {
            let wav = wav(&samples);
            let sent: Vec<i32> = hound::WavReader::new(&wav[..]).unwrap().samples::<i16>().map(|sample| sample.unwrap().into()).collect();
            let packed = flac(&wav).unwrap_or_else(|| panic!("{} samples", samples.len()));
            let mut reader = claxon::FlacReader::new(&packed[..]).unwrap();
            assert_eq!((reader.streaminfo().sample_rate, reader.streaminfo().channels, reader.streaminfo().bits_per_sample), (16_000, 1, 16));
            assert_eq!(reader.samples().map(Result::unwrap).collect::<Vec<_>>(), sent, "{} samples", samples.len());
        }
        assert!(flac(b"fixture-wav").is_none());
    }

    #[tokio::test]
    async fn a_dictation_stays_within_its_size_budget() {
        let wav = wav(&voice(10));
        let audio = pack(wav.clone(), &Target::Builtin(ProviderId::Groq), "whisper-large-v3-turbo").await;
        assert_eq!(audio.format, Format::Flac);
        assert!(audio.len() * 100 < wav.len() * 60, "{} of {} bytes", audio.len(), wav.len());
    }

    #[tokio::test]
    async fn only_services_that_document_flac_get_it() {
        let recording = wav(&voice(1));
        for (provider, model, expected) in [
            ("groq", "whisper-large-v3-turbo", Format::Flac), ("openai", "gpt-4o-transcribe", Format::Flac), ("google", "gemini-3.5-transcribe", Format::Flac),
            ("assemblyai", "assemblyai-stt-3-7", Format::Flac), ("xai", "grok-stt", Format::Flac), ("openrouter", "openai/whisper-1", Format::Flac),
            ("openrouter", "assemblyai/universal-3-5-pro", Format::Wav),
        ] {
            let target = Target::Builtin(ProviderId::from_str(provider));
            assert_eq!(pack(recording.clone(), &target, model).await.format, expected, "{provider}/{model}");
        }
        let custom = Target::Custom(Box::new(crate::api::custom::tests::sample()));
        assert_eq!(pack(recording, &custom, "whisper-1").await.format, Format::Wav);
    }

    #[tokio::test]
    async fn a_service_that_refuses_flac_gets_wav_from_then_on() {
        let refusal = |status: &'static str| async move {
            let (url, _) = crate::api::custom::tests::server(status, "{}");
            reqwest::get(url).await.unwrap().error_for_status().unwrap_err()
        };
        let target = Target::Builtin(ProviderId::Groq);
        let (recording, tries) = (wav(&voice(1)), AtomicUsize::new(0));
        let picky = |audio: Audio| {
            tries.fetch_add(1, Ordering::SeqCst);
            async move {
                if audio.format == Format::Flac { return Err(anyhow::Error::new(refusal("400 Bad Request").await).context("Groq error")); }
                Ok("heard".to_string())
            }
        };
        for expected in [2, 3] {
            assert_eq!(deliver(recording.clone(), &target, "picky-model", picky).await.unwrap(), "heard");
            assert_eq!(tries.load(Ordering::SeqCst), expected);
        }

        // AssemblyAI refuses a file only after it has taken it.
        let heard = deliver(recording.clone(), &Target::Builtin(ProviderId::AssemblyAi), "picky-model", |audio| async move {
            if audio.format == Format::Flac { return Err(UnreadableFile("Transcoding failed.".into()).into()); }
            Ok("heard".to_string())
        }).await;
        assert_eq!(heard.unwrap(), "heard");

        // A wrong key or a busy service is no reason to send the recording again.
        for status in ["401 Unauthorized", "429 Too Many Requests", "503 Service Unavailable"] {
            tries.store(0, Ordering::SeqCst);
            let result = deliver(recording.clone(), &target, "other-model", |_| {
                tries.fetch_add(1, Ordering::SeqCst);
                async move { Err(refusal(status).await.into()) }
            }).await;
            assert!(result.is_err());
            assert_eq!(tries.load(Ordering::SeqCst), 1, "{status}");
        }
    }

    #[test]
    fn a_slow_upload_goes_on_while_it_moves() {
        let limit = Duration::from_secs(30);
        let progress = Progress::new();
        let at = |second: u64, taken: u64, moved: u64| {
            progress.taken.store(taken, Ordering::Relaxed);
            progress.moved.store(moved * 1000, Ordering::Relaxed);
            progress.hopeless(second * 1000, limit, false)
        };
        progress.total.store(100_000, Ordering::Relaxed);
        assert!(!at(50, 90_000, 49), "still moving after the usual limit");
        assert!(!at(29, 100_000, 0), "waiting for the answer");
        assert!(at(30, 100_000, 0), "no answer");
        assert!(at(41, 60_000, 11), "the signal is gone");
        assert!(!at(9, 1_000, 9), "too early to tell");
        assert!(at(12, 5_000, 12), "this would take four minutes");
        let weak = Progress::new();
        weak.total.store(90_000, Ordering::Relaxed);
        weak.taken.store(90_000, Ordering::Relaxed);
        assert!(!weak.hopeless(80_000, limit, true), "handed over at once, but still on its way");
        assert!(weak.hopeless(90_000, limit, true));
    }

    #[tokio::test]
    async fn a_silent_service_ends_the_request() {
        let started = Instant::now();
        let error = in_time(Duration::from_millis(300), std::future::pending()).await.unwrap_err();
        assert!(error.to_string().contains("timeout"));
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(in_time(Duration::from_millis(300), async { Ok("text".to_string()) }).await.unwrap(), "text");
    }
}
