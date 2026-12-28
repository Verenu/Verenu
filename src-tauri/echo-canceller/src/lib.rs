//! Removes speaker audio from a microphone recording.
//!
//! A partitioned frequency-domain Kalman filter learns the path from the
//! speakers to the microphone and subtracts what it predicts. It only subtracts,
//! so it does not mute the person talking over the echo.
//!
//! An untrained filter lets the first second or so of echo through. When the
//! speakers become audible before a filter exists, the microphone audio is held
//! in memory while enough of it arrives to train on, and is then cleaned with the
//! trained filter from its first sample. With quiet speakers nothing is held.
//!
//! A busy computer loses short pieces of either stream, which moves the echo by
//! that much. The trained filter still fits once it is shifted, so the canceller
//! stays half a second behind and looks ahead for such jumps.
//!
//! The output always has as many samples as the input.

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};
use std::sync::Arc;

pub const REFERENCE_CHANNELS: usize = 2;
/// Covers about 128 ms of echo path.
const PARTITIONS: usize = 12;
const TRAINING_PASSES: usize = 4;
const TRAINING_SECONDS: f64 = 3.0;
/// How far ahead of its output the canceller looks for a jump in the echo's delay.
const LOOKAHEAD_SECONDS: f64 = 0.5;
const HOP_SECONDS: f64 = 0.25;
/// How much earlier or later than the wall clock suggests the echo may arrive.
/// Bluetooth speakers play well after the reference is captured.
const MIN_DELAY_SECONDS: f64 = -0.2;
const MAX_DELAY_SECONDS: f64 = 0.6;
/// The found echo is placed this far into the filter, leaving room for a nearer speaker.
const LEAD_SECONDS: f64 = 0.015;
/// How long microphone audio waits for a late reference before going without it.
const REFERENCE_PATIENCE_SECONDS: f64 = 0.5;
const REFERENCE_GAP_SECONDS: f64 = 0.06;
const RETRAIN_INTERVAL_SECONDS: f64 = 1.0;
const AUDIBLE_PEAK: f32 = 1e-4;
/// Smaller changes in the echo's delay are left to the filter.
const JUMP_SAMPLES: i64 = 8;
/// Correlation peak over its average needed to believe an echo was found.
const DELAY_CONFIDENCE: f32 = 9.0;

#[derive(Clone)]
struct Transform {
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    scratch: Vec<Complex32>,
    size: usize,
}

impl Transform {
    fn new(planner: &mut FftPlanner<f32>, size: usize) -> Self {
        let forward = planner.plan_fft_forward(size);
        let inverse = planner.plan_fft_inverse(size);
        let scratch = forward
            .get_inplace_scratch_len()
            .max(inverse.get_inplace_scratch_len());
        Self {
            forward,
            inverse,
            scratch: vec![Complex32::default(); scratch],
            size,
        }
    }

    fn forward(&mut self, buffer: &mut [Complex32]) {
        self.forward.process_with_scratch(buffer, &mut self.scratch);
    }

    /// Inverse of a real signal's spectrum, of which only the first half is read.
    fn inverse_real(&mut self, buffer: &mut [Complex32]) {
        let half = self.size / 2;
        buffer[0].im = 0.0;
        buffer[half].im = 0.0;
        for bin in 1..half {
            buffer[self.size - bin] = buffer[bin].conj();
        }
        self.inverse.process_with_scratch(buffer, &mut self.scratch);
        let scale = 1.0 / self.size as f32;
        for value in buffer {
            value.re *= scale;
            value.im *= scale;
        }
    }
}

#[derive(Clone)]
struct KalmanFilter {
    transform: Transform,
    block: usize,
    bins: usize,
    newest: usize,
    reference: Vec<Complex32>,
    weights: Vec<Complex32>,
    uncertainty: Vec<f32>,
    previous: Vec<f32>,
    error_power: Vec<f32>,
    estimate: Vec<Complex32>,
    expected: Vec<f32>,
    error: Vec<Complex32>,
    buffer: Vec<Complex32>,
}

