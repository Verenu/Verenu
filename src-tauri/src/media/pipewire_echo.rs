//! What the speakers are playing, as the reference for echo cancellation.
//!
//! `pw-record` reads the monitor of the default output and follows it when it
//! changes. The microphone is not involved, so any microphone can be used and a
//! failure here never stops a recording. No node outlives a dictation. The child
//! is killed when the recording ends, and the kernel kills it if Verenu dies.

use std::collections::VecDeque;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use verenu_echo_canceller::{EchoCanceller, REFERENCE_CHANNELS};

/// Why a dictation was recorded without echo cancellation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoProblem {
    ToolMissing,
    NoSpeakerAudio,
    SpeakerAudioLost,
}

impl EchoProblem {
    pub fn message(self) -> &'static str {
        match self {
            Self::ToolMissing => "Echo cancellation is not running because pw-record is not installed. Install your distribution's PipeWire tools. Dictation still works without it.",
            Self::NoSpeakerAudio => "Echo cancellation did not run for the last dictation because PipeWire gave Verenu no speaker audio. Check that an output device is connected. The dictation was recorded without it.",
            Self::SpeakerAudioLost => "Echo cancellation stopped partway through the last dictation because Verenu lost the speaker audio. The rest was recorded without it.",
        }
    }
}

static LAST_PROBLEM: Mutex<Option<EchoProblem>> = Mutex::new(None);

/// Remembers how the latest dictation went. Returns whether that changed.
pub fn record_outcome(outcome: Result<(), EchoProblem>) -> bool {
    std::mem::replace(&mut *lock(&LAST_PROBLEM), outcome.err()) != outcome.err()
}

/// What stops echo cancellation from working, as far as is known without recording.
pub fn current_problem() -> Option<EchoProblem> {
    if tool_is_installed() {
        lock(&LAST_PROBLEM).filter(|problem| *problem != EchoProblem::ToolMissing)
    } else {
        Some(EchoProblem::ToolMissing)
    }
}

pub(super) enum SpeakerAudio {
    Samples(Vec<f32>, Instant),
    Ended(EchoProblem),
}

pub(super) struct SpeakerCapture {
    audio: mpsc::Receiver<SpeakerAudio>,
    child: Arc<Mutex<Option<Child>>>,
    stopped: Arc<Mutex<bool>>,
    reader: Option<std::thread::JoinHandle<()>>,
}

/// Several seconds of audio. If the recording falls further behind, or its
/// microphone stalls, echo cancellation ends instead of using ever more memory.
const SPEAKER_QUEUE_CHUNKS: usize = 1024;

fn tool_is_installed() -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join("pw-record").is_file()))
}

