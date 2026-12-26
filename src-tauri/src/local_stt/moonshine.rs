//! Recovery for Moonshine streaming models that end a transcript before it starts.
//!
//! With silence before the first word, the decoder can pick end-of-text as its
//! first token. `transcribe-rs` returns that as an empty transcript, so real
//! speech is lost. The same audio transcribes once the silence is removed.
//!
//! The models also fail when the last chunk is shorter than one feature frame,
//! so audio is padded to a whole number of frames.

use std::borrow::Cow;

const FRAME: usize = 320; // 20 ms at 16 kHz
const MODEL_FRAME: usize = 80; // `frame_len` in streaming_config.json
const MIN_SPEECH_RMS: f32 = 1e-3;
/// Speech onset is the first frame within 20 dB of the loudest frame.
const ONSET_RATIO: f32 = 0.1;
/// Audio kept before the onset on each retry. More than one is needed because
/// the first-token choice is a near tie that small shifts can flip.
const RETRY_LEAD_IN: [usize; 3] = [0, 1_600, 3_200];

fn speech_onset(samples: &[f32]) -> Option<usize> {
    let rms =
        |frame: &[f32]| (frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32).sqrt();
    let loudest = samples.chunks(FRAME).map(rms).fold(0.0, f32::max);
    if loudest < MIN_SPEECH_RMS {
        return None;
    }
    samples
        .chunks(FRAME)
        .position(|frame| rms(frame) >= loudest * ONSET_RATIO)
        .map(|frame| frame * FRAME)
}

fn pad_to_model_frame(samples: &[f32]) -> Cow<'_, [f32]> {
    if samples.len().is_multiple_of(MODEL_FRAME) {
        return Cow::Borrowed(samples);
    }
    let mut padded = samples.to_vec();
    padded.resize(samples.len().next_multiple_of(MODEL_FRAME), 0.0);
    Cow::Owned(padded)
}

/// Runs `transcribe`, and retries an empty result from the start of speech.
pub(super) fn transcribe_with_retry(
    samples: &[f32],
    mut transcribe: impl FnMut(&[f32]) -> anyhow::Result<String>,
) -> anyhow::Result<String> {
    let samples = pad_to_model_frame(samples);
    let samples = samples.as_ref();
    let text = transcribe(samples)?;
    if !text.trim().is_empty() {
        return Ok(text);
    }
    let Some(onset) = speech_onset(samples) else {
        return Ok(text);
    };
    let mut previous_start = 0;
    for lead_in in RETRY_LEAD_IN {
        let start = onset.saturating_sub(lead_in);
        if start == 0 || start == previous_start {
            continue;
        }
        previous_start = start;
        let text = transcribe(&samples[start..])?;
        if !text.trim().is_empty() {
            log::info!("Moonshine returned no text; a retry without leading silence recovered it");
            return Ok(text);
        }
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speech_after_silence(silence: usize) -> Vec<f32> {
        let mut samples = vec![0.0; silence];
        samples.extend((0..16_000).map(|i| if i % 2 == 0 { 0.2 } else { -0.2 }));
        samples
    }

    #[test]
    fn empty_result_is_retried_without_leading_silence() {
        let samples = speech_after_silence(9_600);
        let mut lengths = Vec::new();
        let text = transcribe_with_retry(&samples, |audio| {
            lengths.push(audio.len());
            Ok(if audio[0] == 0.0 { "" } else { "hello" }.into())
        })
        .unwrap();
        assert_eq!(text, "hello");
        assert_eq!(lengths, [25_600, 16_000]);
    }

    #[test]
    fn retries_keep_some_lead_in_and_then_stop() {
        let mut lengths = Vec::new();
        let text = transcribe_with_retry(&speech_after_silence(9_600), |audio| {
            lengths.push(audio.len());
            Ok(String::new())
        })
        .unwrap();
        assert!(text.is_empty());
        assert_eq!(lengths, [25_600, 16_000, 17_600, 19_200]);
    }

    #[test]
    fn successful_and_silent_audio_run_once() {
        for (samples, reply) in [
            (speech_after_silence(9_600), "hello"),
            (vec![0.0; 16_000], ""),
        ] {
            let mut calls = 0;
            let text = transcribe_with_retry(&samples, |_| {
                calls += 1;
                Ok(reply.into())
            })
            .unwrap();
            assert_eq!((text.as_str(), calls), (reply, 1));
        }
    }

    #[test]
    fn partial_last_frame_is_padded() {
        for (len, expected) in [(38_400, 38_400), (38_401, 38_480), (38_479, 38_480)] {
            let mut seen = 0;
            transcribe_with_retry(&vec![0.2; len], |audio| {
                seen = audio.len();
                Ok("hello".into())
            })
            .unwrap();
            assert_eq!(seen, expected);
        }
    }
}