impl KalmanFilter {
    const PERSISTENCE: f32 = 0.9998;
    const ERROR_SMOOTHING: f32 = 0.3;

    fn new(planner: &mut FftPlanner<f32>, block: usize) -> Self {
        let bins = block + 1;
        let taps = REFERENCE_CHANNELS * PARTITIONS * bins;
        Self {
            transform: Transform::new(planner, 2 * block),
            block,
            bins,
            newest: 0,
            reference: vec![Complex32::default(); taps],
            weights: vec![Complex32::default(); taps],
            // Later reflections are expected to be weaker.
            uncertainty: (0..taps)
                .map(|tap| 0.02 * (-0.35 * ((tap / bins) % PARTITIONS) as f32).exp() + 1e-5)
                .collect(),
            previous: vec![0.0; REFERENCE_CHANNELS * block],
            error_power: vec![0.0; bins],
            estimate: vec![Complex32::default(); bins],
            expected: vec![0.0; bins],
            error: vec![Complex32::default(); bins],
            buffer: vec![Complex32::default(); 2 * block],
        }
    }

    /// `reference` holds one interleaved block.
    fn push_reference(&mut self, reference: &[f32]) {
        let block = self.block;
        self.newest = (self.newest + PARTITIONS - 1) % PARTITIONS;
        for channel in 0..REFERENCE_CHANNELS {
            let previous = &mut self.previous[channel * block..(channel + 1) * block];
            for i in 0..block {
                let sample = reference[i * REFERENCE_CHANNELS + channel];
                self.buffer[i] = Complex32::new(previous[i], 0.0);
                self.buffer[block + i] = Complex32::new(sample, 0.0);
                previous[i] = sample;
            }
            self.transform.forward(&mut self.buffer);
            let at = (channel * PARTITIONS + self.newest) * self.bins;
            self.reference[at..at + self.bins].copy_from_slice(&self.buffer[..self.bins]);
        }
    }

    fn taps(&self) -> impl Iterator<Item = (usize, usize)> {
        let (newest, bins) = (self.newest, self.bins);
        (0..REFERENCE_CHANNELS).flat_map(move |channel| {
            (0..PARTITIONS).map(move |delay| {
                let at = |partition| (channel * PARTITIONS + partition) * bins;
                (at((newest + delay) % PARTITIONS), at(delay))
            })
        })
    }

    // Plain slices and scalar arithmetic: an unoptimized build has to keep up too.
    fn step(&mut self, reference: &[f32], microphone: &[f32], output: &mut [f32]) {
        self.predict(reference, microphone, output);
        self.learn(output);
    }

    fn predict(&mut self, reference: &[f32], microphone: &[f32], output: &mut [f32]) {
        self.push_reference(reference);
        let (block, bins) = (self.block, self.bins);
        self.estimate.fill(Complex32::default());
        self.expected.fill(0.0);
        for (heard, tap) in self.taps() {
            let reference = &self.reference[heard..heard + bins];
            let weights = &self.weights[tap..tap + bins];
            let uncertainty = &self.uncertainty[tap..tap + bins];
            let estimate = &mut self.estimate[..bins];
            let expected = &mut self.expected[..bins];
            for bin in 0..bins {
                let (x, w) = (reference[bin], weights[bin]);
                estimate[bin].re += x.re * w.re - x.im * w.im;
                estimate[bin].im += x.re * w.im + x.im * w.re;
                expected[bin] += uncertainty[bin] * (x.re * x.re + x.im * x.im);
            }
        }
        self.buffer[..bins].copy_from_slice(&self.estimate);
        self.transform.inverse_real(&mut self.buffer);
        for i in 0..block {
            output[i] = microphone[i] - self.buffer[block + i].re;
        }
    }

