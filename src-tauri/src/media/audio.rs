use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use crossbeam_queue::ArrayQueue;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, OnceLock};

const DISPLAY_GAIN: f32 = 15.0;
/// The Android pill draws the loudness of the processed audio. The desktop pill
/// measures the microphone itself with `VoiceLevel`.
const SHOWS_PROCESSED_AUDIO: bool = cfg!(target_os = "android");

/// The microphone's rate is known only after opening it, and restarting the
/// speaker capture at another rate would leave the first moments uncovered.
#[cfg(target_os = "linux")]
static LAST_ECHO_SAMPLE_RATE: AtomicU32 = AtomicU32::new(44_100);

const AUDIO_QUEUE_CAPACITY_SAMPLES: usize = 320_000;
const TARGET_SAMPLE_RATE: u32 = 16_000;
pub const MAX_RECORDING_SECONDS: u64 = 900;
pub const MAX_RECORDING_SAMPLES: usize =
    TARGET_SAMPLE_RATE as usize * MAX_RECORDING_SECONDS as usize;

fn clamp_unit_sample(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-1.0, 1.0)
    } else {
        0.0
    }
}

fn finite_sample_or_zero(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

fn soft_limit(sample: f32) -> f32 {
    let magnitude = sample.abs();
    if magnitude <= 0.9 {
        sample
    } else {
        let excess = magnitude - 0.9;
        sample.signum() * (0.9 + 0.1 * excess / (0.1 + excess))
    }
}

struct SpeechGain {
    gain: f32,
    applied_gain: f32,
    target_rms: f32,
    baseline: f32,
}

impl SpeechGain {
    fn new(baseline: f32) -> Self {
        Self {
            gain: baseline,
            applied_gain: baseline,
            target_rms: (0.1 * baseline / crate::data::store::default_mic_gain())
                .clamp(0.04, 0.22),
            baseline,
        }
    }

    #[cfg(test)]
    fn apply(
        &mut self,
        samples: &mut [f32],
        speech: bool,
        sample_rate: u32,
        stats: &mut InputLevelStats,
    ) {
        self.apply_with_lookahead(samples, &[], speech, sample_rate, stats);
    }

    fn apply_with_lookahead(
        &mut self,
        samples: &mut [f32],
        lookahead: &[f32],
        speech: bool,
        sample_rate: u32,
        stats: &mut InputLevelStats,
    ) {
        if samples.is_empty() {
            return;
        }
        let target_gain = if speech {
            let rms = rms_f32(samples);
            let desired = (self.target_rms / rms.max(0.0001)).clamp(0.25, 16.0);
            let time_constant = if desired < self.gain { 0.08 } else { 0.8 };
            let alpha =
                1.0 - (-(samples.len() as f32 / sample_rate as f32) / time_constant).exp();
            self.gain += (desired - self.gain) * alpha;
            self.gain
        } else {
            self.baseline
        };
        let max_step = 1.6 / (sample_rate as f32 * 0.005);
        let mut limits = vec![0.0; samples.len()];
        let mut future_limit = f32::INFINITY;
        for sample in lookahead.iter().rev() {
            future_limit = (future_limit + max_step).min(0.98 / sample.abs().max(0.0001));
        }
        for (sample, limit) in samples.iter().zip(limits.iter_mut()).rev() {
            future_limit = (future_limit + max_step).min(0.98 / sample.abs().max(0.0001));
            *limit = future_limit;
        }
        let smoothing = 1.0 - (-1.0 / (sample_rate as f32 * 0.005)).exp();
        for (sample, limit) in samples.iter_mut().zip(limits) {
            self.applied_gain += (target_gain - self.applied_gain) * smoothing;
            stats.observe(*sample, self.applied_gain);
            self.applied_gain = self.applied_gain.min(limit);
            *sample = soft_limit(*sample * self.applied_gain);
        }
    }
}

const CLIPPING_WARN_FRACTION: f32 = 0.01;

const LOUD_SAMPLE_FLOOR: f32 = 0.1;

const RAW_FULL_SCALE: f32 = 0.99;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct InputLevelStats {
    sum_sq: f64,
    peak: f32,
    boosted_peak: f32,
    clipped: u64,
    loud: u64,
    count: u64,
}

impl InputLevelStats {
    fn observe(&mut self, raw: f32, gain: f32) {
        let raw_abs = raw.abs();
        self.sum_sq += f64::from(raw) * f64::from(raw);
        self.count += 1;
        if raw_abs > self.peak {
            self.peak = raw_abs;
        }
        let boosted = raw_abs * gain;
        self.boosted_peak = self.boosted_peak.max(boosted);
        if boosted >= LOUD_SAMPLE_FLOOR {
            self.loud += 1;
        }
        if boosted >= 1.0 || raw_abs >= RAW_FULL_SCALE {
            self.clipped += 1;
        }
    }

    fn rms(&self) -> f32 {
        if self.count == 0 {
            0.0
        } else {
            (self.sum_sq / self.count as f64).sqrt() as f32
        }
    }

    fn clipped_fraction(&self) -> f32 {
        if self.loud == 0 {
            0.0
        } else {
            self.clipped as f32 / self.loud as f32
        }
    }

    fn is_clipping(&self) -> bool {
        self.clipped_fraction() >= CLIPPING_WARN_FRACTION
    }
}

fn dbfs(linear: f32) -> f32 {
    20.0 * linear.max(1e-6).log10()
}

fn log_input_levels(stats: &InputLevelStats, gain: f32) {
    if stats.count == 0 {
        return;
    }
    log::info!(
        "audio: input levels configured_gain={gain:.1}x raw_rms={:.1} dBFS raw_peak={:.1} dBFS pre_limiter_peak={:.1} dBFS limited={:.2}% of loud samples",
        dbfs(stats.rms()),
        dbfs(stats.peak),
        dbfs(stats.boosted_peak),
        stats.clipped_fraction() * 100.0
    );
    if stats.is_clipping() {
        log::warn!(
            "audio: input exceeded full scale before limiting ({:.1}% of loud samples) with configured gain {gain:.1}x; {}",
            stats.clipped_fraction() * 100.0,
            clipping_advice(stats, gain)
        );
    }
}

fn clipping_advice(stats: &InputLevelStats, gain: f32) -> &'static str {
    if gain <= 1.0 || stats.peak >= RAW_FULL_SCALE {
        "the microphone signal is already at full scale; lower the system microphone volume or the device's hardware gain"
    } else {
        "lower the microphone gain, and raise the system microphone volume instead if the voice is too quiet"
    }
}

type FoundMicrophone = (cpal::Device, cpal::SupportedStreamConfig);

/// Which microphone to record with.
pub(crate) enum Microphone {
    Named(Option<String>),
    #[cfg(target_os = "macos")]
    Ahead(Option<String>, std::thread::JoinHandle<Result<FoundMicrophone>>),
}

impl Microphone {
    /// Starts to look for it now, without opening it. On a Mac that takes as long as the
    /// questions about permissions, so both can happen at once.
    #[cfg(target_os = "macos")]
    pub(crate) fn ahead(name: Option<String>) -> Self {
        let wanted = name.clone();
        let search = std::thread::spawn(move || {
            let _urgent = crate::system::mac_app::Urgent::begin();
            Self::find(wanted)
        });
        Self::Ahead(name, search)
    }

    fn found(self) -> Result<FoundMicrophone> {
        match self {
            Self::Named(name) => Self::find(name),
            #[cfg(target_os = "macos")]
            Self::Ahead(name, search) => match search.join() {
                Ok(Ok(found)) if Self::is_still_right(name.as_deref(), &found.0) => Ok(found),
                // Unplugged, or another one is the default now.
                _ => Self::find(name),
            },
        }
    }

    #[cfg(target_os = "macos")]
    fn is_still_right(name: Option<&str>, device: &cpal::Device) -> bool {
        // One that was unplugged has no name any more.
        let Ok(found) = device.name() else { return false };
        match name {
            Some(name) => found == name,
            None => default_input_device_name().is_some_and(|current| current == found),
        }
    }

    fn find(name: Option<String>) -> Result<FoundMicrophone> {
        let host = cpal::default_host();
        let device = if let Some(name) = name {
            host.input_devices()?
                .find(|d| d.name().map(|n| n == name).unwrap_or(false))
                .or_else(|| host.default_input_device())
                .context("No input device available")?
        } else {
            host.default_input_device()
                .context("No input device available")?
        };
        let config = device.default_input_config()?;
        Ok((device, config))
    }
}

