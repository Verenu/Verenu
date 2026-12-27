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

/// Last resort for audio that contains speech but came back empty from every
/// attempt. `force` decodes without end-of-text as the first token, so it always
/// produces words, even from noise. Callers must know that speech was detected.
/// Text that only repeats itself is dropped.
pub(super) fn transcribe_forced(
    samples: &[f32],
    force: impl FnOnce(&[f32]) -> anyhow::Result<String>,
) -> anyhow::Result<String> {
    let Some(onset) = speech_onset(samples) else {
        return Ok(String::new());
    };
    let text = force(&pad_to_model_frame(&samples[onset..]))?;
    if is_repetition(&text) {
        log::info!("Moonshine forced first word produced only repetition; treating it as empty");
        return Ok(String::new());
    }
    Ok(text)
}

/// True when most of the text is one unit, such as a word or a phrase, said at
/// least four times in a row. Spacing, case, and punctuation are ignored.
fn is_repetition(text: &str) -> bool {
    const MIN_REPEATS: usize = 4;
    let letters: Vec<char> = text
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    (1..=letters.len() / MIN_REPEATS).any(|unit| {
        let mut run = 0;
        let mut longest = 0;
        for i in unit..letters.len() {
            run = if letters[i] == letters[i - unit] {
                run + 1
            } else {
                0
            };
            longest = longest.max(run);
        }
        let repeated = longest + unit;
        repeated >= unit * MIN_REPEATS && repeated * 2 > letters.len()
    })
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

    #[test]
    fn forced_text_is_kept_unless_it_only_repeats() {
        let forced = |reply: &str| {
            transcribe_forced(&speech_after_silence(0), |_| Ok(reply.into())).unwrap()
        };
        for text in [
            "They are in short talking on the kitchen table.",
            "Yes.",
            "No, no, no.",
            "The boxes and two of them were damaged on one side. Please, please.",
        ] {
            assert_eq!(forced(text), text);
        }
        for junk in [
            "Please. Please. Please. Please.",
            "The the the the the the",
            "Hahahahaha",
            "So I'm going to go, I'm going to go, I'm going to go, I'm going to go, I'm",
        ] {
            assert_eq!(forced(junk), "", "{junk}");
        }
    }

    #[test]
    fn forced_audio_starts_at_speech_and_is_padded() {
        let mut samples = speech_after_silence(9_600);
        samples.push(0.2);
        transcribe_forced(&samples, |audio| {
            assert_eq!(audio.len(), 16_080);
            Ok(String::new())
        })
        .unwrap();
        let silent = transcribe_forced(&[0.0; 16_000], |_| panic!("silence must not be forced"));
        assert_eq!(silent.unwrap(), "");
    }
}