    fn learn(&mut self, output: &[f32]) {
        let (block, bins) = (self.block, self.bins);
        for i in 0..block {
            self.buffer[i] = Complex32::default();
            self.buffer[block + i] = Complex32::new(output[i], 0.0);
        }
        self.transform.forward(&mut self.buffer);
        self.error.copy_from_slice(&self.buffer[..bins]);
        for (power, error) in self.error_power.iter_mut().zip(&self.error) {
            *power += (1.0 - Self::ERROR_SMOOTHING) * (error.norm_sqr() - *power);
        }

        for (heard, tap) in self.taps() {
            let reference = &self.reference[heard..heard + bins];
            let weights = &self.weights[tap..tap + bins];
            let uncertainty = &mut self.uncertainty[tap..tap + bins];
            let (expected, error_power) = (&self.expected[..bins], &self.error_power[..bins]);
            let error = &self.error[..bins];
            let update = &mut self.buffer[..bins];
            for bin in 0..bins {
                let (x, e, w) = (reference[bin], error[bin], weights[bin]);
                // Half the frame is zeros, so half the expected error power is seen.
                let gain = uncertainty[bin] / (0.5 * expected[bin] + error_power[bin] + 1e-7);
                update[bin].re = (x.re * e.re + x.im * e.im) * gain;
                update[bin].im = (x.re * e.im - x.im * e.re) * gain;
                let known = 1.0 - 0.25 * gain * (x.re * x.re + x.im * x.im);
                let known = if known > 0.0 { known } else { 0.0 };
                uncertainty[bin] = Self::PERSISTENCE * known * uncertainty[bin]
                    + (1.0 - Self::PERSISTENCE) * (w.re * w.re + w.im * w.im)
                    + 1e-10;
            }
            // Keep the update a causal impulse response one block long.
            self.transform.inverse_real(&mut self.buffer);
            self.buffer[block..].fill(Complex32::default());
            self.transform.forward(&mut self.buffer);
            let (weights, update) = (&mut self.weights[tap..tap + bins], &self.buffer[..bins]);
            for bin in 0..bins {
                weights[bin].re += update[bin].re;
                weights[bin].im += update[bin].im;
            }
        }
    }
}

/// A stream's samples, indexed from its first one, and when that one was captured.
struct Track {
    channels: usize,
    rate: f64,
    first: i64,
    samples: Vec<f32>,
    /// The earliest any chunk's arrival allows. Late chunks do not move it.
    started: Option<f64>,
    lag: Option<Lag>,
}

/// A stream running later than its own start allows.
#[derive(Clone, Copy)]
struct Lag {
    /// The first sample that came late.
    from: i64,
    since: f64,
    least: f64,
}

impl Track {
    fn new(channels: usize, rate: f64) -> Self {
        Self {
            channels,
            rate,
            first: 0,
            samples: Vec::new(),
            started: None,
            lag: None,
        }
    }

    fn end(&self) -> i64 {
        self.first + (self.samples.len() / self.channels) as i64
    }

    fn push(&mut self, samples: &[f32], arrival: f64) {
        self.samples.extend_from_slice(samples);
        let started = arrival - self.end() as f64 / self.rate;
        self.started = Some(self.started.map_or(started, |known| known.min(started)));
    }

    /// Puts silence where samples never arrived, for example while the output
    /// changed. One late burst is not a gap.
    fn close_gap(&mut self, pushed: usize, arrival: f64) {
        let Some(started) = self.started else {
            return;
        };
        let late = arrival - self.end() as f64 / self.rate - started;
        if late < REFERENCE_GAP_SECONDS {
            self.lag = None;
            return;
        }
        let from = self.end() - (pushed / self.channels) as i64;
        let mut lag = self.lag.unwrap_or(Lag {
            from,
            since: arrival,
            least: late,
        });
        lag.least = lag.least.min(late);
        self.lag = Some(lag);
        if arrival - lag.since < 0.25 {
            return;
        }
        self.lag = None;
        let at = (lag.from - self.first).max(0) as usize * self.channels;
        let missing = (lag.least * self.rate) as usize * self.channels;
        self.samples
            .splice(at..at, std::iter::repeat_n(0.0, missing));
    }