/// Cheap check that does not open or list devices.
pub(crate) fn has_input_device() -> bool {
    cpal::default_host().default_input_device().is_some()
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn default_input_device_name() -> Option<String> {
    cpal::default_host().default_input_device()?.name().ok()
}

pub fn list_input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let names: Vec<String> = host
        .input_devices()
        .map(|iter| iter.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default();
    #[cfg(target_os = "android")]
    let names = {
        let mut seen = std::collections::HashSet::new();
        names
            .into_iter()
            .filter(|name| seen.insert(name.clone()))
            .collect::<Vec<_>>()
    };
    names
}

/// The profile that gives an output-only card its microphone, or `None` when the
/// active profile already captures. Playback is kept when the card offers a
/// profile with both directions.
#[cfg(target_os = "linux")]
fn capture_profile_to_activate(params: &serde_json::Value) -> Option<u64> {
    use serde_json::Value;
    let current = params.get("Profile")?.as_array()?.first()?;
    let current_name = current.get("name").and_then(Value::as_str).unwrap_or_default();
    let captures = current_name.contains("input:")
        || current
            .get("classes")
            .and_then(Value::as_array)
            .is_some_and(|classes| classes.iter().any(|class| class.get(0).and_then(Value::as_str) == Some("Audio/Source")));
    if captures {
        return None;
    }
    let profiles = params.get("EnumProfile")?.as_array()?;
    let index_of = |name: &str| {
        profiles
            .iter()
            .find(|profile| profile.get("name").and_then(Value::as_str) == Some(name))?
            .get("index")?
            .as_u64()
    };
    index_of(&format!("{current_name}+input:analog-stereo")).or_else(|| index_of("input:analog-stereo"))
}

/// WirePlumber can remember an output-only profile for a card that Verenu has
/// configured as its microphone. In that state PipeWire exposes no source and
/// CPAL's ALSA `default` device fails later, during `snd_pcm_hw_params`, with a
/// misleading backend error. Follow PipeWire's configured source metadata and
/// activate the least-surprising profile that provides capture. This is a
/// no-op when PipeWire is unavailable or the profile is already input-capable.
#[cfg(target_os = "linux")]
fn ensure_configured_capture_profile() {
    use serde_json::Value;
    use std::process::Command;
    use std::thread;
    use std::time::Duration;

    let output = match Command::new("pw-dump").output() {
        Ok(output) if output.status.success() => output,
        _ => return,
    };
    let dump: Value = match serde_json::from_slice(&output.stdout) {
        Ok(value) => value,
        Err(_) => return,
    };
    let Some(objects) = dump.as_array() else {
        return;
    };

    let configured_source = objects.iter().find_map(|object| {
        let metadata = object.get("metadata")?.as_array()?;
        metadata.iter().find_map(|entry| {
            let key = entry.get("key")?.as_str()?;
            if !matches!(
                key,
                "default.configured.audio.source" | "default.audio.source"
            ) {
                return None;
            }
            entry.get("value")?.get("name")?.as_str().map(str::to_owned)
        })
    });
    let Some(source) = configured_source else {
        return;
    };
    let Some(source_tail) = source.strip_prefix("alsa_input.") else {
        return;
    };

    let Some(card) = objects.iter().find(|object| {
        if object.get("type").and_then(Value::as_str) != Some("PipeWire:Interface:Device") {
            return false;
        }
        let Some(bus_id) = object
            .get("info")
            .and_then(|info| info.get("props"))
            .and_then(|props| props.get("device.bus-id"))
            .and_then(Value::as_str)
        else {
            return false;
        };
        source_tail.starts_with(bus_id)
    }) else {
        return;
    };

    let Some(card_id) = card.get("id").and_then(Value::as_u64) else {
        return;
    };
    let params = card.get("info").and_then(|info| info.get("params"));
    let Some(profile_id) = params.and_then(capture_profile_to_activate) else {
        return;
    };

    let result = Command::new("wpctl")
        .args(["set-profile", &card_id.to_string(), &profile_id.to_string()])
        .output();
    if !matches!(result, Ok(output) if output.status.success()) {
        log::warn!(
            "audio: configured microphone profile could not be activated (card={card_id}, profile={profile_id})"
        );
        return;
    }
    log::info!(
        "audio: activated PipeWire capture profile {profile_id} for configured microphone card {card_id}"
    );
    // Profile changes are asynchronous. Give WirePlumber a short opportunity
    // to publish the source before CPAL opens ALSA's default route.
    thread::sleep(Duration::from_millis(150));
}

#[cfg(not(target_os = "linux"))]
fn ensure_configured_capture_profile() {}

#[cfg(target_os = "linux")]
fn pipewire_has_no_capture_sources(dump: &serde_json::Value) -> bool {
    let Some(objects) = dump.as_array() else {
        return false;
    };
    objects.iter().any(|object| {
        object.get("type").and_then(serde_json::Value::as_str) == Some("PipeWire:Interface:Core")
    }) && !objects.iter().any(|object| {
        object
            .pointer("/info/props/media.class")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|class| class.starts_with("Audio/Source") || class == "Audio/Duplex")
    })
}

fn recording_start_error(error: anyhow::Error) -> anyhow::Error {
    #[cfg(target_os = "linux")]
    if let Ok(output) = std::process::Command::new("pw-dump").output() {
        if output.status.success() {
            if let Ok(dump) = serde_json::from_slice(&output.stdout) {
                if pipewire_has_no_capture_sources(&dump) {
                    return anyhow::anyhow!(
                        "No microphone detected. Reconnect your mic or choose another input in Settings > Microphone & sound."
                    );
                }
            }
        }
    }
    error
}

struct FrameDenoiser {
    state: Box<nnnoiseless::DenoiseState<'static>>,
    buf: Vec<f32>,
}

impl FrameDenoiser {
    fn new() -> Self {
        Self {
            state: nnnoiseless::DenoiseState::new(),
            buf: Vec::with_capacity(nnnoiseless::DenoiseState::FRAME_SIZE),
        }
    }

    fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        const FRAME: usize = nnnoiseless::DenoiseState::FRAME_SIZE;
        let mut frame_in = [0.0f32; FRAME];
        let mut frame_out = [0.0f32; FRAME];

        for &s in input {
            self.buf.push(s);
            if self.buf.len() == FRAME {
                for (dst, &src) in frame_in.iter_mut().zip(&self.buf) {
                    *dst = src * 32767.0;
                }
                self.state.process_frame(&mut frame_out, &frame_in);
                for &n in &frame_out {
                    out.push(clamp_unit_sample(n / 32767.0));
                }
                self.buf.clear();
            }
        }
    }

    fn flush(&mut self, out: &mut Vec<f32>) {
        if self.buf.is_empty() {
            return;
        }
        const FRAME: usize = nnnoiseless::DenoiseState::FRAME_SIZE;
        let mut frame_in = [0.0f32; FRAME];
        let mut frame_out = [0.0f32; FRAME];
        let len = self.buf.len();
        for (i, &s) in self.buf.iter().enumerate() {
            frame_in[i] = s * 32767.0;
        }
        self.state.process_frame(&mut frame_out, &frame_in);
        for &n in &frame_out[..len] {
            out.push(clamp_unit_sample(n / 32767.0));
        }
        self.buf.clear();
    }
}

pub const ENVELOPE_WINDOW_MS: u32 = 10;
const ENVELOPE_QUEUE_CAP: usize = 512;

pub struct EnvelopeTap {
    queue: ArrayQueue<f32>,
    peak: AtomicU32,
    count: AtomicU32,
    window_samples: AtomicU32,
    /// What the live speech detector last said, or `VOICE_UNKNOWN` without one.
    voice: AtomicU8,
}

const VOICE_UNKNOWN: u8 = 0;
const VOICE_ABSENT: u8 = 1;
const VOICE_PRESENT: u8 = 2;

/// Measures how loud the voice is for the desktop pill: unclipped and before any
/// automatic gain, so the pill can tell a whisper from a shout. Keeping the band
/// where voices carry leaves out rumble and most of a key click.
/// `envelope` in `scripts/pill-motion/score.ts` mirrors this.
struct VoiceLevel {
    b0: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
    soften: f64,
    low: f64,
    sum: f64,
    count: u32,
    window: u32,
}

impl VoiceLevel {
    const RUMBLE_HZ: f64 = 120.0;
    const HISS_HZ: f64 = 2_000.0;

    fn new(sample_rate: u32) -> Self {
        let rate = f64::from(sample_rate.max(1));
        let w = std::f64::consts::TAU * Self::RUMBLE_HZ / rate;
        let alpha = w.sin() / std::f64::consts::SQRT_2;
        let a0 = 1.0 + alpha;
        Self {
            b0: (1.0 + w.cos()) / 2.0 / a0,
            a1: -2.0 * w.cos() / a0,
            a2: (1.0 - alpha) / a0,
            z1: 0.0,
            z2: 0.0,
            soften: 1.0 - (-std::f64::consts::TAU * Self::HISS_HZ / rate).exp(),
            low: 0.0,
            sum: 0.0,
            count: 0,
            window: ((sample_rate * ENVELOPE_WINDOW_MS) / 1000).max(1),
        }
    }

    fn push(&mut self, samples: &[f32], tap: &EnvelopeTap) {
        for &sample in samples {
            let x = f64::from(finite_sample_or_zero(sample));
            let y = self.b0 * x + self.z1;
            self.z1 = -2.0 * self.b0 * x - self.a1 * y + self.z2;
            self.z2 = self.b0 * x - self.a2 * y;
            self.low += (y - self.low) * self.soften;
            self.sum += self.low * self.low;
            self.count += 1;
            if self.count == self.window {
                let level = (self.sum / f64::from(self.window)).sqrt() as f32;
                // The filters ring on after a microphone goes silent.
                tap.push_level(if level < 1e-6 { 0.0 } else { level });
                self.sum = 0.0;
                self.count = 0;
            }
        }
    }
}

impl EnvelopeTap {
    fn new() -> Self {
        Self {
            queue: ArrayQueue::new(ENVELOPE_QUEUE_CAP),
            peak: AtomicU32::new(0f32.to_bits()),
            count: AtomicU32::new(0),
            window_samples: AtomicU32::new(0),
            voice: AtomicU8::new(VOICE_UNKNOWN),
        }
    }

    fn set_voice(&self, voice: Option<bool>) {
        let voice = match voice {
            None => VOICE_UNKNOWN,
            Some(false) => VOICE_ABSENT,
            Some(true) => VOICE_PRESENT,
        };
        self.voice.store(voice, Ordering::Relaxed);
    }

    /// Whether the live speech detector hears a voice now. None when it is unavailable.
    pub fn voice(&self) -> Option<bool> {
        match self.voice.load(Ordering::Relaxed) {
            VOICE_ABSENT => Some(false),
            VOICE_PRESENT => Some(true),
            _ => None,
        }
    }

