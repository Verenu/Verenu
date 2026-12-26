//! Tests of the `verenu-echo-canceller` crate, kept here so the app's test run covers them.

use verenu_echo_canceller::EchoCanceller;

const RATE: u32 = 48_000;

/// Bursts of low-passed noise, loud for a syllable and quieter between.
fn voice(seed: u32, seconds: f64, level: f32, rate: u32) -> Vec<f32> {
    let mut state = seed;
    let mut smooth = 0.0;
    (0..(seconds * f64::from(rate)) as usize)
        .map(|i| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = (state >> 8) as f32 / (1 << 23) as f32 - 1.0;
            smooth += 0.3 * (noise - smooth);
            let syllable = (i as f32 / rate as f32 * (3.0 + seed as f32 % 3.0) * 6.0).sin();
            smooth * level * (0.55 + 0.45 * syllable)
        })
        .collect()
}

fn stereo(mono: &[f32]) -> Vec<f32> {
    mono.iter().flat_map(|&s| [s, 0.8 * s]).collect()
}

/// A direct path and a few reflections, `delay` milliseconds after playback.
fn echo_of(played: &[f32], delay: f64, rate: u32) -> Vec<f32> {
    let mut echo = vec![0.0; played.len()];
    for (extra, gain) in [
        (0.0, 0.25),
        (3.1, -0.1),
        (7.7, 0.08),
        (19.0, 0.05),
        (41.0, -0.03),
    ] {
        let shift = ((delay + extra) / 1000.0 * f64::from(rate)) as usize;
        for i in shift..played.len() {
            echo[i] += gain * played[i - shift];
        }
    }
    echo
}

fn mix(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(a, b)| a + b).collect()
}

struct Session<'a> {
    rate: u32,
    microphone: &'a [f32],
    reference: &'a [f32],
    /// The reference stream begins this much before the microphone.
    lead: f64,
}

impl Session<'_> {
    /// Feeds both streams in 20 ms chunks as they would arrive. Returns the
    /// output and the most audio that was waiting at any time.
    fn run(&self) -> (Vec<f32>, f64) {
        let rate = f64::from(self.rate);
        let chunk = self.rate as usize / 50;
        let mut canceller = EchoCanceller::new(self.rate);
        let mut output = Vec::new();
        let mut most_held = 0;
        let mut played = 0;
        for (index, microphone) in self.microphone.chunks(chunk).enumerate() {
            let heard = index * chunk + microphone.len();
            let now = self.lead + heard as f64 / rate;
            while played * 2 < self.reference.len() && (played + chunk) as f64 / rate <= now {
                let end = ((played + chunk) * 2).min(self.reference.len());
                played += chunk;
                canceller.push_reference(
                    &self.reference[(played - chunk) * 2..end],
                    played as f64 / rate,
                );
            }
            canceller.push_microphone(microphone, now, &mut output);
            most_held = most_held.max(heard - output.len());
        }
        canceller.finish(&mut output);
        (output, most_held as f64 / rate)
    }
}

fn power(samples: &[f32]) -> f32 {
    samples.iter().map(|s| s * s).sum()
}

/// How many decibels of `echo` are gone from `output`, where `voice` should remain.
fn removed(echo: &[f32], voice: &[f32], output: &[f32], from: f64, to: f64, rate: u32) -> f32 {
    let range = (from * f64::from(rate)) as usize..(to * f64::from(rate)) as usize;
    let left: Vec<f32> = output[range.clone()]
        .iter()
        .zip(&voice[range.clone()])
        .map(|(o, v)| o - v)
        .collect();
    10.0 * (power(&echo[range]) / power(&left)).log10()
}

#[test]
fn the_first_words_have_no_echo() {
    for (rate, seconds) in [(RATE, 3.4), (RATE, 1.2), (44_100, 1.5), (16_000, 1.5)] {
        // Playback was already running when the recording began.
        let played = voice(7, seconds + 0.1, 1.0, rate);
        let lead = (0.1 * f64::from(rate)) as usize;
        let echo = &echo_of(&played, 60.0, rate)[lead..];
        let talking = voice(11, seconds, 0.4, rate);
        let (output, _) = Session {
            rate,
            microphone: &mix(echo, &talking),
            reference: &stereo(&played),
            lead: 0.1,
        }
        .run();
        assert_eq!(output.len(), talking[..].len().min(echo.len()));
        let first = removed(echo, &talking, &output, 0.0, 0.5, rate);
        // A short recording gives the filter less to learn from.
        let least = if seconds > 2.0 { 15.0 } else { 8.0 };
        assert!(
            first > least,
            "{first:.1} dB removed at first, {rate} Hz for {seconds} s"
        );
        let rest = removed(echo, &talking, &output, 0.5, seconds - 0.05, rate);
        assert!(
            rest > least,
            "{rest:.1} dB removed after, {rate} Hz for {seconds} s"
        );
    }
}

#[test]
fn nothing_waits_or_changes_while_the_speakers_are_quiet() {
    let talking = voice(11, 2.0, 0.4, RATE);
    let quiet = vec![0.0; talking.len() * 2];
    let (output, held) = Session {
        rate: RATE,
        microphone: &talking,
        reference: &quiet,
        lead: 0.0,
    }
    .run();
    assert_eq!(output, talking);
    assert!(held < 0.3, "{held} s held");
}