    fn discard_before(&mut self, index: i64) {
        let frames = (index - self.first).clamp(0, self.end() - self.first);
        // Moving the rest on every block would cost more than the memory saved.
        if frames as f64 > self.rate {
            self.samples.drain(..frames as usize * self.channels);
            self.first += frames;
        }
    }

    /// Samples outside the track read as silence.
    fn copy(&self, from: i64, output: &mut [f32]) {
        output.fill(0.0);
        let frames = (output.len() / self.channels) as i64;
        let start = from.max(self.first);
        let end = (from + frames).min(self.end());
        if start < end {
            let at = |index: i64, base: i64| (index - base) as usize * self.channels;
            output[at(start, from)..at(end, from)]
                .copy_from_slice(&self.samples[at(start, self.first)..at(end, self.first)]);
        }
    }

    fn audible(&self, from: i64, to: i64) -> bool {
        let at = |index: i64| {
            (index.clamp(self.first, self.end()) - self.first) as usize * self.channels
        };
        from < to
            && self.samples[at(from)..at(to)]
                .iter()
                .any(|s| s.abs() > AUDIBLE_PEAK)
    }
}

#[derive(Clone)]
struct EchoPath {
    filter: KalmanFilter,
    /// Reference index minus microphone index of the strongest echo, and the
    /// same for the start of the filter, which is a little earlier.
    echo: i64,
    shift: i64,
}

pub struct EchoCanceller {
    rate: f64,
    block: usize,
    planner: FftPlanner<f32>,
    microphone: Track,
    reference: Track,
    reference_ended: bool,
    next: i64,
    /// Where the audio waiting for a first filter begins.
    hold: Option<i64>,
    path: Option<EchoPath>,
    /// The path is right up to here.
    aligned: i64,
    /// Where the echo jumps next, and the delay it jumps to.
    jump: Option<(i64, i64)>,
    next_retrain: i64,
    input_power: f32,
    output_power: f32,
    reference_block: Vec<f32>,
    microphone_block: Vec<f32>,
    output_block: Vec<f32>,
}

impl EchoCanceller {
    pub fn new(sample_rate: u32) -> Self {
        let rate = f64::from(sample_rate);
        // About 11 ms at every rate, so the filter covers the same echo path.
        let block = ((512.0 * rate / 48_000.0) as usize)
            .next_power_of_two()
            .max(64);
        Self {
            rate,
            block,
            planner: FftPlanner::new(),
            microphone: Track::new(1, rate),
            reference: Track::new(REFERENCE_CHANNELS, rate),
            reference_ended: false,
            next: 0,
            hold: None,
            path: None,
            aligned: 0,
            jump: None,
            next_retrain: 0,
            input_power: 0.0,
            output_power: 0.0,
            reference_block: vec![0.0; REFERENCE_CHANNELS * block],
            microphone_block: vec![0.0; block],
            output_block: vec![0.0; block],
        }
    }

    /// Interleaved stereo speaker audio. `arrival` is in seconds on any clock
    /// shared with [`Self::push_microphone`].
    pub fn push_reference(&mut self, samples: &[f32], arrival: f64) {
        self.reference.push(samples, arrival);
        self.reference.close_gap(samples.len(), arrival);
    }

    /// No more speaker audio will come. Recording continues without it.
    pub fn end_reference(&mut self) {
        self.reference_ended = true;
    }

    pub fn has_reference(&self) -> bool {
        self.reference.end() > 0
    }

    pub fn microphone_seconds(&self) -> f64 {
        self.microphone.end() as f64 / self.rate
    }

    pub fn push_microphone(&mut self, samples: &[f32], arrival: f64, output: &mut Vec<f32>) {
        self.microphone.push(samples, arrival);
        self.process(false, output);
    }