    fn set_sample_rate(&self, sample_rate: u32) {
        let w = ((sample_rate * ENVELOPE_WINDOW_MS) / 1000).max(1);
        self.window_samples.store(w, Ordering::Relaxed);
    }

    #[inline]
    fn push_sample(&self, mono: f32, display_gain: f32) {
        let window = self.window_samples.load(Ordering::Relaxed);
        if window == 0 {
            return;
        }
        let amplitude = (mono.abs() * display_gain).min(1.0);
        if amplitude > f32::from_bits(self.peak.load(Ordering::Relaxed)) {
            self.peak.store(amplitude.to_bits(), Ordering::Relaxed);
        }
        if self.count.fetch_add(1, Ordering::Relaxed) + 1 >= window {
            let peak = f32::from_bits(self.peak.load(Ordering::Relaxed));
            self.peak.store(0f32.to_bits(), Ordering::Relaxed);
            self.count.store(0, Ordering::Relaxed);
            self.push_level(peak);
        }
    }

    fn push_level(&self, level: f32) {
        if self.queue.push(level).is_err() {
            let _ = self.queue.pop();
            let _ = self.queue.push(level);
        }
    }

    pub fn drain_into(&self, out: &mut Vec<f32>) {
        out.clear();
        while let Some(v) = self.queue.pop() {
            out.push(v);
        }
    }

    pub fn drain(&self) -> Vec<f32> {
        let mut out = Vec::with_capacity(8);
        self.drain_into(&mut out);
        out
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DurableSinkError {
    Disk,
    Backpressure,
}

pub type DurableSinkResult = std::result::Result<(), DurableSinkError>;

pub trait DurableSink: Send {
    fn extend(&mut self, samples_16k: &[f32]) -> DurableSinkResult;
    fn finish(&mut self) -> DurableSinkResult;
}

pub struct RecordingSession {
    pub nvidia_reuse: bool,
    pub(crate) realtime_reuse: Option<crate::media::realtime_reuse::Recording>,
    #[cfg(target_os = "linux")]
    output_duck: Option<crate::system::output_duck::DuckGuard>,
    stop_tx: mpsc::SyncSender<()>,
    result_rx: mpsc::Receiver<Result<RecordingResult>>,
    pub level: Arc<AtomicU32>,
    pub raw_level: Arc<AtomicU32>,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub(crate) capture_started: Arc<AtomicBool>,
    pub envelope: Arc<EnvelopeTap>,
    pub active: Arc<AtomicBool>,
    pub speech_detected: Arc<AtomicBool>,
    pub stream_error: Arc<AtomicBool>,
    /// Capture stopped by itself, at the duration limit or after losing samples.
    pub(crate) ended_early: Arc<AtomicBool>,
    pub(crate) started_at: std::time::Instant,
    /// Recorded for another app, so the audio is never kept for this user to resume.
    pub(crate) for_app: bool,
    /// Set when a recording is cancelled, until its copy is stored or thrown away.
    pub(crate) closing: Option<crate::pipeline::failover::Closing>,
}

/// The microphone delivered no samples before the recording stopped.
#[derive(Debug)]
pub(crate) struct NoAudioCaptured;

impl std::fmt::Display for NoAudioCaptured {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("No audio captured")
    }
}

impl std::error::Error for NoAudioCaptured {}

pub struct RecordingResult {
    pub samples_16k: Vec<f32>,
    pub sample_rate: u32,
    pub duration_ms: u64,
    pub rms: f32,
    pub raw_rms: f32,
    pub termination: RecordingTermination,
    /// The on-disk recovery copy is incomplete.
    pub recovery_write_failed: bool,
    /// Whether echo cancellation ran throughout, or `None` when it was off.
    #[cfg(target_os = "linux")]
    pub echo_outcome: Option<std::result::Result<(), crate::media::pipewire_echo::EchoProblem>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordingTermination {
    Complete,
    DurationLimit,
    DroppedSamples,
    StreamError,
}

/// Samples, why capture ended, raw input level, and whether the recovery copy failed.
type ProcessedAudio = (Vec<f32>, RecordingTermination, f32, bool);

struct ProcessingWorker {
    stop: Arc<AtomicBool>,
    wake: Arc<WorkerWake>,
    handle: Option<std::thread::JoinHandle<ProcessedAudio>>,
}

impl ProcessingWorker {
    fn finish(mut self) -> std::thread::Result<ProcessedAudio> {
        self.stop.store(true, Ordering::Relaxed);
        self.wake.notify();
        self.handle.take().expect("processing worker handle").join()
    }
}

impl Drop for ProcessingWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.wake.notify();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

struct WorkerWake {
    sequence: AtomicU64,
    thread: OnceLock<std::thread::Thread>,
}

impl WorkerWake {
    fn new() -> Self {
        Self {
            sequence: AtomicU64::new(0),
            thread: OnceLock::new(),
        }
    }

    fn notify(&self) {
        self.sequence.fetch_add(1, Ordering::Release);
        if let Some(thread) = self.thread.get() {
            thread.unpark();
        }
    }
}

struct StreamingResampler {
    sample_rate: u32,
    source_position: f64,
    input_samples: u64,
    tail: Vec<f32>,
}

impl StreamingResampler {
    fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            source_position: 0.0,
            input_samples: 0,
            tail: Vec::with_capacity(8),
        }
    }

    fn push(&mut self, input: &[f32], output: &mut Vec<f32>, max_samples: usize) -> bool {
        if self.sample_rate == TARGET_SAMPLE_RATE {
            let remaining = max_samples.saturating_sub(output.len());
            if input.len() > remaining {
                output.extend_from_slice(&input[..remaining]);
                return true;
            }
            output.extend_from_slice(input);
            return false;
        }

        self.input_samples += input.len() as u64;
        self.tail.extend_from_slice(input);
        let ratio = self.sample_rate as f64 / TARGET_SAMPLE_RATE as f64;
        let mut truncated = false;
        while output.len() < max_samples {
            let lo = self.source_position.floor() as usize;
            let hi = lo + 1;
            if hi >= self.tail.len() {
                break;
            }
            let t = (self.source_position - lo as f64) as f32;
            output.push(self.tail[lo] * (1.0 - t) + self.tail[hi] * t);
            self.source_position += ratio;
        }
        let drop = self.source_position.floor() as usize;
        if drop > 0 {
            let drop = drop.min(self.tail.len().saturating_sub(1));
            self.tail.drain(..drop);
            self.source_position -= drop as f64;
        }
        if output.len() == max_samples && self.source_position + 1.0 < self.tail.len() as f64 {
            truncated = true;
        }
        truncated
    }

    fn finish(&mut self, output: &mut Vec<f32>, max_samples: usize) -> bool {
        let emitted = output.len();
        self.finish_tail(output, max_samples, emitted)
    }

    fn finish_tail(&mut self, output: &mut Vec<f32>, max_samples: usize, emitted: usize) -> bool {
        if self.sample_rate == TARGET_SAMPLE_RATE {
            return false;
        }
        let ratio = self.sample_rate as f64 / TARGET_SAMPLE_RATE as f64;
        let expected_samples = self
            .input_samples
            .saturating_mul(TARGET_SAMPLE_RATE as u64)
            .div_ceil(self.sample_rate as u64);
        let initial_len = output.len();
        let remaining = expected_samples.saturating_sub(emitted as u64);
        let target_len = initial_len.saturating_add(remaining as usize).min(max_samples);
        while output.len() < target_len {
            let lo = self.source_position.floor() as usize;
            if lo >= self.tail.len() {
                break;
            }
            let hi = (lo + 1).min(self.tail.len() - 1);
            let t = (self.source_position - lo as f64) as f32;
            output.push(self.tail[lo] * (1.0 - t) + self.tail[hi] * t);
            self.source_position += ratio;
        }
        let truncated = remaining > max_samples.saturating_sub(initial_len) as u64;
        self.tail.clear();
        self.source_position = 0.0;
        truncated
    }
}

impl RecordingSession {
    #[cfg(test)]
    pub(crate) fn lifecycle_fixture() -> Self {
        let (stop_tx, _) = mpsc::sync_channel(1);
        let (_, result_rx) = mpsc::channel();
        Self {
            nvidia_reuse: false,
            realtime_reuse: None,
            #[cfg(target_os = "linux")]
            output_duck: None,
            stop_tx,
            result_rx,
            level: Arc::new(AtomicU32::new(0)),
            raw_level: Arc::new(AtomicU32::new(0)),
            capture_started: Arc::new(AtomicBool::new(false)),
            envelope: Arc::new(EnvelopeTap::new()),
            active: Arc::new(AtomicBool::new(true)),
            speech_detected: Arc::new(AtomicBool::new(false)),
            stream_error: Arc::new(AtomicBool::new(false)),
            ended_early: Arc::new(AtomicBool::new(false)),
            started_at: std::time::Instant::now(),
            for_app: false,
            closing: None,
        }
    }

    pub fn start(
        device_name: Option<String>,
        noise_reduction: bool,
        gain: f32,
        durable: Option<Box<dyn DurableSink>>,
        max_output_samples: Option<usize>,
        echo_cancellation: bool,
        realtime_sender: Option<crate::media::realtime_reuse::AudioSender>,
    ) -> Result<Self> {
        Self::start_with(
            Microphone::Named(device_name),
            noise_reduction,
            gain,
            durable,
            max_output_samples,
            echo_cancellation,
            realtime_sender,
        )
    }

