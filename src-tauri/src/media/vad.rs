use crate::data::store;

#[derive(Debug, Clone, Copy)]
pub struct SpeechDetectionResult {
    pub contains_speech: bool,
}

const FRAME_SAMPLES: usize = 480;
const FRAME_MS: u64 = 30;

const SPEECH_PROBABILITY_THRESHOLD: f32 = 0.3;

const MIN_SPEECH_MS_BASE: u64 = 300;
const MIN_SPEECH_RATIO_BASE: f32 = 0.12;
const MIN_LONGEST_RUN_MS_BASE: u64 = 250;

/// Proof for writing text that a speech model did not find by itself. Key clicks pass
/// the normal check, but only speech keeps scoring this high.
const CLEAR_SPEECH_PROBABILITY: f32 = 0.9;
const MIN_CLEAR_SPEECH_MS: u64 = 300;

fn speech_evidence_passes(
    speech_ms: u64,
    total_ms: u64,
    longest_run_ms: u64,
    min_speech_ms: u64,
    min_speech_ratio: f32,
    min_longest_run_ms: u64,
) -> bool {
    if total_ms == 0 {
        return false;
    }

    let speech_ratio = speech_ms as f32 / total_ms as f32;
    speech_ms >= min_speech_ms
        && (speech_ratio >= min_speech_ratio || longest_run_ms >= min_longest_run_ms)
}

static MODEL_BYTES: &[u8] = include_bytes!("../../assets/silero_vad_v4.onnx");

fn staged_model_path() -> anyhow::Result<std::path::PathBuf> {
    #[cfg(target_os = "android")]
    crate::android::local_ai::ensure_onnx_runtime()?;
    static PATH: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    static STAGE_LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();

    if let Some(path) = PATH.get() {
        return Ok(path.clone());
    }

    let _stage_guard = STAGE_LOCK
        .get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .map_err(|_| anyhow::anyhow!("Silero VAD model staging lock was poisoned"))?;

    if let Some(path) = PATH.get() {
        return Ok(path.clone());
    }

    let stage_dir = crate::app_data_dir().join("runtime");
    std::fs::create_dir_all(&stage_dir)
        .map_err(|e| anyhow::anyhow!("failed to create Silero VAD runtime directory: {e}"))?;
    let path = stage_dir.join("verenu_silero_vad_v4.onnx");
    if !staged_model_matches(&path) {
        let unique_suffix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        let temp_path = stage_dir.join(format!(
            "verenu_silero_vad_v4-{}-{unique_suffix}.onnx.tmp",
            std::process::id()
        ));
        if let Err(error) = std::fs::write(&temp_path, MODEL_BYTES) {
            let _ = std::fs::remove_file(&temp_path);
            return Err(anyhow::anyhow!("failed to stage Silero VAD model: {error}"));
        }
        if !staged_model_matches(&temp_path) {
            let _ = std::fs::remove_file(&temp_path);
            return Err(anyhow::anyhow!(
                "staged Silero VAD model failed integrity verification"
            ));
        }
        if staged_model_matches(&path) {
            let _ = std::fs::remove_file(&temp_path);
        } else {
            if path.exists() {
                if let Err(error) = std::fs::remove_file(&path) {
                    let _ = std::fs::remove_file(&temp_path);
                    return Err(anyhow::anyhow!(
                        "failed to replace staged Silero VAD model: {error}"
                    ));
                }
            }
            if let Err(error) = std::fs::rename(&temp_path, &path) {
                let _ = std::fs::remove_file(&temp_path);
                return Err(anyhow::anyhow!(
                    "failed to publish staged Silero VAD model: {error}"
                ));
            }
        }
        if !staged_model_matches(&path) {
            return Err(anyhow::anyhow!(
                "published Silero VAD model failed integrity verification"
            ));
        }
    }
    let _ = PATH.set(path.clone());
    Ok(path)
}

fn staged_model_matches(path: &std::path::Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    if metadata.len() != MODEL_BYTES.len() as u64 {
        return false;
    }
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    bytes.as_slice() == MODEL_BYTES
}

pub struct LiveSpeechDetector {
    vad: Option<transcribe_rs::vad::SileroVad>,
    frame: Vec<f32>,
    fallback_rms: f32,
    total_ms: u64,
    speech_ms: u64,
    current_run_ms: u64,
    longest_run_ms: u64,
    min_speech_ms: u64,
    min_speech_ratio: f32,
    min_longest_run_ms: u64,
    speech_active: bool,
    speech_confirmed: bool,
}