    pub fn finish(&mut self, output: &mut Vec<f32>) {
        self.process(true, output);
    }

    fn frames(&self, seconds: f64) -> i64 {
        (seconds * self.rate) as i64
    }

    fn process(&mut self, finishing: bool, output: &mut Vec<f32>) {
        while self.next < self.microphone.end() {
            let progressed = if self.path.is_some() {
                self.cancel_block(finishing, output)
            } else if self.hold.is_some() {
                self.train(finishing, output)
            } else {
                self.pass_or_hold(finishing, output)
            };
            if !progressed {
                break;
            }
        }
        let history = self.next - self.frames(TRAINING_SECONDS + 1.0);
        self.microphone.discard_before(history);
        let shift = self.path.as_ref().map(|path| path.echo);
        if let Some(shift) = shift.or_else(|| self.wall_clock_shift()) {
            self.reference
                .discard_before(history + shift - self.frames(MAX_DELAY_SECONDS + 0.5));
        }
    }

    fn waiting(&self) -> i64 {
        self.microphone.end() - self.next
    }

    fn out_of_patience(&self) -> bool {
        self.reference_ended || self.waiting() > self.frames(REFERENCE_PATIENCE_SECONDS)
    }

    fn wall_clock_shift(&self) -> Option<i64> {
        let (microphone, reference) = (self.microphone.started?, self.reference.started?);
        Some(((microphone - reference) * self.rate).round() as i64)
    }

    fn pass(&mut self, frames: i64, output: &mut Vec<f32>) {
        let from = (self.next - self.microphone.first) as usize;
        let frames = frames.min(self.waiting());
        output.extend_from_slice(&self.microphone.samples[from..from + frames as usize]);
        self.next += frames;
    }

    /// Whether speaker audio could be heard in these microphone samples.
    fn echo_possible(&self, from: i64, to: i64) -> bool {
        self.wall_clock_shift().is_some_and(|shift| {
            self.reference.audible(
                from + shift - self.frames(MAX_DELAY_SECONDS + 0.1),
                to + shift - self.frames(MIN_DELAY_SECONDS),
            )
        })
    }

    fn pass_or_hold(&mut self, finishing: bool, output: &mut Vec<f32>) -> bool {
        let block = self.block as i64;
        let end = self.next + block;
        let known = self.wall_clock_shift().is_some_and(|shift| {
            self.reference.end() >= end + shift - self.frames(MIN_DELAY_SECONDS)
        });
        if !finishing && (self.waiting() < block || !(known || self.out_of_patience())) {
            return false;
        }
        if self.echo_possible(self.next, end) {
            self.hold = Some(self.next);
        } else {
            self.pass(block, output);
        }
        true
    }

    fn train(&mut self, finishing: bool, output: &mut Vec<f32>) -> bool {
        let Some(start) = self.hold else { return false };
        let end = self.microphone.end();
        // The newest reference may still be on its way.
        let settled = if finishing {
            end
        } else {
            end - self.frames(HOP_SECONDS)
        };
        if !finishing && settled - start < self.frames(TRAINING_SECONDS) {
            return false;
        }
        self.hold = None;
        self.path = self.learn_path(start, settled);
        if let Some(mut path) = self.path.take() {
            log::debug!("audio: learned the speaker echo");
            self.listen_from(&mut path, start);
            self.path = Some(path);
            self.aligned = start;
            self.next_retrain = settled + self.frames(RETRAIN_INTERVAL_SECONDS);
        } else if finishing {
            self.pass(i64::MAX, output);
        } else {
            // No echo was found, as with headphones. Give up on the oldest audio only.
            self.pass(self.frames(LOOKAHEAD_SECONDS), output);
            if self.echo_possible(self.next, end) {
                self.hold = Some(self.next);
            }
        }
        true
    }