    pub(crate) fn start_with(
        microphone: Microphone,
        noise_reduction: bool,
        gain: f32,
        durable: Option<Box<dyn DurableSink>>,
        max_output_samples: Option<usize>,
        echo_cancellation: bool,
        realtime_sender: Option<crate::media::realtime_reuse::AudioSender>,
    ) -> Result<Self> {
        Self::start_inner(
            microphone,
            noise_reduction,
            gain,
            durable,
            max_output_samples,
            echo_cancellation,
            realtime_sender,
        )
        .map_err(recording_start_error)
    }

    fn start_inner(
        microphone: Microphone,
        noise_reduction: bool,
        gain: f32,
        durable: Option<Box<dyn DurableSink>>,
        max_output_samples: Option<usize>,
        echo_cancellation: bool,
        realtime_sender: Option<crate::media::realtime_reuse::AudioSender>,
    ) -> Result<Self> {
        #[cfg(lean_tray)]
        crate::lean_tray::recorded();
        // Started before the microphone, so the reference covers its first samples.
        #[cfg(target_os = "linux")]
        let speakers = echo_cancellation.then(|| {
            let rate = LAST_ECHO_SAMPLE_RATE.load(Ordering::Relaxed);
            (rate, crate::media::pipewire_echo::SpeakerCapture::start(rate))
        });
        ensure_configured_capture_profile();
        #[cfg(not(target_os = "linux"))]
        if echo_cancellation {
            anyhow::bail!("Echo cancellation is not available on this platform");
        }
        let (device, config) = microphone.found()?;
        let (stop_tx, stop_rx) = mpsc::sync_channel::<()>(1);
        let (result_tx, result_rx) = mpsc::sync_channel(1);
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<()>>(1);

        let level = Arc::new(AtomicU32::new(0f32.to_bits()));
        let raw_level = Arc::new(AtomicU32::new(0f32.to_bits()));
        let capture_started = Arc::new(AtomicBool::new(false));
        let envelope = Arc::new(EnvelopeTap::new());
        let active = Arc::new(AtomicBool::new(true));
        let speech_detected = Arc::new(AtomicBool::new(false));
        let stream_error = Arc::new(AtomicBool::new(false));
        let ended_early = Arc::new(AtomicBool::new(false));
        let display_gain = (DISPLAY_GAIN * gain).max(0.0);

        let level_w = Arc::clone(&level);
        let raw_level_w = Arc::clone(&raw_level);
        let capture_started_w = Arc::clone(&capture_started);
        let envelope_w = Arc::clone(&envelope);
        let active_w = Arc::clone(&active);
        let speech_detected_w = Arc::clone(&speech_detected);
        let stream_error_w = Arc::clone(&stream_error);
        let queue = Arc::new(ArrayQueue::<f32>::new(AUDIO_QUEUE_CAPACITY_SAMPLES));
        let dropped_samples = Arc::new(AtomicU64::new(0));
        let wake = Arc::new(WorkerWake::new());

        let sample_rate = config.sample_rate().0;
        let channels = config.channels() as usize;
        if channels == 0 {
            return Err(anyhow::anyhow!("Audio device reported zero channels"));
        }
        #[cfg(target_os = "linux")]
        let echo_problem = Arc::new(OnceLock::new());
        #[cfg(target_os = "linux")]
        let mut echo_removal = speakers.map(|(rate, speakers)| {
            let speakers = if rate == sample_rate {
                speakers
            } else {
                LAST_ECHO_SAMPLE_RATE.store(sample_rate, Ordering::Relaxed);
                // Ending the capture waits for its process, which the microphone must not.
                std::thread::spawn(move || drop(speakers));
                crate::media::pipewire_echo::SpeakerCapture::start(sample_rate)
            };
            crate::media::pipewire_echo::EchoRemoval::new(
                speakers,
                sample_rate,
                Arc::clone(&echo_problem),
            )
        });
        envelope_w.set_sample_rate(sample_rate);
        let processed_display_gain = if gain > 0.0 { display_gain / gain } else { 0.0 };

        let limit_stop_tx = stop_tx.clone();
        let ended_early_w = Arc::clone(&ended_early);
        std::thread::spawn(move || {
            let stop_processing = Arc::new(AtomicBool::new(false));
            let worker_wake = Arc::clone(&wake);

            let worker_queue = Arc::clone(&queue);
            let worker_stop = Arc::clone(&stop_processing);
            let worker_envelope = Arc::clone(&envelope_w);
            let worker_dropped = Arc::clone(&dropped_samples);
            let worker = std::thread::spawn(move || {
                let _ = worker_wake.thread.set(std::thread::current());
                let mut durable = durable;
                let max_output_samples = max_output_samples.unwrap_or(MAX_RECORDING_SAMPLES);
                let mut samples_16k = Vec::<f32>::new();
                let mut batch = Vec::<f32>::with_capacity(2048);
                let mut processed_batch = if noise_reduction {
                    Vec::<f32>::with_capacity(2048)
                } else {
                    Vec::new()
                };
                let mut input_levels = InputLevelStats::default();
                let mut termination = RecordingTermination::Complete;
                let mut recovery_write_failed = false;
                let mut resampler = StreamingResampler::new(sample_rate);
                let mut voice_level = VoiceLevel::new(sample_rate);
                let mut denoiser = if noise_reduction {
                    Some(FrameDenoiser::new())
                } else {
                    None
                };
                let mut live_vad = crate::media::vad::LiveSpeechDetector::new(gain);
                let mut event_vad = crate::media::vad::LiveSpeechDetector::new(gain);
                let speech_detected_worker = Arc::clone(&speech_detected_w);
                let mut update_live_speech = |samples: &[f32]| {
                    if !speech_detected_worker.load(Ordering::Acquire) && event_vad.push(samples) {
                        speech_detected_worker.store(true, Ordering::Release);
                    }
                };
                let mut vad_resampler = StreamingResampler::new(sample_rate);
                let mut vad_input = Vec::new();
                let mut vad_samples_emitted = 0;
                let mut vad_finished = false;
                let mut speech_gain = SpeechGain::new(gain);
                let chunk_samples = (sample_rate as usize * 30 / 1000).max(1);
                let mut pending_audio = Vec::with_capacity(chunk_samples * 2);
                let mut held_audio = Vec::with_capacity(chunk_samples * 2);
                let mut held_speech = false;
                #[cfg(target_os = "linux")]
                let mut raw_samples = Vec::<f32>::new();
                #[cfg(target_os = "linux")]
                let mut raw_resampler = StreamingResampler::new(sample_rate);
                #[cfg(target_os = "linux")]
                let mut raw_16k = Vec::<f32>::new();
                #[cfg(target_os = "linux")]
                let removes_echo = echo_removal.is_some();
                #[cfg(not(target_os = "linux"))]
                let removes_echo = false;

                let mut observed_wake = worker_wake.sequence.load(Ordering::Acquire);
                loop {
                    batch.clear();
                    let remaining = chunk_samples.saturating_sub(pending_audio.len()).max(1);
                    #[allow(unused_mut)]
                    let mut capture_ended = worker_stop.load(Ordering::Relaxed);
                    #[allow(unused_mut)]
                    let mut only_echo_traces = false;
                    #[cfg(target_os = "linux")]
                    if let Some(echo) = echo_removal.as_mut() {
                        raw_samples.clear();
                        raw_samples.extend(std::iter::from_fn(|| worker_queue.pop()));
                        // The level display follows the voice, not the held audio.
                        if SHOWS_PROCESSED_AUDIO {
                            for &sample in &raw_samples {
                                worker_envelope.push_sample(sample, display_gain);
                            }
                        } else {
                            voice_level.push(&raw_samples, &worker_envelope);
                        }
                        raw_16k.clear();
                        raw_resampler.push(&raw_samples, &mut raw_16k, usize::MAX);
                        for sample in &mut raw_16k {
                            *sample = soft_limit(*sample * gain);
                        }
                        update_live_speech(&raw_16k);
                        echo.push(&raw_samples);
                        if capture_ended && worker_queue.is_empty() {
                            echo.finish();
                        }
                        echo.take(remaining, &mut batch);
                        only_echo_traces = echo.only_traces_left();
                        capture_ended &= echo.is_finished();
                    }
                    while !removes_echo && batch.len() < remaining {
                        let Some(sample) = worker_queue.pop() else {
                            break;
                        };
                        batch.push(sample);
                    }
                    if !removes_echo && !SHOWS_PROCESSED_AUDIO {
                        voice_level.push(&batch, &worker_envelope);
                    }

                    let previous_frames = live_vad.processed_frames();
                    vad_input.clear();
                    if !batch.is_empty() && termination == RecordingTermination::Complete {
                        vad_resampler.push(&batch, &mut vad_input, usize::MAX);
                        pending_audio.extend_from_slice(&batch);
                    }

                    let stopping = capture_ended && worker_queue.is_empty();
                    if stopping && !vad_finished {
                        let emitted = vad_samples_emitted + vad_input.len();
                        vad_resampler.finish_tail(
                            &mut vad_input,
                            usize::MAX,
                            emitted,
                        );
                        vad_finished = true;
                    }
                    vad_samples_emitted += vad_input.len();
                    for sample in &mut vad_input {
                        *sample = soft_limit(*sample * gain);
                    }
                    live_vad.push(&vad_input);
                    worker_envelope.set_voice(
                        live_vad.has_model().then(|| live_vad.speech_active() && !only_echo_traces),
                    );
                    if (stopping || live_vad.processed_frames() > previous_frames)
                        && termination == RecordingTermination::Complete
                    {
                        let pending_speech = live_vad.speech_active() && !only_echo_traces;
                        if held_audio.is_empty() && !pending_audio.is_empty() {
                            std::mem::swap(&mut held_audio, &mut pending_audio);
                            held_speech = pending_speech;
                        }
                        while !held_audio.is_empty() && (!pending_audio.is_empty() || stopping) {
                            speech_gain.apply_with_lookahead(
                                &mut held_audio,
                                &pending_audio,
                                held_speech,
                                sample_rate,
                                &mut input_levels,
                            );
                            let processed: &[f32] = if let Some(d) = denoiser.as_mut() {
                                processed_batch.clear();
                                d.push(&held_audio, &mut processed_batch);
                                &processed_batch
                            } else {
                                &held_audio
                            };
                            if !removes_echo && SHOWS_PROCESSED_AUDIO {
                                for &sample in processed {
                                    worker_envelope.push_sample(sample, processed_display_gain);
                                }
                            }
                            let before_len = samples_16k.len();
                            let duration_limit =
                                resampler.push(processed, &mut samples_16k, max_output_samples);
                            if !removes_echo {
                                update_live_speech(&samples_16k[before_len..]);
                            }
                            if let Some(sender) = &realtime_sender {
                                sender.send(&samples_16k[before_len..]);
                            }
                            if duration_limit {
                                termination = RecordingTermination::DurationLimit;
                            }
                            if let Some(sink) = durable.as_mut() {
                                if sink.extend(&samples_16k[before_len..]).is_err() {
                                    recovery_write_failed = true;
                                }
                            }
                            held_audio.clear();
                            if termination == RecordingTermination::Complete
                                && worker_dropped.load(Ordering::Acquire) > 0
                            {
                                termination = RecordingTermination::DroppedSamples;
                            }
                            if termination != RecordingTermination::Complete {
                                ended_early_w.store(true, Ordering::Release);
                                let _ = limit_stop_tx.send(());
                                break;
                            }
                            if !pending_audio.is_empty() {
                                std::mem::swap(&mut held_audio, &mut pending_audio);
                                held_speech = pending_speech;
                            }
                            if !stopping {
                                break;
                            }
                        }
                        if termination != RecordingTermination::Complete {
                            break;
                        }
                    }

                    if stopping {
                        break;
                    }

                    if batch.is_empty() {
                        let latest = worker_wake.sequence.load(Ordering::Acquire);
                        if latest == observed_wake {
                            std::thread::park();
                        }
                        observed_wake = worker_wake.sequence.load(Ordering::Acquire);
                    } else {
                        observed_wake = worker_wake.sequence.load(Ordering::Acquire);
                    }
                }

                if termination == RecordingTermination::Complete {
                    processed_batch.clear();
                    if let Some(d) = denoiser.as_mut() {
                        d.flush(&mut processed_batch);
                    }
                    if !removes_echo && SHOWS_PROCESSED_AUDIO {
                        for &sample in &processed_batch {
                            worker_envelope.push_sample(sample, processed_display_gain);
                        }
                    }
                    let before_len = samples_16k.len();
                    if !processed_batch.is_empty()
                        && resampler.push(&processed_batch, &mut samples_16k, max_output_samples)
                    {
                        termination = RecordingTermination::DurationLimit;
                    }
                    if !removes_echo {
                        update_live_speech(&samples_16k[before_len..]);
                    }
                    if let Some(sender) = &realtime_sender {
                        sender.send(&samples_16k[before_len..]);
                    }
                    if termination == RecordingTermination::Complete {
                        let before_len = samples_16k.len();
                        if resampler.finish(&mut samples_16k, max_output_samples) {
                            termination = RecordingTermination::DurationLimit;
                        }
                        if !removes_echo {
                            update_live_speech(&samples_16k[before_len..]);
                        }
                        if let Some(sender) = &realtime_sender {
                            sender.send(&samples_16k[before_len..]);
                        }
                    }
                    if let Some(sink) = durable.as_mut() {
                        if sink.extend(&samples_16k[before_len..]).is_err() {
                            recovery_write_failed = true;
                        }
                    }
                }
                if let Some(mut sink) = durable.take() {
                    if sink.finish().is_err() {
                        recovery_write_failed = true;
                    }
                }
                log_input_levels(&input_levels, gain);
                (samples_16k, termination, input_levels.rms(), recovery_write_failed)
            });
            let worker = ProcessingWorker {
                stop: Arc::clone(&stop_processing),
                wake: Arc::clone(&wake),
                handle: Some(worker),
            };

            let level_cb = Arc::clone(&level_w);
            let queue_cb = Arc::clone(&queue);
            let dropped_cb = Arc::clone(&dropped_samples);
            let raw_level_cb = Arc::clone(&raw_level_w);
            let capture_started_cb = Arc::clone(&capture_started_w);
            let stream_error_cb = Arc::clone(&stream_error_w);
            let active_cb = Arc::clone(&active_w);
            let err_fn = move |e| {
                log::error!("Audio stream error: {e}");
                stream_error_cb.store(true, Ordering::Release);
                active_cb.store(false, Ordering::Release);
            };

            let stream = match config.sample_format() {
                cpal::SampleFormat::F32 => device.build_input_stream(
                    &config.into(),
                    move |data: &[f32], _| {
                        enqueue_f32_buffer(
                            data,
                            channels,
                            CaptureBuffer {
                                queue: &queue_cb,
                                dropped: &dropped_cb,
                                level: &level_cb,
                                raw_level: &raw_level_cb,
                                capture_started: &capture_started_cb,
                                display_gain,
                                wake: &wake,
                            },
                        )
                    },
                    err_fn,
                    None,
                ),
                cpal::SampleFormat::I16 => device.build_input_stream(
                    &config.into(),
                    move |data: &[i16], _| {
                        enqueue_i16_buffer(
                            data,
                            channels,
                            CaptureBuffer {
                                queue: &queue_cb,
                                dropped: &dropped_cb,
                                level: &level_cb,
                                raw_level: &raw_level_cb,
                                capture_started: &capture_started_cb,
                                display_gain,
                                wake: &wake,
                            },
                        )
                    },
                    err_fn,
                    None,
                ),
                fmt => {
                    let _ =
                        ready_tx.send(Err(anyhow::anyhow!("Unsupported sample format: {fmt:?}")));
                    return;
                }
            };

            let stream = match stream {
                Ok(s) => s,
                Err(e) => {
                    let _ = ready_tx.send(Err(e.into()));
                    return;
                }
            };

            if let Err(e) = stream.play() {
                let _ = ready_tx.send(Err(e.into()));
                return;
            }

            let _ = ready_tx.send(Ok(()));
            let _ = stop_rx.recv();
            drop(stream);

            active_w.store(false, Ordering::Release);
            level_w.store(0f32.to_bits(), Ordering::Relaxed);
            raw_level_w.store(0f32.to_bits(), Ordering::Relaxed);
            stop_processing.store(true, Ordering::Relaxed);

            let (samples_16k, termination, raw_rms, recovery_write_failed) = match worker.finish() {
                Ok(samples) => samples,
                Err(_) => {
                    let _ =
                        result_tx.send(Err(anyhow::anyhow!("Audio processing worker panicked")));
                    return;
                }
            };
            drop(queue);

            let dropped = dropped_samples.load(Ordering::Relaxed);
            if dropped > 0 {
                log::warn!("audio queue dropped {dropped} oldest samples due to backpressure");
            }

            let dur_ms = samples_16k.len() as u64 * 1000 / TARGET_SAMPLE_RATE as u64;
            let overall_rms = rms_f32(&samples_16k);
            let termination = if stream_error_w.load(Ordering::Acquire)
                && termination == RecordingTermination::Complete
            {
                RecordingTermination::StreamError
            } else {
                termination
            };
            let result =
                if samples_16k.is_empty() && termination != RecordingTermination::StreamError {
                    Err(NoAudioCaptured.into())
                } else {
                    Ok(RecordingResult {
                        samples_16k,
                        sample_rate: TARGET_SAMPLE_RATE,
                        duration_ms: dur_ms,
                        rms: overall_rms,
                        raw_rms,
                        termination,
                        recovery_write_failed,
                        #[cfg(target_os = "linux")]
                        echo_outcome: echo_cancellation
                            .then(|| echo_problem.get().map_or(Ok(()), |problem| Err(*problem))),
                    })
                };

            let _ = result_tx.send(result);
        });

        ready_rx
            .recv()
            .context("recording thread exited before signalling ready")??;

        Ok(RecordingSession {
            nvidia_reuse: false,
            realtime_reuse: None,
            #[cfg(target_os = "linux")]
            output_duck: None,
            stop_tx,
            result_rx,
            level,
            raw_level,
            capture_started,
            envelope,
            active,
            speech_detected,
            stream_error,
            ended_early,
            started_at: std::time::Instant::now(),
            for_app: false,
            closing: None,
        })
    }