impl LiveSpeechDetector {
    pub fn new(active_gain: f32) -> Self {
        let vad = match staged_model_path() {
            Ok(path) => {
                match transcribe_rs::vad::SileroVad::new(&path, SPEECH_PROBABILITY_THRESHOLD) {
                    Ok(vad) => Some(vad),
                    Err(error) => {
                        log::warn!("live VAD unavailable, using the RMS fallback: {error}");
                        None
                    }
                }
            }
            Err(error) => {
                log::warn!("live VAD model unavailable, using the RMS fallback: {error}");
                None
            }
        };

        let scale = gain_leniency_scale(active_gain);

        Self {
            vad,
            frame: Vec::with_capacity(FRAME_SAMPLES * 2),
            fallback_rms: live_fallback_rms(active_gain),
            total_ms: 0,
            speech_ms: 0,
            current_run_ms: 0,
            longest_run_ms: 0,
            min_speech_ms: (MIN_SPEECH_MS_BASE as f32 * scale) as u64,
            min_speech_ratio: MIN_SPEECH_RATIO_BASE * scale,
            min_longest_run_ms: (MIN_LONGEST_RUN_MS_BASE as f32 * scale) as u64,
            speech_active: false,
            speech_confirmed: false,
        }
    }

    pub fn push(&mut self, samples_16k: &[f32]) -> bool {
        self.frame.extend_from_slice(samples_16k);
        let mut consumed = 0;
        while self.frame.len() - consumed >= FRAME_SAMPLES {
            let frame = &self.frame[consumed..consumed + FRAME_SAMPLES];

            let detected = {
                let probability = self.vad.as_mut().map(|vad| vad.speech_probability(frame));
                match probability {
                    Some(Ok(probability)) => probability >= SPEECH_PROBABILITY_THRESHOLD,
                    Some(Err(error)) => {
                        log::warn!(
                            "live VAD inference failed, switching to the RMS fallback: {error}"
                        );
                        self.vad = None;
                        crate::media::audio::rms_f32(frame) >= self.fallback_rms
                    }
                    None => crate::media::audio::rms_f32(frame) >= self.fallback_rms,
                }
            };

            self.speech_active = detected && self.vad.is_some();

            consumed += FRAME_SAMPLES;
            self.total_ms += FRAME_MS;
            if detected {
                self.speech_ms += FRAME_MS;
                self.current_run_ms += FRAME_MS;
                self.longest_run_ms = self.longest_run_ms.max(self.current_run_ms);
            } else {
                self.current_run_ms = 0;
            }

            if speech_evidence_passes(
                self.speech_ms,
                self.total_ms,
                self.longest_run_ms,
                self.min_speech_ms,
                self.min_speech_ratio,
                self.min_longest_run_ms,
            ) {
                self.speech_confirmed = true;
            }
        }
        self.frame.drain(..consumed);
        self.speech_confirmed
    }

    /// Its model for the next check, unless it never loaded or failed.
    pub fn into_model(self) -> Option<SpeechModel> {
        let mut vad = self.vad?;
        transcribe_rs::vad::Vad::reset(&mut vad);
        Some(SpeechModel(vad))
    }

    /// Without the speech model `speech_active` stays false, which says nothing.
    pub fn has_model(&self) -> bool {
        self.vad.is_some()
    }

    pub fn speech_active(&self) -> bool {
        self.speech_active
    }

    pub fn processed_frames(&self) -> u64 {
        self.total_ms / FRAME_MS
    }
}

fn live_fallback_rms(active_gain: f32) -> f32 {
    const BASE_RMS: f32 = 0.005;
    let gain = active_gain.clamp(store::MIN_MIC_GAIN, store::MAX_MIC_GAIN);
    if gain <= store::DEFAULT_MIC_GAIN {
        BASE_RMS * gain / store::DEFAULT_MIC_GAIN
    } else {
        BASE_RMS * store::DEFAULT_MIC_GAIN / gain
    }
}

fn gain_leniency_scale(active_gain: f32) -> f32 {
    let gain = active_gain.clamp(store::MIN_MIC_GAIN, store::MAX_MIC_GAIN);
    if gain <= store::DEFAULT_MIC_GAIN {
        1.0
    } else {
        (store::DEFAULT_MIC_GAIN / gain).max(0.4)
    }
}