    /// Trains a filter on the part of this audio where the echo keeps one delay.
    fn learn_path(&mut self, from: i64, to: i64) -> Option<EchoPath> {
        let window = self.frames(LOOKAHEAD_SECONDS);
        let hop = self.frames(HOP_SECONDS);
        let mut heard = Vec::new();
        let mut at = from;
        while at + window <= to {
            if let Some(echo) = self.find_echo(at, at + window) {
                heard.push((at, echo));
            }
            at += hop;
        }
        let same = |a: i64, b: i64| (a - b).abs() <= JUMP_SAMPLES;
        let agreeing = |echo: i64| heard.iter().filter(|(_, other)| same(echo, *other)).count();
        let echo = match heard
            .iter()
            .map(|(_, echo)| *echo)
            .max_by_key(|echo| agreeing(*echo))
        {
            Some(echo) => echo,
            None => self.find_echo(from, to)?,
        };
        let block = self.block as i64;
        let elsewhere = |at: i64| {
            heard.iter().any(|(window_at, other)| {
                !same(echo, *other) && at + block > *window_at && at < window_at + window
            })
        };
        let mut blocks: Vec<i64> = (0..(to - from) / block).map(|i| from + i * block).collect();
        if blocks.iter().any(|at| !elsewhere(*at)) {
            blocks.retain(|at| !elsewhere(*at));
        }
        let mut path = EchoPath {
            filter: KalmanFilter::new(&mut self.planner, self.block),
            echo,
            shift: echo + self.frames(LEAD_SECONDS),
        };
        let (mut before, mut after) = (0.0, 0.0);
        for _ in 0..TRAINING_PASSES {
            (before, after) = (0.0, 0.0);
            let mut expected = None;
            for &at in &blocks {
                if expected != Some(at) {
                    self.listen_from(&mut path, at);
                }
                self.load_blocks(at, path.shift);
                path.filter.step(
                    &self.reference_block,
                    &self.microphone_block,
                    &mut self.output_block,
                );
                before += power(&self.microphone_block);
                after += power(&self.output_block);
                expected = Some(at + block);
            }
        }
        // Removing an echo always lowers the power.
        (after < before).then_some(path)
    }

    fn load_blocks(&mut self, at: i64, shift: i64) {
        self.reference.copy(at + shift, &mut self.reference_block);
        self.microphone.copy(at, &mut self.microphone_block);
    }

    /// Loads what the speakers played just before `from`, which is still echoing then.
    fn listen_from(&mut self, path: &mut EchoPath, from: i64) {
        for past in (1..=PARTITIONS as i64).rev() {
            self.reference.copy(
                from + path.shift - past * self.block as i64,
                &mut self.reference_block,
            );
            path.filter.push_reference(&self.reference_block);
        }
    }

    fn cancel_block(&mut self, finishing: bool, output: &mut Vec<f32>) -> bool {
        let block = self.block as i64;
        if let Some((_, echo)) = self.jump.filter(|(at, _)| *at <= self.next) {
            self.jump = None;
            self.move_path(echo);
        }
        if self.next >= self.aligned && !self.align(finishing) {
            return false;
        }
        if let Some((_, echo)) = self.jump.filter(|(at, _)| *at <= self.next) {
            self.jump = None;
            self.aligned = self.next + self.block as i64;
            self.move_path(echo);
        }
        let Some(mut path) = self.path.take() else {
            return true;
        };
        self.load_blocks(self.next, path.shift);
        path.filter.step(
            &self.reference_block,
            &self.microphone_block,
            &mut self.output_block,
        );
        self.path = Some(path);

        let (input, cleaned) = (power(&self.microphone_block), power(&self.output_block));
        self.input_power += 0.02 * (input - self.input_power);
        self.output_power += 0.02 * (cleaned - self.output_power);
        if self.output_power > 2.0 * self.input_power + 1e-9 || !self.output_power.is_finite() {
            // The filter is adding sound. Start over from the untouched recording.
            log::warn!("audio: the echo filter diverged and is being retrained");
            self.path = None;
            (self.input_power, self.output_power) = (0.0, 0.0);
            self.pass(block, output);
            return true;
        }
        let frames = block.min(self.waiting());
        output.extend_from_slice(&self.output_block[..frames as usize]);
        self.next += frames;
        true
    }