fn spawn(sample_rate: u32) -> std::io::Result<Child> {
    let mut command = Command::new("pw-record");
    command
        .args([
            "--properties",
            "{ stream.capture.sink = true node.name = verenu.speakers }",
        ])
        .args(["--rate", &sample_rate.to_string()])
        .args(["--channels", &REFERENCE_CHANNELS.to_string()])
        .args(["--format", "f32", "--latency", "20ms", "--raw", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // SAFETY: prctl is async-signal-safe and touches no memory of this process.
    unsafe {
        command.pre_exec(|| {
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    command.spawn()
}

impl SpeakerCapture {
    /// Returns at once. Problems arrive through [`Self::receive`].
    pub(super) fn start(sample_rate: u32) -> Self {
        let (sender, audio) = mpsc::sync_channel(SPEAKER_QUEUE_CHUNKS);
        let child = Arc::new(Mutex::new(None));
        let stopped = Arc::new(Mutex::new(false));
        let (reader_child, reader_stopped) = (Arc::clone(&child), Arc::clone(&stopped));
        // The kill-on-parent-death signal follows the thread that spawned the
        // child, so that thread stays with it until the end.
        let reader = std::thread::spawn(move || {
            let mut output = {
                let stopped = lock(&reader_stopped);
                if *stopped {
                    return;
                }
                match spawn(sample_rate) {
                    Ok(mut process) => {
                        let output = process.stdout.take().expect("piped stdout");
                        *lock(&reader_child) = Some(process);
                        output
                    }
                    Err(error) => {
                        log::warn!(
                            "audio: could not start pw-record for echo cancellation: {error}"
                        );
                        let problem = if error.kind() == std::io::ErrorKind::NotFound {
                            EchoProblem::ToolMissing
                        } else {
                            EchoProblem::NoSpeakerAudio
                        };
                        let _ = sender.try_send(SpeakerAudio::Ended(problem));
                        return;
                    }
                }
            };
            const FRAME_BYTES: usize = REFERENCE_CHANNELS * 4;
            let mut bytes = [0u8; 16 * 1024];
            let mut filled = 0;
            let mut heard = false;
            loop {
                match output.read(&mut bytes[filled..]) {
                    Ok(0) => break,
                    Ok(read) => {
                        let arrival = Instant::now();
                        filled += read;
                        let whole = filled - filled % FRAME_BYTES;
                        if whole == 0 {
                            continue;
                        }
                        let samples = bytes[..whole]
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|sample| f32::from_le_bytes(*sample))
                            .map(|sample| if sample.is_finite() { sample } else { 0.0 })
                            .collect();
                        bytes.copy_within(whole..filled, 0);
                        filled -= whole;
                        heard = true;
                        if sender
                            .try_send(SpeakerAudio::Samples(samples, arrival))
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            // Never blocks, because dropping the capture waits for this thread.
            let _ = sender.try_send(SpeakerAudio::Ended(if heard {
                EchoProblem::SpeakerAudioLost
            } else {
                EchoProblem::NoSpeakerAudio
            }));
            stop_child(&reader_child);
        });
        Self {
            audio,
            child,
            stopped,
            reader: Some(reader),
        }
    }

    pub(super) fn receive(&self) -> Option<SpeakerAudio> {
        match self.audio.try_recv() {
            Ok(audio) => Some(audio),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                Some(SpeakerAudio::Ended(EchoProblem::SpeakerAudioLost))
            }
        }
    }
}

impl Drop for SpeakerCapture {
    fn drop(&mut self) {
        // Held while spawning, so a child is either visible here or never started.
        *lock(&self.stopped) = true;
        stop_child(&self.child);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// Cleans microphone audio on the recording's worker thread.
pub(super) struct EchoRemoval {
    speakers: Option<SpeakerCapture>,
    canceller: EchoCanceller,
    clock: Instant,
    last_speaker_audio: Instant,
    cleaned: Vec<f32>,
    ready: VecDeque<f32>,
    /// What the microphone heard, for the samples in `ready` and those still held.
    heard: VecDeque<f32>,
    remainder: Remainder,
    finished: bool,
    problem: Arc<OnceLock<EchoProblem>>,
}

/// PipeWire normally delivers within a tenth of a second, even in silence.
const SPEAKER_START_SECONDS: f64 = 2.0;
/// Without any output, pw-record keeps running but delivers nothing. Moving to
/// another output takes less than this.
const SPEAKER_STALL: Duration = Duration::from_secs(2);

impl EchoRemoval {
    pub(super) fn new(
        speakers: SpeakerCapture,
        sample_rate: u32,
        problem: Arc<OnceLock<EchoProblem>>,
    ) -> Self {
        Self {
            speakers: Some(speakers),
            canceller: EchoCanceller::new(sample_rate),
            clock: Instant::now(),
            last_speaker_audio: Instant::now(),
            cleaned: Vec::new(),
            ready: VecDeque::new(),
            heard: VecDeque::new(),
            remainder: Remainder::new(sample_rate),
            finished: false,
            problem,
        }
    }

    pub(super) fn push(&mut self, microphone: &[f32]) {
        self.receive_speakers();
        if microphone.is_empty() || self.finished {
            return;
        }
        let arrival = self.clock.elapsed().as_secs_f64();
        self.heard.extend(microphone);
        self.canceller
            .push_microphone(microphone, arrival, &mut self.cleaned);
        self.ready.extend(self.cleaned.drain(..));
        if !self.canceller.has_reference()
            && self.canceller.microphone_seconds() > SPEAKER_START_SECONDS
        {
            self.fail(EchoProblem::NoSpeakerAudio);
        }
        if self.canceller.has_reference() && self.last_speaker_audio.elapsed() > SPEAKER_STALL {
            self.fail(EchoProblem::SpeakerAudioLost);
        }
    }

    fn receive_speakers(&mut self) {
        while let Some(audio) = self.speakers.as_ref().and_then(SpeakerCapture::receive) {
            match audio {
                SpeakerAudio::Samples(samples, arrival) => {
                    self.last_speaker_audio = arrival;
                    let arrival = arrival.saturating_duration_since(self.clock).as_secs_f64()
                        - self.clock.saturating_duration_since(arrival).as_secs_f64();
                    self.canceller.push_reference(&samples, arrival);
                }
                SpeakerAudio::Ended(problem) => self.fail(problem),
            }
        }
    }

    fn fail(&mut self, problem: EchoProblem) {
        if self.speakers.take().is_some() {
            log::warn!("audio: recording without echo cancellation: {problem:?}");
            let _ = self.problem.set(problem);
            self.canceller.end_reference();
        }
    }

    /// The microphone has stopped. Everything still held becomes ready.
    pub(super) fn finish(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        self.receive_speakers();
        if !self.canceller.has_reference() && self.canceller.microphone_seconds() > 0.5 {
            self.fail(EchoProblem::NoSpeakerAudio);
        }
        self.speakers = None;
        self.canceller.finish(&mut self.cleaned);
        self.ready.extend(self.cleaned.drain(..));
    }

    pub(super) fn take(&mut self, count: usize, output: &mut Vec<f32>) {
        for _ in 0..count.min(self.ready.len()) {
            let (Some(cleaned), Some(heard)) = (self.ready.pop_front(), self.heard.pop_front())
            else {
                break;
            };
            self.remainder.push(heard, cleaned);
            output.push(cleaned);
        }
    }

    /// Whether the audio last taken holds only traces of echo. They can still
    /// sound like speech, so they must not be amplified like it.
    pub(super) fn only_traces_left(&self) -> bool {
        self.remainder.is_trace()
    }

    pub(super) fn is_finished(&self) -> bool {
        self.finished && self.ready.is_empty()
    }
}

/// Compares the power before and after over about the last 100 ms.
struct Remainder {
    heard: f32,
    cleaned: f32,
    smoothing: f32,
}

impl Remainder {
    fn new(sample_rate: u32) -> Self {
        Self {
            heard: 0.0,
            cleaned: 0.0,
            smoothing: 10.0 / sample_rate as f32,
        }
    }

    fn push(&mut self, heard: f32, cleaned: f32) {
        self.heard += self.smoothing * (heard * heard - self.heard);
        self.cleaned += self.smoothing * (cleaned * cleaned - self.cleaned);
    }

    /// 12 dB. Speech that far below the echo keeps the microphone's normal gain.
    fn is_trace(&self) -> bool {
        self.cleaned * 16.0 < self.heard
    }
}

fn stop_child(child: &Mutex<Option<Child>>) {
    if let Some(mut child) = lock(child).take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_removed_echo_counts_as_a_trace() {
        let mut remainder = Remainder::new(48_000);
        let mut feed = |heard: f32, cleaned: f32| {
            for i in 0..14_400 {
                let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
                remainder.push(sign * heard, sign * cleaned);
            }
            remainder.is_trace()
        };
        assert!(!feed(0.05, 0.05), "speech with quiet speakers");
        assert!(feed(0.05, 0.004), "echo with nobody talking");
        assert!(!feed(0.07, 0.05), "speech over the echo");
        assert!(!feed(0.0, 0.0), "silence");
    }

    #[test]
    fn speaker_audio_that_stops_is_reported_and_the_recording_kept() {
        for stalled in [true, false] {
            let (sender, audio) = mpsc::sync_channel(4);
            let problem = Arc::new(OnceLock::new());
            let speakers = SpeakerCapture {
                audio,
                child: Arc::default(),
                stopped: Arc::default(),
                reader: None,
            };
            let mut echo = EchoRemoval::new(speakers, 48_000, Arc::clone(&problem));
            sender
                .send(SpeakerAudio::Samples(vec![0.0; 1_920], Instant::now()))
                .unwrap();
            echo.push(&[0.1; 960]);
            assert_eq!(problem.get(), None);
            if stalled {
                echo.last_speaker_audio -= SPEAKER_STALL * 2;
            } else {
                drop(sender);
            }
            echo.push(&[0.1; 960]);
            assert_eq!(problem.get(), Some(&EchoProblem::SpeakerAudioLost));
            assert!(echo.speakers.is_none(), "the capture must be released");
            echo.finish();
            let mut kept = Vec::new();
            echo.take(usize::MAX, &mut kept);
            assert_eq!(kept, vec![0.1; 1_920]);
        }
    }

    #[test]
    fn a_problem_is_new_only_once() {
        assert!(record_outcome(Err(EchoProblem::NoSpeakerAudio)));
        assert!(!record_outcome(Err(EchoProblem::NoSpeakerAudio)));
        assert!(record_outcome(Err(EchoProblem::SpeakerAudioLost)));
        assert!(record_outcome(Ok(())));
        assert!(!record_outcome(Ok(())));
    }
}