/// A loaded speech model that remembers nothing it heard. Loading takes most of the time of
/// a check, so the recording hands over the one it used.
pub struct SpeechModel(transcribe_rs::vad::SileroVad);

impl SpeechModel {
    fn load() -> anyhow::Result<Self> {
        // `scan_for_speech` compares the probabilities itself, so this threshold is not used.
        transcribe_rs::vad::SileroVad::new(&staged_model_path()?, SPEECH_PROBABILITY_THRESHOLD)
            .map(Self)
            .map_err(|e| anyhow::anyhow!("failed to load Silero VAD model: {e}"))
    }
}

/// Loads the speech model if there is none to reuse.
pub fn analyze_speech_with_sensitivity(
    model: Option<SpeechModel>,
    samples_16k: &[f32],
    active_gain: f32,
    sensitivity_level: u8,
) -> anyhow::Result<SpeechDetectionResult> {
    let SpeechModel(mut vad) = model.map_or_else(SpeechModel::load, Ok)?;

    scan_for_speech(samples_16k, active_gain, sensitivity_level, |frame| {
        vad.speech_probability(frame)
            .map_err(|e| anyhow::anyhow!("Silero VAD inference failed: {e}"))
    })
}

/// Stricter than the check that starts transcription, and never relaxed for mic gain
/// or repeated attempts.
pub fn has_clear_speech(samples_16k: &[f32]) -> anyhow::Result<bool> {
    let mut vad =
        transcribe_rs::vad::SileroVad::new(&staged_model_path()?, CLEAR_SPEECH_PROBABILITY)
            .map_err(|e| anyhow::anyhow!("failed to load Silero VAD model: {e}"))?;
    scan_for_clear_speech(samples_16k, |frame| {
        vad.speech_probability(frame)
            .map_err(|e| anyhow::anyhow!("Silero VAD inference failed: {e}"))
    })
}