    fn move_path(&mut self, echo: i64) {
        if let Some(mut path) = self.path.take() {
            path.shift += echo - path.echo;
            path.echo = echo;
            self.listen_from(&mut path, self.next);
            self.path = Some(path);
        }
    }

    /// Checks the coming audio for a jump in the echo's delay. Returns whether
    /// there is enough audio to tell.
    fn align(&mut self, finishing: bool) -> bool {
        let Some((echo, shift)) = self.path.as_ref().map(|path| (path.echo, path.shift)) else {
            return true;
        };
        let end = self.microphone.end();
        let window = self.frames(LOOKAHEAD_SECONDS);
        let block = self.block as i64;
        let hop = self.frames(HOP_SECONDS) / block * block;
        if !finishing {
            let needed = self.next + window + hop;
            let patience = self.frames(REFERENCE_PATIENCE_SECONDS);
            let reference_pending = !self.reference_ended
                && self.reference.end() < needed + shift + block
                && end < needed + patience;
            if end < needed || reference_pending {
                return false;
            }
        }
        self.aligned = self.next + hop;
        // A window tells what most of it holds. The second one shows a jump
        // that is too late in the first. Short last windows reach back.
        let mut changed = false;
        let mut tried = echo;
        for start in [self.next, self.next + hop] {
            let to = end.min(start + window);
            let Some(heard) = self.find_echo(to - window, to) else {
                continue;
            };
            if heard == tried {
                continue;
            }
            tried = heard;
            if let Some(at) = self.find_jump(heard - echo, end.min(self.next + window + hop)) {
                if at < self.next + hop {
                    self.jump = Some((at, heard));
                    self.aligned = at;
                }
                return true;
            }
            if (heard - echo).abs() > JUMP_SAMPLES {
                changed = true;
            } else if let Some(path) = self.path.as_mut() {
                // Clocks drift apart slowly, which the filter has followed by itself.
                path.echo = heard;
                return true;
            }
        }
        if changed && self.next >= self.next_retrain {
            self.retrain(end.min(self.next + window));
        }
        true
    }

    /// Where before `to` the trained filter begins to fit better when moved by `distance`.
    fn find_jump(&mut self, distance: i64, to: i64) -> Option<i64> {
        let mut stay = self.path.clone()?;
        let mut go = stay.clone();
        go.shift += distance;
        self.listen_from(&mut go, self.next);
        let block = self.block as i64;
        let mut moved = vec![0.0; self.block];
        let mut blocks = Vec::new();
        let mut at = self.next;
        while at + block <= to {
            self.load_blocks(at, go.shift);
            go.filter
                .predict(&self.reference_block, &self.microphone_block, &mut moved);
            self.load_blocks(at, stay.shift);
            stay.filter.predict(
                &self.reference_block,
                &self.microphone_block,
                &mut self.output_block,
            );
            let difference: f32 = self
                .output_block
                .iter()
                .zip(&moved)
                .map(|(a, b)| (a - b) * (a - b))
                .sum();
            blocks.push((at, power(&self.output_block) - power(&moved), difference));
            at += block;
        }
        let (mut gain, mut difference, mut most) = (0.0, 0.0, 0.0);
        let mut best = None;
        for (at, more, apart) in blocks.into_iter().rev() {
            gain += more;
            difference += apart;
            // The gain is about the difference if the echo did move, and as much
            // below zero if it did not, whatever the person is saying.
            if gain > most && gain > 0.5 * difference {
                most = gain;
                best = Some(at);
            }
        }
        best
    }