    pub fn stop(self) -> Result<RecordingResult> {
        let _ = self.stop_tx.send(());
        self.result_rx
            .recv()
            .context("Recording thread dropped channel")?
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn start_output_duck(&mut self, settings: crate::system::output_duck::DuckSettings) -> Result<()> {
        self.output_duck = Some(crate::system::output_duck::DuckGuard::start(settings)?);
        Ok(())
    }
}

struct CaptureBuffer<'a> {
    queue: &'a ArrayQueue<f32>,
    dropped: &'a AtomicU64,
    level: &'a AtomicU32,
    raw_level: &'a AtomicU32,
    capture_started: &'a AtomicBool,
    display_gain: f32,
    wake: &'a WorkerWake,
}

fn enqueue_f32_buffer(data: &[f32], channels: usize, capture: CaptureBuffer<'_>) {
    enqueue_mono_buffer(data.chunks(channels.max(1)).map(|frame| {
        let raw = if channels <= 1 {
            frame[0]
        } else {
            frame.iter().copied().sum::<f32>() / frame.len() as f32
        };
        finite_sample_or_zero(raw)
    }), capture);
}

fn enqueue_i16_buffer(data: &[i16], channels: usize, capture: CaptureBuffer<'_>) {
    enqueue_mono_buffer(data.chunks(channels.max(1)).map(|frame| {
        let sum_raw: i64 = frame.iter().map(|&sample| sample as i64).sum();
        sum_raw as f32 / (frame.len() as f32 * i16::MAX as f32)
    }), capture);
}