#[allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]
fn scan_for_clear_speech(
    samples_16k: &[f32],
    mut speech_probability: impl FnMut(&[f32]) -> anyhow::Result<f32>,
) -> anyhow::Result<bool> {
    let mut clear_ms = 0;
    for frame in samples_16k.chunks_exact(FRAME_SAMPLES) {
        if speech_probability(frame)? >= CLEAR_SPEECH_PROBABILITY {
            clear_ms += FRAME_MS;
            if clear_ms >= MIN_CLEAR_SPEECH_MS {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn speech_probability_threshold(sensitivity_level: u8) -> f32 {
    let adaptive_scale = crate::pipeline::adaptive_sensitivity_scale(sensitivity_level);
    (SPEECH_PROBABILITY_THRESHOLD * adaptive_scale).max(0.16)
}

/// Stops at the first frame that proves speech. The user waits for this scan
/// before transcription starts, and later frames cannot undo an accept: the clip
/// length is fixed, while speech time and the longest run only grow.
#[allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]
fn scan_for_speech(
    samples_16k: &[f32],
    active_gain: f32,
    sensitivity_level: u8,
    mut speech_probability: impl FnMut(&[f32]) -> anyhow::Result<f32>,
) -> anyhow::Result<SpeechDetectionResult> {
    let probability_threshold = speech_probability_threshold(sensitivity_level);
    let scale = gain_leniency_scale(active_gain)
        * crate::pipeline::adaptive_sensitivity_scale(sensitivity_level);
    let min_speech_ms = (MIN_SPEECH_MS_BASE as f32 * scale) as u64;
    let min_ratio = MIN_SPEECH_RATIO_BASE * scale;
    let min_longest_run_ms = (MIN_LONGEST_RUN_MS_BASE as f32 * scale) as u64;

    let frames = samples_16k.chunks_exact(FRAME_SAMPLES);
    let total_ms = frames.len() as u64 * FRAME_MS;
    let mut speech_ms: u64 = 0;
    let mut longest_run_ms: u64 = 0;
    let mut current_run_ms: u64 = 0;

    for frame in frames {
        if speech_probability(frame)? >= probability_threshold {
            speech_ms += FRAME_MS;
            current_run_ms += FRAME_MS;
            longest_run_ms = longest_run_ms.max(current_run_ms);
        } else {
            current_run_ms = 0;
        }
        if speech_evidence_passes(
            speech_ms,
            total_ms,
            longest_run_ms,
            min_speech_ms,
            min_ratio,
            min_longest_run_ms,
        ) {
            return Ok(SpeechDetectionResult {
                contains_speech: true,
            });
        }
    }

    Ok(SpeechDetectionResult {
        contains_speech: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_detector_keeps_observing_frames_after_speech_is_confirmed() {
        let mut detector = LiveSpeechDetector::new(store::DEFAULT_MIC_GAIN);
        detector.vad = None;
        assert!(detector.push(&vec![0.1; FRAME_SAMPLES * 10]));
        assert!(!detector.speech_active());
        detector.push(&vec![0.0; FRAME_SAMPLES * 10]);
        assert_eq!(detector.total_ms, FRAME_MS * 20);
    }

    #[test]
    fn live_fallback_preserves_partial_frames_across_batches() {
        let mut detector = LiveSpeechDetector::new(store::DEFAULT_MIC_GAIN);
        detector.vad = None;
        assert!(!detector.push(&vec![0.0; FRAME_SAMPLES * 100 + 137]));
        assert_eq!(detector.total_ms, FRAME_MS * 100);
        assert_eq!(detector.frame.len(), 137);
        assert!(!detector.push(&vec![0.0; FRAME_SAMPLES - 137]));
        assert_eq!(detector.total_ms, FRAME_MS * 101);
        assert!(detector.frame.is_empty());
    }

    #[test]
    fn live_fallback_processes_all_frames_when_speech_latches() {
        let mut detector = LiveSpeechDetector::new(store::DEFAULT_MIC_GAIN);
        detector.vad = None;
        let samples = vec![1.0; FRAME_SAMPLES * 20 + 137];
        assert!(detector.push(&samples));
        assert_eq!(detector.frame, samples[FRAME_SAMPLES * 20..]);
        assert_eq!(detector.total_ms, FRAME_MS * 20);
    }

    #[test]
    fn gain_leniency_scale_is_neutral_at_default_gain() {
        assert_eq!(gain_leniency_scale(store::DEFAULT_MIC_GAIN), 1.0);
    }

    #[test]
    fn gain_leniency_scale_relaxes_thresholds_for_boosted_gain() {
        let scale = gain_leniency_scale(store::MAX_MIC_GAIN);
        assert!(scale < 1.0);
        assert!(scale >= 0.4);
    }

    #[test]
    fn minimum_gain_uses_unscaled_thresholds() {
        assert_eq!(gain_leniency_scale(1.0), 1.0);
    }

    #[test]
    fn analyze_speech_on_digital_silence_finds_no_speech() {
        let silence = vec![0.0f32; 16_000];
        let result = analyze_speech_with_sensitivity(None, &silence, store::DEFAULT_MIC_GAIN, 0)
            .expect("model should load and run on staged path");
        assert!(!result.contains_speech);
    }

    #[test]
    fn clicks_that_pass_the_normal_check_are_not_clear_speech() {
        // 5 ms noise bursts, nine a second, like fast typing.
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let clicks: Vec<f32> = (0..5 * 16_000)
            .map(|i| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let noise = (state >> 40) as f32 / (1u64 << 23) as f32 - 1.0;
                if i % 1_760 < 80 {
                    noise * 0.175
                } else {
                    0.0
                }
            })
            .collect();
        let normal = analyze_speech_with_sensitivity(None, &clicks, store::DEFAULT_MIC_GAIN, 0)
            .expect("normal check");
        assert!(
            normal.contains_speech,
            "clicks must exercise the stricter check"
        );
        assert!(!has_clear_speech(&clicks).expect("clear speech check"));
        assert!(!has_clear_speech(&vec![0.0; 16_000]).expect("clear speech check"));
    }

    #[test]
    #[allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]
    fn recorded_speech_is_clear_speech() {
        let wav = include_bytes!("../../../resources/model-speed-sample.wav");
        let speech: Vec<f32> = hound::WavReader::new(wav.as_slice())
            .expect("sample")
            .samples::<i16>()
            .map(|sample| f32::from(sample.expect("sample")) / 32_768.0)
            .collect();
        assert!(has_clear_speech(&speech).expect("clear speech check"));

        // The model of a recording starts over, as if it had heard nothing.
        let mut recording = LiveSpeechDetector::new(store::DEFAULT_MIC_GAIN);
        recording.push(&speech);
        let SpeechModel(mut reused) = recording.into_model().expect("model");
        let SpeechModel(mut fresh) = SpeechModel::load().expect("model");
        for frame in speech.chunks_exact(FRAME_SAMPLES) {
            assert_eq!(reused.speech_probability(frame).unwrap(), fresh.speech_probability(frame).unwrap());
        }
    }

    #[test]
    fn clear_speech_needs_enough_high_scoring_frames() {
        let scan = |clear_frames: usize, score: f32| {
            let mut frame = 0;
            scan_for_clear_speech(&vec![0.0; FRAME_SAMPLES * 100], |_| {
                frame += 1;
                Ok(if frame <= clear_frames { score } else { 0.5 })
            })
            .expect("scan")
        };
        assert!(scan(10, 0.9));
        assert!(!scan(9, 1.0));
        assert!(!scan(100, 0.89));
    }

    const GAINS: [f32; 4] = [1.0, store::DEFAULT_MIC_GAIN, 5.0, store::MAX_MIC_GAIN];
    const SENSITIVITY_LEVELS: std::ops::RangeInclusive<u8> = 0..=4;

    /// The verdict from every frame of the clip, without stopping early.
    fn full_scan_verdict(probabilities: &[f32], active_gain: f32, level: u8) -> bool {
        let threshold = speech_probability_threshold(level);
        let scale =
            gain_leniency_scale(active_gain) * crate::pipeline::adaptive_sensitivity_scale(level);
        let speech: Vec<bool> = probabilities.iter().map(|&p| p >= threshold).collect();
        let speech_frames = speech.iter().filter(|&&s| s).count() as u64;
        let longest_run = speech
            .split(|&s| !s)
            .map(<[bool]>::len)
            .max()
            .unwrap_or_default() as u64;
        speech_evidence_passes(
            speech_frames * FRAME_MS,
            probabilities.len() as u64 * FRAME_MS,
            longest_run * FRAME_MS,
            (MIN_SPEECH_MS_BASE as f32 * scale) as u64,
            MIN_SPEECH_RATIO_BASE * scale,
            (MIN_LONGEST_RUN_MS_BASE as f32 * scale) as u64,
        )
    }

    /// Scans a clip with the given per-frame probabilities; returns the verdict
    /// and how many frames were inferred.
    fn scan_probabilities(probabilities: &[f32], active_gain: f32, level: u8) -> (bool, usize) {
        let samples = vec![0.0; probabilities.len() * FRAME_SAMPLES];
        let mut inferred = 0;
        let result = scan_for_speech(&samples, active_gain, level, |_| {
            inferred += 1;
            Ok(probabilities[inferred - 1])
        })
        .expect("scan");
        (result.contains_speech, inferred)
    }

    fn assert_matches_full_scan(probabilities: &[f32]) {
        for gain in GAINS {
            for level in SENSITIVITY_LEVELS {
                assert_eq!(
                    scan_probabilities(probabilities, gain, level).0,
                    full_scan_verdict(probabilities, gain, level),
                    "gain={gain} level={level} probabilities={probabilities:?}"
                );
            }
        }
    }

    #[test]
    fn early_exit_matches_full_scan_for_every_short_speech_pattern() {
        for frames in 0..=12 {
            for pattern in 0u32..1 << frames {
                let probabilities: Vec<f32> =
                    (0..frames).map(|i| (pattern >> i & 1) as f32).collect();
                assert_matches_full_scan(&probabilities);
            }
        }
    }

    #[test]
    fn early_exit_matches_full_scan_for_random_probabilities() {
        // xorshift with a fixed seed, so a failure repeats.
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        let mut random = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 40) as f32 / (1u64 << 24) as f32
        };
        let (mut accepted, mut rejected) = (0, 0);
        for _ in 0..2_000 {
            let frames = (random() * 400.0) as usize;
            // Mostly quiet to mostly speech, in runs of varying length.
            let speech_share = random() * random();
            let run_change = random();
            let mut speaking = false;
            let probabilities: Vec<f32> = (0..frames)
                .map(|_| {
                    if random() < run_change {
                        speaking = random() < speech_share;
                    }
                    if speaking {
                        0.1 + random() * 0.9
                    } else {
                        random() * 0.2
                    }
                })
                .collect();
            assert_matches_full_scan(&probabilities);
            if full_scan_verdict(&probabilities, store::DEFAULT_MIC_GAIN, 0) {
                accepted += 1;
            } else {
                rejected += 1;
            }
        }
        assert!(accepted > 200 && rejected > 200, "{accepted} / {rejected}");
    }

    #[test]
    fn scan_cost_does_not_grow_with_the_length_of_a_spoken_clip() {
        let fifteen_minutes = 15 * 60 * 1_000 / FRAME_MS as usize;
        let speech = vec![0.9; fifteen_minutes];
        assert_eq!(
            scan_probabilities(&speech, store::DEFAULT_MIC_GAIN, 0),
            (true, 10)
        );

        // Two-frame bursts never make a long run, so this passes on ratio alone.
        let bursts: Vec<f32> = (0..1_000).map(|i| f32::from(i % 4 < 2)).collect();
        assert_eq!(
            scan_probabilities(&bursts, store::DEFAULT_MIC_GAIN, 0),
            (true, 238)
        );

        // A rejection still needs every frame.
        let silence = vec![0.0; 1_000];
        assert_eq!(
            scan_probabilities(&silence, store::DEFAULT_MIC_GAIN, 0),
            (false, 1_000)
        );
    }

    #[test]
    fn inference_errors_surface_only_before_the_verdict_is_known() {
        let scan_failing_at = |failing_frame: usize| {
            let mut frame = 0;
            scan_for_speech(
                &vec![0.0; FRAME_SAMPLES * 100],
                store::DEFAULT_MIC_GAIN,
                0,
                |_| {
                    frame += 1;
                    anyhow::ensure!(frame != failing_frame, "inference failed");
                    Ok(0.9)
                },
            )
        };
        assert!(scan_failing_at(10).is_err());
        assert!(
            scan_failing_at(11)
                .expect("already accepted")
                .contains_speech
        );
    }

    #[test]
    fn early_exit_matches_full_scan_on_recorded_speech() {
        let wav = include_bytes!("../../../resources/model-speed-sample.wav");
        let mut reader = hound::WavReader::new(&wav[..]).expect("fixture WAV");
        assert_eq!(reader.spec().sample_rate, 16_000);
        let speech: Vec<f32> = reader
            .samples::<i16>()
            .map(|sample| f32::from(sample.expect("fixture sample")) / 32_768.0)
            .collect();
        let scaled = |factor: f32| speech.iter().map(|s| s * factor).collect::<Vec<_>>();
        let silence = |seconds: usize| vec![0.0; 16_000 * seconds];
        let mut noise_state = 1u32;
        let noise: Vec<f32> = (0..16_000 * 3)
            .map(|_| {
                noise_state = noise_state
                    .wrapping_mul(1_664_525)
                    .wrapping_add(1_013_904_223);
                (noise_state >> 16) as f32 / 32_768.0 * 0.1 - 0.1
            })
            .collect();
        let short_bursts: Vec<f32> = speech
            .chunks_exact(16_000)
            .flat_map(|second| [&second[..1_600], &[0.0; 14_400]].concat())
            .collect();
        let clips = [
            ("speech", speech.clone()),
            ("quiet speech", scaled(0.02)),
            ("very quiet speech", scaled(0.001)),
            (
                "speech at the end",
                [silence(8), speech[..32_000].to_vec()].concat(),
            ),
            ("short bursts", short_bursts),
            ("noise", noise),
            ("silence", silence(2)),
            ("empty", Vec::new()),
            ("shorter than a frame", speech[..FRAME_SAMPLES - 1].to_vec()),
        ];

        let model_path = staged_model_path().expect("staged model");
        for (name, samples) in &clips {
            let mut vad =
                transcribe_rs::vad::SileroVad::new(&model_path, SPEECH_PROBABILITY_THRESHOLD)
                    .expect("model");
            let probabilities: Vec<f32> = samples
                .chunks_exact(FRAME_SAMPLES)
                .map(|frame| vad.speech_probability(frame).expect("inference"))
                .collect();
            assert_matches_full_scan(&probabilities);
            for (gain, level) in [(store::DEFAULT_MIC_GAIN, 0), (store::MAX_MIC_GAIN, 4)] {
                assert_eq!(
                    analyze_speech_with_sensitivity(None, samples, gain, level)
                        .expect("scan")
                        .contains_speech,
                    full_scan_verdict(&probabilities, gain, level),
                    "{name} gain={gain} level={level}"
                );
            }
            if *name == "speech" {
                let (accepted, inferred) =
                    scan_probabilities(&probabilities, store::DEFAULT_MIC_GAIN, 0);
                assert!(accepted);
                assert!(
                    inferred * 4 < probabilities.len(),
                    "inferred {inferred} frames"
                );
            }
        }
    }
}