    /// Follows an echo that changed altogether, as when the output changes.
    fn retrain(&mut self, to: i64) {
        self.next_retrain = self.next + self.frames(RETRAIN_INTERVAL_SECONDS);
        let from = self.next - self.frames(1.5);
        if from < self.microphone.first || !self.echo_possible(from, to) {
            return;
        }
        let Some(mut path) = self.learn_path(from, to) else {
            return;
        };
        // Speech can resemble what is playing, so the new path has to prove itself.
        let block = self.block as i64;
        let Some(mut current) = self.path.clone() else {
            return;
        };
        let mut left = [0.0; 2];
        for (path, left) in [&mut current, &mut path].into_iter().zip(&mut left) {
            self.listen_from(path, self.next);
            let mut at = self.next;
            while at + block <= to {
                self.load_blocks(at, path.shift);
                path.filter.predict(
                    &self.reference_block,
                    &self.microphone_block,
                    &mut self.output_block,
                );
                *left += power(&self.output_block);
                at += block;
            }
        }
        if left[1] < 0.9 * left[0] {
            log::info!("audio: the speaker echo changed; the filter was retrained");
            self.listen_from(&mut path, self.next);
            self.path = Some(path);
        }
    }

    /// The reference index minus the microphone index of the strongest echo, by
    /// phase-only cross-correlation, or `None` when no echo stands out.
    fn find_echo(&mut self, from: i64, to: i64) -> Option<i64> {
        // Lost samples add up, so the clock is only good for finding the first echo.
        let middle = self.frames((MIN_DELAY_SECONDS + MAX_DELAY_SECONDS) / 2.0);
        let shift = match &self.path {
            Some(path) => path.echo + middle,
            None => self.wall_clock_shift()?,
        };
        let length = (to - from).min(self.frames(TRAINING_SECONDS));
        if length < self.frames(0.3) {
            return None;
        }
        let (earliest, latest) = (
            self.frames(MIN_DELAY_SECONDS),
            self.frames(MAX_DELAY_SECONDS),
        );
        let span = (latest - earliest) as usize;
        let mut microphone = vec![0.0; length as usize];
        self.microphone.copy(from, &mut microphone);
        let mut reference = vec![0.0; (length as usize + span) * REFERENCE_CHANNELS];
        self.reference.copy(from + shift - latest, &mut reference);

        let size = (length as usize + span).next_power_of_two();
        let mut transform = Transform::new(&mut self.planner, size);
        let spectrum = |samples: &mut dyn Iterator<Item = f32>, transform: &mut Transform| {
            let mut buffer: Vec<_> = samples.map(|s| Complex32::new(s, 0.0)).collect();
            buffer.resize(size, Complex32::default());
            transform.forward(&mut buffer);
            buffer
        };
        let microphone = spectrum(&mut microphone.into_iter(), &mut transform);
        let mut cross = spectrum(
            &mut reference
                .chunks(REFERENCE_CHANNELS)
                .map(|frame| frame.iter().sum()),
            &mut transform,
        );
        let bin = |hertz: f64| (hertz * size as f64 / self.rate) as usize;
        let speech = bin(100.0)..bin(7000.0).min(size / 2);
        for (index, (cross, microphone)) in cross.iter_mut().zip(&microphone).enumerate() {
            let product = *cross * microphone.conj();
            let magnitude = product.norm();
            *cross = if speech.contains(&index) && magnitude > 1e-12 {
                product / magnitude
            } else {
                Complex32::default()
            };
        }
        transform.inverse_real(&mut cross);
        let correlation = &cross[..span];
        let (peak_at, peak) = correlation
            .iter()
            .map(|value| value.re.abs())
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(&b.1))?;
        let average = (correlation
            .iter()
            .map(|value| value.re * value.re)
            .sum::<f32>()
            / span as f32)
            .sqrt();
        (peak > DELAY_CONFIDENCE * average).then(|| shift - latest + peak_at as i64)
    }
}

fn power(samples: &[f32]) -> f32 {
    samples.iter().map(|sample| sample * sample).sum()
}