fn enqueue_mono_buffer(mono: impl Iterator<Item = f32>, capture: CaptureBuffer<'_>) {
    let mut mono = mono.peekable();
    if mono.peek().is_none() {
        capture.level.store(0f32.to_bits(), Ordering::Relaxed);
        capture.raw_level.store(0f32.to_bits(), Ordering::Relaxed);
        return;
    }

    let mut sum = 0.0f32;
    let mut count = 0usize;
    for sample in mono {
        sum += sample * sample;
        count += 1;
        push_overwriting_oldest(capture.queue, capture.dropped, sample);
    }

    let rms = if count == 0 {
        0.0
    } else {
        (sum / count as f32).sqrt()
    };
    capture.raw_level.store(rms.to_bits(), Ordering::Relaxed);
    capture.capture_started.store(true, Ordering::Release);
    let display = (rms * capture.display_gain).min(1.0);
    capture.level.store(display.to_bits(), Ordering::Relaxed);
    capture.wake.notify();
}

fn push_overwriting_oldest(queue: &ArrayQueue<f32>, dropped: &AtomicU64, sample: f32) {
    if queue.push(sample).is_err() {
        let _ = queue.pop();
        let _ = queue.push(sample);
        dropped.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
fn resample_to_16k(mono: &[f32], sample_rate: u32) -> (Vec<f32>, u32) {
    const TARGET: u32 = 16_000;
    if sample_rate == TARGET {
        return (mono.to_vec(), TARGET);
    }
    let ratio = sample_rate as f64 / TARGET as f64;
    let out_len = (mono.len() as f64 / ratio).ceil() as usize;
    let last = mono.len().saturating_sub(1);
    let resampled = (0..out_len)
        .map(|i| {
            let src = i as f64 * ratio;
            let lo = (src.floor() as usize).min(last);
            let hi = (lo + 1).min(last);
            let t = (src - src.floor()) as f32;
            mono[lo] * (1.0 - t) + mono[hi] * t
        })
        .collect();
    (resampled, TARGET)
}

pub(crate) fn rms_f32(data: &[f32]) -> f32 {
    if data.is_empty() {
        return 0.0;
    }
    (data.iter().map(|&s| s * s).sum::<f32>() / data.len() as f32).sqrt()
}

pub(crate) fn encode_wav(samples: &[f32], sample_rate: u32, channels: u16) -> Result<Vec<u8>> {
    if samples.is_empty() {
        anyhow::bail!("No audio captured");
    }
    let spec = hound::WavSpec {
        channels,
        sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut buf = std::io::Cursor::new(Vec::with_capacity(44 + samples.len() * 2));
    let mut writer = hound::WavWriter::new(&mut buf, spec)?;
    for &s in samples {
        writer.write_sample((clamp_unit_sample(s) * i16::MAX as f32) as i16)?;
    }
    writer.finalize()?;
    Ok(buf.into_inner())
}

#[cfg(test)]
mod tests {
    #[test]
    fn vad_input_is_independent_of_capture_batch_boundaries() {
        let input: Vec<f32> = (0..2400)
            .map(|i| if i % 100 == 0 { 0.8 } else { 0.04 })
            .collect();
        let render = |chunk_size: usize| {
            let mut resampler = super::StreamingResampler::new(8_000);
            let mut result = Vec::new();
            for chunk in input.chunks(chunk_size) {
                let mut output = Vec::new();
                resampler.push(chunk, &mut output, usize::MAX);
                result.extend(output.into_iter().map(|sample| super::soft_limit(sample * 3.5)));
            }
            let mut tail = Vec::new();
            resampler.finish_tail(&mut tail, usize::MAX, result.len());
            result.extend(tail.into_iter().map(|sample| super::soft_limit(sample * 3.5)));
            result
        };
        let one_batch = render(input.len());
        let small_batches = render(31);
        assert_eq!(one_batch.len(), 4_800);
        assert_eq!(one_batch, small_batches);
    }

    #[test]
    fn speech_gain_adjusts_speech_but_does_not_learn_from_silence() {
        let mut gain = super::SpeechGain::new(3.5);
        for _ in 0..100 {
            let mut quiet = vec![0.01; 480];
            gain.apply(&mut quiet, true, 16_000, &mut super::InputLevelStats::default());
        }
        let boosted = gain.gain;
        assert!(boosted > 3.5);
        for _ in 0..100 {
            let mut silence = vec![0.0; 480];
            gain.apply(&mut silence, false, 16_000, &mut super::InputLevelStats::default());
        }
        assert_eq!(gain.gain, boosted);
        let mut loud = vec![0.8; 480];
        gain.apply(&mut loud, true, 16_000, &mut super::InputLevelStats::default());
        assert!(loud.iter().all(|sample| *sample < 1.0));
        assert!(gain.gain < boosted);
    }

    #[test]
    fn speech_gain_changes_smoothly_at_speech_boundaries() {
        let mut gain = super::SpeechGain::new(3.5);
        let mut stats = super::InputLevelStats::default();
        let mut speech = vec![0.01; 480];
        for _ in 0..100 {
            speech.fill(0.01);
            gain.apply(&mut speech, true, 16_000, &mut stats);
        }
        let previous = *speech.last().unwrap();
        let mut quiet = vec![0.01; 480];
        gain.apply(&mut quiet, false, 16_000, &mut stats);
        assert!((quiet[0] - previous).abs() < 0.001);
    }

    #[test]
    fn loud_onset_is_limited_before_speech_is_confirmed() {
        let mut gain = super::SpeechGain::new(3.5);
        let mut onset: Vec<f32> = (0..480).map(|i| if i % 2 == 0 { 0.4 } else { 0.8 }).collect();
        gain.apply(&mut onset, false, 16_000, &mut super::InputLevelStats::default());
        assert!(onset.iter().all(|sample| *sample < 1.0));
        assert!((onset[0] / onset[1] - 0.5).abs() < 0.03);
    }

    #[test]
    fn late_loud_onset_does_not_cause_a_gain_jump_at_the_frame_boundary() {
        let mut gain = super::SpeechGain::new(3.5);
        let mut stats = super::InputLevelStats::default();
        let mut first = vec![0.1; 480];
        gain.apply(&mut first, false, 16_000, &mut stats);
        let mut second = vec![0.1; 480];
        second[479] = 0.8;
        gain.apply(&mut second, false, 16_000, &mut stats);
        assert!((second[0] - first[479]).abs() < 0.005);
        assert!(second[479] < 1.0);
    }

    #[test]
    fn near_limit_frame_start_does_not_jump_for_a_later_peak() {
        let mut gain = super::SpeechGain::new(3.5);
        let mut stats = super::InputLevelStats::default();
        let mut first = vec![0.280; 480];
        gain.apply(&mut first, false, 16_000, &mut stats);
        let mut second = vec![0.281; 480];
        second[479] = 0.8;
        gain.apply(&mut second, false, 16_000, &mut stats);
        assert!((second[0] - first[479]).abs() < 0.02);
        assert!(second[479] < 1.0);
    }

    #[test]
    fn lookahead_avoids_a_jump_when_a_peak_follows_the_frame_boundary() {
        let mut gain = super::SpeechGain::new(3.5);
        let mut stats = super::InputLevelStats::default();
        let mut first = vec![0.280; 480];
        let mut second = vec![0.280; 480];
        second[1] = 0.8;
        gain.apply_with_lookahead(&mut first, &second, false, 16_000, &mut stats);
        gain.apply(&mut second, false, 16_000, &mut stats);
        assert!((second[0] - first[479]).abs() < 0.02);
        assert!(second[1] < 1.0);
    }

    #[test]
    fn limiter_preserves_warning_for_a_saturated_microphone() {
        let mut gain = super::SpeechGain::new(1.0);
        let mut stats = super::InputLevelStats::default();
        let mut full_scale = vec![1.0; 480];
        gain.apply(&mut full_scale, true, 16_000, &mut stats);
        assert!(stats.is_clipping());
    }

    #[test]
    fn microphone_setting_raises_speech_target() {
        let mut normal = super::SpeechGain::new(3.5);
        let mut high = super::SpeechGain::new(7.0);
        for _ in 0..200 {
            normal.apply(
                &mut vec![0.02; 480],
                true,
                16_000,
                &mut super::InputLevelStats::default(),
            );
            high.apply(
                &mut vec![0.02; 480],
                true,
                16_000,
                &mut super::InputLevelStats::default(),
            );
        }
        assert!(high.gain > normal.gain);
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn capture_profile_changes_only_when_the_card_has_no_input() {
        use serde_json::json;
        let profiles = json!([
            {"index": 0, "name": "off"},
            {"index": 1, "name": "output:analog-stereo+input:analog-stereo"},
            {"index": 2, "name": "output:analog-stereo"},
            {"index": 3, "name": "input:analog-stereo"},
            {"index": 4, "name": "output:iec958-stereo"}
        ]);
        let pick = |current: serde_json::Value| {
            super::capture_profile_to_activate(&json!({"Profile": [current], "EnumProfile": profiles}))
        };
        assert_eq!(pick(json!({"index": 1, "name": "output:analog-stereo+input:analog-stereo"})), None);
        assert_eq!(pick(json!({"index": 3, "name": "input:analog-stereo"})), None);
        assert_eq!(pick(json!({"index": 9, "name": "pro-audio", "classes": [1, ["Audio/Source", 1]]})), None);
        assert_eq!(pick(json!({"index": 2, "name": "output:analog-stereo", "classes": [1, ["Audio/Sink", 1]]})), Some(1));
        assert_eq!(pick(json!({"index": 4, "name": "output:iec958-stereo"})), Some(3));
        assert_eq!(pick(json!({"index": 0, "name": "off"})), Some(3));
    }
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires a disposable audio server and microphone"]
    fn private_recording_ends_itself_at_the_limit_and_keeps_its_audio() {
        let session = super::RecordingSession::start(None, false, 1.0, None, Some(8_000), false, None)
            .expect("start recording");
        let ended = session.ended_early.clone();
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert!(ended.load(super::Ordering::Acquire));
        let result = session.stop().expect("finish recording");
        assert_eq!(result.termination, super::RecordingTermination::DurationLimit);
        assert_eq!(result.samples_16k.len(), 8_000);
    }
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "stops the audio server; requires a disposable PulseAudio server and microphone"]
    fn private_lost_audio_server_keeps_the_earlier_audio() {
        let session = super::RecordingSession::start(None, false, 1.0, None, None, false, None)
            .expect("start recording");
        let failed = session.stream_error.clone();
        std::thread::sleep(std::time::Duration::from_secs(2));
        assert!(std::process::Command::new("pulseaudio").arg("--kill").status().unwrap().success());
        std::thread::sleep(std::time::Duration::from_secs(1));
        assert!(failed.load(super::Ordering::Acquire));
        let result = session.stop().expect("finish recording");
        assert_eq!(result.termination, super::RecordingTermination::StreamError);
        assert!(result.duration_ms >= 1_000);
    }
    /// Records like a dictation inside `scripts/verification/echo-room/room.sh`.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "run through scripts/verification/echo-room/measure.py"]
    fn private_room_dictation() {
        let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        assert!(
            var("VERENU_ROOM").is_some(),
            "only runs inside the private room"
        );
        let seconds: f32 = var("VERENU_ROOM_SECONDS").map_or(6.0, |value| value.parse().unwrap());
        let started = std::time::Instant::now();
        let session = super::RecordingSession::start(
            var("VERENU_ROOM_DEVICE"),
            false,
            1.0,
            None,
            None,
            var("VERENU_ROOM_ECHO_CANCELLATION").is_some(),
            None,
        )
        .expect("start recording");
        let start_ms = started.elapsed().as_millis();
        while !session.capture_started.load(super::Ordering::Acquire) {
            std::thread::sleep(std::time::Duration::from_millis(1));
            assert!(started.elapsed().as_secs() < 10, "no audio arrived");
        }
        let first_audio_ms = started.elapsed().as_millis();
        std::fs::write(var("VERENU_ROOM_READY").unwrap(), b"").unwrap();
        std::thread::sleep(std::time::Duration::from_secs_f32(seconds));
        let stopping = std::time::Instant::now();
        let result = session.stop().expect("finish recording");
        println!(
            "ROOM {{\"start_ms\": {start_ms}, \"first_audio_ms\": {first_audio_ms}, \"stop_ms\": {}, \"termination\": \"{:?}\", \"samples\": {}, \"echo_outcome\": \"{:?}\"}}",
            stopping.elapsed().as_millis(), result.termination, result.samples_16k.len(), result.echo_outcome,
        );
        let bytes: Vec<u8> = result
            .samples_16k
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        std::fs::write(var("VERENU_ROOM_OUT").unwrap(), bytes).unwrap();
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn missing_microphone_requires_a_valid_graph_without_capture_sources() {
        use serde_json::json;
        let core = json!({"type": "PipeWire:Interface:Core"});
        assert!(super::pipewire_has_no_capture_sources(
            &json!([core.clone(),
                {"info": {"props": {"media.class": "Audio/Sink"}}}
            ])
        ));
        for class in ["Audio/Source", "Audio/Source/Virtual", "Audio/Duplex"] {
            assert!(!super::pipewire_has_no_capture_sources(&json!([core.clone(),
                {"info": {"props": {"media.class": class}}}
            ])));
        }
        assert!(!super::pipewire_has_no_capture_sources(&json!([])));
        assert!(!super::pipewire_has_no_capture_sources(&json!({})));
    }

    use super::{
        clipping_advice, dbfs, enqueue_i16_buffer, push_overwriting_oldest, CaptureBuffer, InputLevelStats, WorkerWake,
        DISPLAY_GAIN,
    };
    use crossbeam_queue::ArrayQueue;
    use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

    #[test]
    fn float_enqueue_preserves_partial_frames_nonfinite_samples_and_empty_levels() {
        for (data, channels, expected) in [
            (vec![0.25, -0.5], 0, vec![0.25, -0.5]),
            (vec![1.0, -1.0, 0.5], 2, vec![0.0, 0.5]),
            (vec![f32::NAN, 0.25, f32::INFINITY], 1, vec![0.0, 0.25, 0.0]),
            (vec![], 2, vec![]),
        ] {
            let queue = ArrayQueue::new(8);
            let dropped = AtomicU64::new(0);
            let level = AtomicU32::new(1f32.to_bits());
            let raw_level = AtomicU32::new(1f32.to_bits());
            let capture_started = AtomicBool::new(false);
            let wake = WorkerWake::new();
            super::enqueue_f32_buffer(&data, channels, CaptureBuffer {
                queue: &queue, dropped: &dropped, level: &level, raw_level: &raw_level,
                capture_started: &capture_started,
                display_gain: DISPLAY_GAIN, wake: &wake,
            });
            let actual: Vec<_> = std::iter::from_fn(|| queue.pop()).collect();
            assert_eq!(actual, expected);
            assert_eq!(capture_started.load(Ordering::Acquire), !data.is_empty());
            if data.is_empty() {
                assert_eq!(level.load(Ordering::Relaxed), 0f32.to_bits());
                assert_eq!(raw_level.load(Ordering::Relaxed), 0f32.to_bits());
            }
        }
    }

    /// Loudness values of a steady tone, skipping the filters' first moments.
    fn heard(hz: f32, amplitude: f32) -> f32 {
        let tap = super::EnvelopeTap::new();
        let samples: Vec<f32> = (0..24_000)
            .map(|i| amplitude * (std::f32::consts::TAU * hz * i as f32 / 48_000.0).sin())
            .collect();
        let mut level = super::VoiceLevel::new(48_000);
        // Uneven batches, as a sound card delivers them.
        for batch in samples.chunks(701) {
            level.push(batch, &tap);
        }
        let levels = tap.drain();
        assert_eq!(levels.len(), 50);
        *levels.last().unwrap()
    }

    #[test]
    fn voice_level_keeps_the_difference_between_a_whisper_and_a_shout() {
        let whisper = heard(500.0, 0.002);
        let shout = heard(500.0, 0.9);
        assert!((shout / whisper - 450.0).abs() < 1.0, "{whisper} {shout}");
    }

    #[test]
    fn voice_level_leaves_out_rumble() {
        assert!(heard(30.0, 0.5) < heard(500.0, 0.5) * 0.1);
        assert!(heard(9_000.0, 0.5) < heard(500.0, 0.5) * 0.3);
    }

    #[test]
    fn a_silent_microphone_reads_as_exact_silence() {
        let tap = super::EnvelopeTap::new();
        let mut level = super::VoiceLevel::new(48_000);
        level.push(&[0.3; 4_800], &tap);
        level.push(&[0.0; 48_000], &tap);
        assert_eq!(tap.drain().last(), Some(&0.0));
    }

    #[test]
    fn the_pill_learns_when_there_is_no_speech_detector() {
        let tap = super::EnvelopeTap::new();
        assert_eq!(tap.voice(), None);
        tap.set_voice(Some(true));
        assert_eq!(tap.voice(), Some(true));
        tap.set_voice(Some(false));
        assert_eq!(tap.voice(), Some(false));
        tap.set_voice(None);
        assert_eq!(tap.voice(), None);
    }

    /// Runs the clips of `scripts/pill-motion` through the app's own detector:
    /// `PILL_CLIPS=<folder> cargo test save_voice_answers -- --ignored`.
    #[test]
    #[ignore = "needs the clips from scripts/pill-motion/make_clips.py"]
    fn save_voice_answers() {
        let Some(root) = std::env::var_os("PILL_CLIPS").map(std::path::PathBuf::from) else { return };
        for dir in ["tune", "held"].map(|set| root.join(set)) {
            std::fs::create_dir_all(dir.join("vad")).unwrap();
            for entry in std::fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().is_none_or(|kind| kind != "wav") {
                    continue;
                }
                let mut wav = hound::WavReader::open(&path).unwrap();
                let rate = wav.spec().sample_rate;
                let audio: Vec<f32> =
                    wav.samples::<i16>().map(|s| f32::from(s.unwrap()) / 32_768.0).collect();
                let gain = crate::data::store::default_mic_gain();
                let mut vad = crate::media::vad::LiveSpeechDetector::new(gain);
                assert!(vad.has_model());
                let mut resampler = super::StreamingResampler::new(rate);
                let mut answers = Vec::new();
                let mut heard = 0;
                for callback in audio.chunks(1024) {
                    heard += callback.len();
                    for batch in callback.chunks(480) {
                        let mut input = Vec::new();
                        resampler.push(batch, &mut input, usize::MAX);
                        input.iter_mut().for_each(|s| *s = super::soft_limit(*s * gain));
                        let frames = vad.processed_frames();
                        vad.push(&input);
                        if vad.processed_frames() > frames {
                            let at = heard as f64 * 1000.0 / f64::from(rate);
                            answers.push((at, u8::from(vad.speech_active())));
                        }
                    }
                }
                let name = path.with_extension("json");
                std::fs::write(
                    dir.join("vad").join(name.file_name().unwrap()),
                    serde_json::to_string(&answers).unwrap(),
                )
                .unwrap();
            }
        }
    }

    #[test]
    fn envelope_drain_into_reuses_storage_and_preserves_order() {
        let tap = super::EnvelopeTap::new();
        tap.set_sample_rate(100);
        let mut batch = Vec::with_capacity(8);
        let storage = batch.as_ptr();

        tap.push_sample(0.2, 1.0);
        tap.push_sample(0.5, 1.0);
        tap.drain_into(&mut batch);
        assert_eq!(batch, [0.2, 0.5]);
        assert_eq!(batch.as_ptr(), storage);

        tap.push_sample(0.7, 1.0);
        tap.drain_into(&mut batch);
        assert_eq!(batch, [0.7]);
        assert_eq!(batch.as_ptr(), storage);
    }

    #[test]
    fn failed_stream_setup_stops_and_joins_processing_worker() {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_stop = stop.clone();
        let retained = std::sync::Arc::new(vec![0.0f32; 320_000]);
        let worker_retained = retained.clone();
        let worker = super::ProcessingWorker {
            stop,
            wake: std::sync::Arc::new(WorkerWake::new()),
            handle: Some(std::thread::spawn(move || {
                while !worker_stop.load(Ordering::Relaxed) {
                    std::thread::yield_now();
                }
                drop(worker_retained);
                (Vec::new(), super::RecordingTermination::Complete, 0.0, false)
            })),
        };
        drop(worker);
        assert_eq!(std::sync::Arc::strong_count(&retained), 1);
    }

    #[test]
    fn streaming_resampler_matches_batch_resampling_across_chunks() {
        for rate in [8_000, 44_100, 48_000, 96_000] {
            let input: Vec<f32> = (0..rate * 2)
                .map(|i| (i as f32 * 0.013).sin() * 0.4)
                .collect();
            let expected = super::resample_to_16k(&input, rate).0;
            let mut resampler = super::StreamingResampler::new(rate);
            let mut actual = Vec::new();
            for chunk in input.chunks(137) {
                assert!(!resampler.push(chunk, &mut actual, usize::MAX));
            }
            assert!(!resampler.finish(&mut actual, usize::MAX));
            assert_eq!(actual.len(), expected.len());
            for (left, right) in actual.iter().zip(expected) {
                assert!((left - right).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn streaming_resampler_stops_at_bounded_output_capacity() {
        let mut resampler = super::StreamingResampler::new(48_000);
        let mut output = Vec::new();
        assert!(resampler.push(&vec![0.2; 96_000], &mut output, 16_000));
        assert_eq!(output.len(), 16_000);
    }

    #[test]
    fn wav_allocation_matches_pcm_payload_and_round_trips() {
        let samples = vec![0.5; 16_000 * 60];
        let wav = super::encode_wav(&samples, 16_000, 1).unwrap();
        let mut legacy = std::io::Cursor::new(Vec::new());
        let mut writer = hound::WavWriter::new(
            &mut legacy,
            hound::WavSpec {
                channels: 1,
                sample_rate: 16_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for &sample in &samples {
            writer
                .write_sample((sample * i16::MAX as f32) as i16)
                .unwrap();
        }
        writer.finalize().unwrap();
        let legacy = legacy.into_inner();
        assert_eq!(wav, legacy);
        assert_eq!(wav.len(), 44 + samples.len() * 2);
        assert_eq!(wav.capacity(), wav.len());
        let reader = hound::WavReader::new(std::io::Cursor::new(wav)).unwrap();
        assert_eq!(reader.spec().sample_rate, 16_000);
        assert_eq!(reader.duration() as usize, samples.len());
        assert!(reader.into_samples::<i16>().all(|s| s.unwrap() == 16383));
    }

    #[test]
    fn push_overwrite_drops_oldest_when_queue_is_full() {
        let q = ArrayQueue::<f32>::new(4);
        let dropped = AtomicU64::new(0);

        for i in 0..10 {
            push_overwriting_oldest(&q, &dropped, i as f32);
        }

        let mut out = Vec::new();
        while let Some(v) = q.pop() {
            out.push(v);
        }

        assert_eq!(dropped.load(Ordering::Relaxed), 6);
        assert_eq!(out, vec![6.0, 7.0, 8.0, 9.0]);
    }

    #[test]
    fn enqueue_i16_multichannel_sums_raw_before_normalizing() {
        let q = ArrayQueue::<f32>::new(8);
        let dropped = AtomicU64::new(0);
        let level = AtomicU32::new(0f32.to_bits());
        let raw_level = AtomicU32::new(0f32.to_bits());
        let capture_started = AtomicBool::new(false);
        let data = [i16::MAX, i16::MAX, 0, 0];
        let wake = WorkerWake::new();

        enqueue_i16_buffer(
            &data,
            2,
            CaptureBuffer {
                queue: &q,
                dropped: &dropped,
                level: &level,
                raw_level: &raw_level,
                capture_started: &capture_started,
                display_gain: DISPLAY_GAIN,
                wake: &wake,
            },
        );

        let first = q.pop().expect("first sample");
        let second = q.pop().expect("second sample");
        assert!((first - 1.0).abs() < 1e-6);
        assert!(second.abs() < 1e-6);
        assert_eq!(dropped.load(Ordering::Relaxed), 0);
        assert!(
            (f32::from_bits(raw_level.load(Ordering::Relaxed)) - std::f32::consts::FRAC_1_SQRT_2)
                .abs()
                < 0.001
        );
    }

    #[test]
    fn enqueue_level_scales_with_microphone_gain() {
        let data = [128i16, 128i16];
        let low_queue = ArrayQueue::<f32>::new(8);
        let high_queue = ArrayQueue::<f32>::new(8);
        let low_dropped = AtomicU64::new(0);
        let high_dropped = AtomicU64::new(0);
        let low_level = AtomicU32::new(0f32.to_bits());
        let high_level = AtomicU32::new(0f32.to_bits());
        let raw_level = AtomicU32::new(0f32.to_bits());
        let capture_started = AtomicBool::new(false);
        let low_wake = WorkerWake::new();
        let high_wake = WorkerWake::new();

        enqueue_i16_buffer(
            &data,
            1,
            CaptureBuffer {
                queue: &low_queue,
                dropped: &low_dropped,
                level: &low_level,
                raw_level: &raw_level,
                capture_started: &capture_started,
                display_gain: DISPLAY_GAIN,
                wake: &low_wake,
            },
        );
        enqueue_i16_buffer(
            &data,
            1,
            CaptureBuffer {
                queue: &high_queue,
                dropped: &high_dropped,
                level: &high_level,
                raw_level: &raw_level,
                capture_started: &capture_started,
                display_gain: DISPLAY_GAIN * 8.0,
                wake: &high_wake,
            },
        );

        let low = f32::from_bits(low_level.load(Ordering::Relaxed));
        let high = f32::from_bits(high_level.load(Ordering::Relaxed));
        assert!(high > low * 7.5);
    }
    fn level_stats_for_sine(amplitude: f32, gain: f32) -> InputLevelStats {
        let mut stats = InputLevelStats::default();
        for i in 0..48_000 {
            let phase = i as f32 * 2.0 * std::f32::consts::PI * 220.0 / 48_000.0;
            stats.observe(amplitude * phase.sin(), gain);
        }
        stats
    }

    #[test]
    fn input_levels_report_rms_and_peak_before_gain() {
        let stats = level_stats_for_sine(0.2, 8.0);
        assert!((stats.rms() - 0.2 * std::f32::consts::FRAC_1_SQRT_2).abs() < 0.002);
        assert!((stats.peak - 0.2).abs() < 0.001);
    }

    #[test]
    fn eight_x_gain_clips_a_hot_signal_but_moderate_gain_does_not() {
        let hot = level_stats_for_sine(0.2, 8.0);
        assert!(hot.is_clipping(), "clipped {:.3}", hot.clipped_fraction());
        let moderate = level_stats_for_sine(0.2, 2.0);
        assert_eq!(moderate.clipped, 0);
        assert!(!moderate.is_clipping());
    }

    #[test]
    fn clipping_advice_depends_on_where_the_clipping_starts() {
        let boosted = level_stats_for_sine(0.2, 8.0);
        assert!(clipping_advice(&boosted, 8.0).starts_with("lower the microphone gain"));
        let hot_mic = level_stats_for_sine(1.0, 2.0);
        assert!(clipping_advice(&hot_mic, 2.0).contains("lower the system microphone volume"));
        let unity = level_stats_for_sine(0.5, 1.0);
        assert!(clipping_advice(&unity, 1.0).contains("lower the system microphone volume"));
    }

    #[test]
    fn silence_does_not_dilute_clipping() {
        let mut stats = level_stats_for_sine(0.2, 8.0);
        for _ in 0..59 * 48_000 {
            stats.observe(0.001, 8.0);
        }
        assert!(stats.is_clipping(), "clipped {:.3}", stats.clipped_fraction());
    }

    #[test]
    fn quiet_input_needs_gain_without_clipping() {
        let quiet = level_stats_for_sine(0.02, 8.0);
        assert!(!quiet.is_clipping());
        assert!(dbfs(quiet.peak * 8.0) < -6.0);
    }

    #[test]
    fn empty_input_levels_are_zero() {
        let stats = InputLevelStats::default();
        assert_eq!(stats.rms(), 0.0);
        assert_eq!(stats.clipped_fraction(), 0.0);
        assert!(!stats.is_clipping());
    }
}