#[test]
fn a_recording_without_speaker_audio_comes_out_untouched() {
    let talking = voice(11, 2.0, 0.4, RATE);
    let (output, held) = Session {
        rate: RATE,
        microphone: &talking,
        reference: &[],
        lead: 0.0,
    }
    .run();
    assert_eq!(output, talking);
    assert!(held < 0.6, "{held} s held");

    let mut canceller = EchoCanceller::new(RATE);
    let mut output = Vec::new();
    canceller.end_reference();
    canceller.push_microphone(&talking[..4_800], 0.1, &mut output);
    assert!(
        output.len() > 4_000,
        "audio waited for a reference that had ended"
    );
}

#[test]
fn headphones_leave_the_voice_untouched() {
    let played = stereo(&voice(7, 3.6, 1.0, RATE));
    let talking = voice(11, 3.6, 0.4, RATE);
    let (output, held) = Session {
        rate: RATE,
        microphone: &talking,
        reference: &played,
        lead: 0.0,
    }
    .run();
    assert_eq!(output.len(), talking.len());
    assert!(held < 4.0, "{held} s held");
    let changed = removed(&talking, &talking, &output, 0.0, 3.6, RATE);
    assert!(changed > 25.0, "the voice was altered: {changed:.1} dB");
}

#[test]
fn losing_the_speaker_audio_midway_keeps_every_sample() {
    let played = voice(7, 4.4, 1.0, RATE);
    let echo = echo_of(&played, 60.0, RATE);
    let reference = stereo(&played[..3 * RATE as usize]);
    let (output, _) = Session {
        rate: RATE,
        microphone: &echo,
        reference: &reference,
        lead: 0.0,
    }
    .run();
    assert_eq!(output.len(), echo.len());
    let silence = vec![0.0; echo.len()];
    assert!(removed(&echo, &silence, &output, 0.5, 2.8, RATE) > 15.0);
    // Past the end the echo is back, but the recording is still there.
    let tail = removed(&echo, &silence, &output, 3.6, 4.4, RATE);
    assert!(tail.abs() < 1.0, "{tail:.1} dB");
}

#[test]
fn follows_an_echo_that_moves_out_of_reach() {
    let played = voice(7, 7.4, 1.0, RATE);
    let (near, far) = (echo_of(&played, 30.0, RATE), echo_of(&played, 230.0, RATE));
    let change = 7 * RATE as usize / 2;
    let echo: Vec<f32> = near[..change]
        .iter()
        .chain(&far[change..])
        .copied()
        .collect();
    let (output, _) = Session {
        rate: RATE,
        microphone: &echo,
        reference: &stereo(&played),
        lead: 0.0,
    }
    .run();
    let silence = vec![0.0; echo.len()];
    let after = removed(&echo, &silence, &output, 6.4, 7.4, RATE);
    assert!(after > 15.0, "{after:.1} dB removed after the change");
}

#[test]
fn lost_microphone_samples_do_not_bring_the_echo_back() {
    // A busy computer drops buffers. Each drop moves the echo by 11 ms.
    let played = voice(7, 6.0, 1.0, RATE);
    let mut echo = echo_of(&played, 60.0, RATE);
    let mut talking = voice(11, 6.0, 0.2, RATE);
    for seconds in [5.1, 3.9, 1.3] {
        let at = (seconds * f64::from(RATE)) as usize;
        echo.drain(at..at + 512);
        talking.drain(at..at + 512);
    }
    let (output, _) = Session {
        rate: RATE,
        microphone: &mix(&echo, &talking),
        reference: &stereo(&played),
        lead: 0.0,
    }
    .run();
    for (from, to) in [(0.0, 1.2), (1.5, 3.8), (4.1, 5.0), (5.3, 5.9)] {
        let gone = removed(&echo, &talking, &output, from, to, RATE);
        assert!(gone > 12.0, "{gone:.1} dB removed from {from} to {to} s");
    }
}

#[test]
fn recovers_after_a_gap_in_the_speaker_audio() {
    // The output changes 3.5 s in. Nothing plays or arrives for 0.4 s.
    let chunk = RATE as usize / 50;
    let gap = 175..195;
    let mut played = voice(7, 6.0, 1.0, RATE);
    played[gap.start * chunk..gap.end * chunk].fill(0.0);
    let echo = echo_of(&played, 30.0, RATE);
    let reference = stereo(&played);
    let mut canceller = EchoCanceller::new(RATE);
    let mut output = Vec::new();
    for (index, microphone) in echo.chunks(chunk).enumerate() {
        let now = (index + 1) as f64 * 0.02;
        if !gap.contains(&index) {
            let from = index * chunk * 2;
            canceller.push_reference(&reference[from..from + microphone.len() * 2], now);
        }
        canceller.push_microphone(microphone, now, &mut output);
    }
    canceller.finish(&mut output);
    let silence = vec![0.0; echo.len()];
    let after = removed(&echo, &silence, &output, 5.3, 6.0, RATE);
    assert!(after > 15.0, "{after:.1} dB removed after the gap");
}
