use rodio::buffer::SamplesBuffer;
use std::f32::consts::{PI, TAU};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::sync::OnceLock;

use crate::system::volume::MuteOutcome;

#[derive(Clone, Copy)]
pub enum SoundCue {
    Start,
    Stop,
    Error,
    Cancel,
}

const SAMPLE_RATE: u32 = 44_100;
const ATTACK_MS: f32 = 6.0;
const RELEASE_MS: f32 = 60.0;
const AMPLITUDE: f32 = 0.30;

pub const START_CUE_NORMAL_DELAY_MS: u64 = 260;
pub const START_CUE_HANDSFREE_DELAY_MS: u64 = 220;

static START_CUE_GEN: AtomicU64 = AtomicU64::new(0);
static SOUND_TX: OnceLock<mpsc::Sender<SoundCommand>> = OnceLock::new();
static LOCAL_MUTE_CLAIM: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct MuteOwners {
    shutting_down: bool,
    local: bool,
    remote: std::collections::HashSet<u64>,
    /// One of them came while this device pauses what plays, instead of only muting it.
    pauses: bool,
    /// Other devices that were told yes, or are about to be.
    promised: usize,
    /// This process turns into its next copy, which would not know of a mute.
    #[cfg_attr(not(lean_tray), allow(dead_code))]
    leaving: bool,
}

impl MuteOwners {
    fn muted(&self) -> bool {
        self.local || !self.remote.is_empty()
    }

    fn promise(&mut self) -> bool {
        self.promised += usize::from(!self.leaving);
        !self.leaving
    }

    #[cfg(lean_tray)]
    fn leave(&mut self) -> bool {
        self.leaving = self.promised == 0 && self.remote.is_empty();
        self.leaving
    }

    fn acquire_local(&mut self, claim_is_current: bool) -> bool {
        let acquired = !self.shutting_down && claim_is_current;
        if acquired {
            self.local = true;
        }
        acquired
    }
}

static MUTE_OWNERS: std::sync::LazyLock<std::sync::Mutex<MuteOwners>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(MuteOwners::default()));

fn apply_local_mute(
    owners: &mut MuteOwners,
    claim_is_current: bool,
    mute: impl FnOnce() -> MuteOutcome,
) -> MuteOutcome {
    if owners.acquire_local(claim_is_current) {
        mute()
    } else {
        MuteOutcome::Failed
    }
}

fn release_mute_owners_on_exit(owners: &mut MuteOwners, restore_audio: impl FnOnce()) {
    owners.shutting_down = true;
    owners.local = false;
    owners.remote.clear();
    owners.pauses = false;
    restore_audio();
}

#[cfg(test)]
mod mute_tests {
    use super::{MuteOutcome, MuteOwners};
    use std::cell::Cell;

    #[test]
    #[cfg(target_os = "linux")]
    fn a_refused_promise_does_not_lock_up() {
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let promise = super::promise_remote_mute();
            assert!(promise.is_some() && !super::refuse_remote_mutes());
            drop(promise);
            assert!(super::refuse_remote_mutes());
            let refused = super::promise_remote_mute().is_none();
            super::allow_remote_mutes();
            done.send(refused && super::promise_remote_mute().is_some()).unwrap();
        });
        assert!(finished.recv_timeout(std::time::Duration::from_secs(10)).unwrap());
    }

    #[test]
    #[cfg(lean_tray)]
    fn a_mute_that_was_promised_holds_a_restart_back_and_none_is_promised_during_one() {
        let mut owners = MuteOwners::default();
        assert!(owners.promise());
        assert!(!owners.leave());
        owners.promised = 0;
        owners.remote.insert(7);
        assert!(!owners.leave());
        owners.remote.clear();
        assert!(owners.leave());
        assert!(!owners.promise());
        assert_eq!(owners.promised, 0);
    }

    #[test]
    fn media_resumes_only_after_the_last_device_and_only_if_it_was_paused() {
        let mut owners = MuteOwners::default();
        assert!(!owners.add_remote(1, false), "only mutes");
        assert!(!owners.remove_remote(1), "nothing to resume");
        assert!(owners.add_remote(1, true));
        assert!(!owners.add_remote(2, true), "paused already");
        assert!(!owners.remove_remote(1), "the second device still talks");
        assert!(!owners.remove_remote(1), "gone already");
        assert!(owners.remove_remote(2));
        assert!(!owners.remove_remote(2));
        owners.shutting_down = true;
        assert!(!owners.add_remote(3, true));
        assert!(!owners.muted());
    }

    #[test]
    fn a_mute_that_is_no_longer_wanted_never_begins() {
        assert!(!super::remote_mute(u64::MAX - 9, true, || false));
        assert!(!super::MUTE_OWNERS.lock().unwrap().remote.contains(&(u64::MAX - 9)));
    }

    #[test]
    fn superseded_mute_task_fails_even_while_another_owner_holds_the_mute() {
        let remote_owner = u64::MAX - 7;
        let mut owners = MuteOwners::default();
        owners.remote.insert(remote_owner);
        let outcome = super::apply_local_mute(&mut owners, false, || {
            panic!("a rejected claim must not call the OS mute")
        });
        assert_eq!(outcome, MuteOutcome::Failed);
        assert!(!owners.local);
        assert_eq!(owners.remote, [remote_owner].into_iter().collect());
    }

    #[test]
    fn current_local_claim_returns_the_actual_mute_outcome() {
        let mut owners = MuteOwners::default();
        let calls = Cell::new(0);
        let outcome = super::apply_local_mute(&mut owners, true, || {
            calls.set(calls.get() + 1);
            MuteOutcome::Failed
        });
        assert_eq!(calls.get(), 1);
        assert_eq!(outcome, MuteOutcome::Failed);
        assert!(
            owners.local,
            "failed mute still needs the normal release path"
        );
    }

    #[test]
    fn late_opener_and_queued_release_cannot_release_a_replacement_mute() {
        use std::sync::atomic::{AtomicU64, Ordering};
        let claims = AtomicU64::new(1);
        let queued_release = super::invalidate_local_claim(&claims, 1).unwrap();
        let b = claims.fetch_add(1, Ordering::SeqCst) + 1;
        let mut owners = MuteOwners {
            local: true,
            ..Default::default()
        };
        assert_eq!(super::invalidate_local_claim(&claims, 1), None);
        assert_eq!(claims.load(Ordering::SeqCst), b);
        super::apply_local_release(
            &mut owners,
            claims.load(Ordering::SeqCst) == queued_release,
            || panic!("A must not restore B's output"),
        );
        assert!(owners.local);
        let released_b = super::invalidate_local_claim(&claims, b).unwrap();
        let restored = Cell::new(false);
        super::apply_local_release(
            &mut owners,
            claims.load(Ordering::SeqCst) == released_b,
            || restored.set(true),
        );
        assert!(restored.get());
        assert!(!owners.muted());
    }

    #[test]
    fn releasing_local_claim_preserves_remote_mute() {
        let mut owners = MuteOwners {
            local: true,
            ..Default::default()
        };
        owners.remote.insert(7);
        super::apply_local_release(&mut owners, true, || {
            panic!("remote owner still needs mute")
        });
        assert!(!owners.local);
        assert!(owners.muted());
    }

    #[test]
    fn superseded_mute_task_mutes_nothing() {
        let stale = super::claim_local_mute().task();
        let _newer = super::claim_local_mute();
        assert_eq!(stale(), MuteOutcome::Failed);
    }

    #[test]
    fn exit_retries_os_restore_even_when_no_mute_owner_remains() {
        let mut owners = MuteOwners::default();
        let restore_calls = Cell::new(0);

        super::release_mute_owners_on_exit(&mut owners, || {
            restore_calls.set(restore_calls.get() + 1);
        });

        assert_eq!(restore_calls.get(), 1);
        assert!(owners.shutting_down);
        assert!(!owners.muted());
        assert!(!owners.acquire_local(true));
        assert!(!owners.local);
    }
}

impl MuteOwners {
    /// Adds another device. Returns whether what plays has to be paused for it.
    fn add_remote(&mut self, owner: u64, pause: bool) -> bool {
        let is_new = !self.shutting_down && self.remote.insert(owner);
        let pauses = is_new && pause && !self.pauses;
        self.pauses |= pauses;
        pauses
    }

    /// Returns whether what plays may go on now.
    fn remove_remote(&mut self, owner: u64) -> bool {
        self.remote.remove(&owner) && self.remote.is_empty() && std::mem::take(&mut self.pauses)
    }
}

/// Silences this device for another one, if it still wants that by the time it is its turn.
/// The output is muted either way, because a game or a call cannot be paused.
/// Returns whether this device is silent because of Verenu now, and not of its own accord.
pub fn remote_mute(owner: u64, pause: bool, wanted: impl FnOnce() -> bool) -> bool {
    let mut owners = MUTE_OWNERS.lock().unwrap_or_else(|e| e.into_inner());
    // Asked while nobody else can change the sound: whoever takes it back later waits for this.
    if !wanted() {
        return false;
    }
    // Before the mute, which takes a moment.
    if owners.add_remote(owner, pause) {
        crate::system::media_control::pause_for_others(true);
    }
    if !owners.muted() {
        return false;
    }
    crate::system::volume::mute() != MuteOutcome::Failed && crate::system::volume::is_holding()
}

/// Whether the user has turned the sound on in the system's own settings, or switched to another
/// output, while a device still wants silence. Verenu does not mute that again.
pub fn is_heard_despite_mute() -> bool {
    let owners = MUTE_OWNERS.lock().unwrap_or_else(|e| e.into_inner());
    owners.muted() && crate::system::volume::is_output_muted() == Some(false)
}

/// Does nothing for a device that silences nothing.
pub fn release_remote_mute(owner: u64) {
    let mut owners = MUTE_OWNERS.lock().unwrap_or_else(|e| e.into_inner());
    let before = owners.muted();
    let resumes = owners.remove_remote(owner);
    if before && !owners.muted() {
        crate::system::volume::unmute();
    }
    // Once the output is back, so nothing is missed.
    if resumes {
        crate::system::media_control::pause_for_others(false);
    }
}

/// Lets another device mute this one for as long as it lives.
pub(crate) struct RemoteMutePromise(());

/// None while Verenu restarts itself. The other device tries again.
pub(crate) fn promise_remote_mute() -> Option<RemoteMutePromise> {
    let mut owners = MUTE_OWNERS.lock().unwrap_or_else(|e| e.into_inner());
    // Not `then_some`: a promise that is made and dropped here would wait for this very lock.
    owners.promise().then(|| RemoteMutePromise(()))
}

impl Drop for RemoteMutePromise {
    fn drop(&mut self) {
        MUTE_OWNERS.lock().unwrap_or_else(|e| e.into_inner()).promised -= 1;
    }
}

/// Promises nothing from now on. False while another device wants this one to be silent.
#[cfg(lean_tray)]
pub(crate) fn refuse_remote_mutes() -> bool {
    MUTE_OWNERS.lock().unwrap_or_else(|e| e.into_inner()).leave()
}

#[cfg(lean_tray)]
pub(crate) fn allow_remote_mutes() {
    MUTE_OWNERS.lock().unwrap_or_else(|e| e.into_inner()).leaving = false;
}

#[cfg(test)]
pub(crate) fn is_muted_by_others() -> bool {
    !MUTE_OWNERS.lock().unwrap_or_else(|e| e.into_inner()).remote.is_empty()
}

#[cfg(test)]
pub(crate) fn pauses_for_others() -> bool {
    MUTE_OWNERS.lock().unwrap_or_else(|e| e.into_inner()).pauses
}

pub fn release_all_mutes_on_exit() {
    let mut owners = MUTE_OWNERS.lock().unwrap_or_else(|e| e.into_inner());
    release_mute_owners_on_exit(&mut owners, crate::system::volume::unmute);
    crate::system::media_control::resume_on_exit();
}
static SOUND_EFFECTS_VOLUME: AtomicU32 = AtomicU32::new(1.0f32.to_bits());

type AfterPlay = Box<dyn FnOnce() + Send + 'static>;

struct SoundCommand {
    cue: SoundCue,
    generation: Option<u64>,
    after: Option<AfterPlay>,
}

#[derive(Clone, Copy)]
enum Timbre {
    Soft,
    Buzz,
}

struct Harmonic {
    ratio: f32,
    gain: f32,
    decay_mult: f32,
}

struct Note {
    freq: f32,
    start_ms: f32,
    dur_ms: f32,
    gain: f32,
    timbre: Timbre,
}

const fn harmonic(ratio: f32, gain: f32, decay_mult: f32) -> Harmonic {
    Harmonic { ratio, gain, decay_mult }
}

const fn note(freq: f32, start_ms: f32, dur_ms: f32, gain: f32, timbre: Timbre) -> Note {
    Note { freq, start_ms, dur_ms, gain, timbre }
}

pub fn play(cue: SoundCue) {
    if sound_tx()
        .send(SoundCommand {
            cue,
            generation: None,
            after: None,
        })
        .is_err()
    {
        log::debug!("sound cue failed: playback worker is unavailable");
    }
}

pub fn set_volume(volume: f32) {
    SOUND_EFFECTS_VOLUME.store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
}

pub fn play_start_delayed(delay_ms: u64) {
    play_start_delayed_then(delay_ms, || {});
}

pub fn play_start_delayed_then<F>(delay_ms: u64, after: F)
where
    F: FnOnce() + Send + 'static,
{
    let generation = START_CUE_GEN.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    tauri::async_runtime::spawn(async move {
        if delay_ms != 0 {
            tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
        }
        if START_CUE_GEN.load(Ordering::SeqCst) != generation {
            return;
        }

        if let Err(mpsc::SendError(command)) = sound_tx().send(SoundCommand {
            cue: SoundCue::Start,
            generation: Some(generation),
            after: Some(Box::new(after)),
        }) {
            log::debug!("sound cue failed: playback worker is unavailable");
            if let Some(after) = command.after {
                after();
            }
        }
    });
}

pub fn cancel_pending_start() {
    START_CUE_GEN.fetch_add(1, Ordering::SeqCst);
}

#[derive(Clone, Copy)]
pub struct LocalMuteClaim(u64);

pub fn claim_local_mute() -> LocalMuteClaim {
    let generation = LOCAL_MUTE_CLAIM
        .fetch_add(1, Ordering::SeqCst)
        .wrapping_add(1);
    LocalMuteClaim(generation)
}

impl LocalMuteClaim {
    pub fn is_current(self) -> bool {
        LOCAL_MUTE_CLAIM.load(Ordering::SeqCst) == self.0
    }

    pub fn task(self) -> impl FnOnce() -> MuteOutcome + Send + 'static {
        move || {
            let mut owners = MUTE_OWNERS.lock().unwrap_or_else(|e| e.into_inner());
            apply_local_mute(&mut owners, self.is_current(), crate::system::volume::mute)
        }
    }

    pub fn release(self) {
        if let Some(generation) = invalidate_local_claim(&LOCAL_MUTE_CLAIM, self.0) {
            queue_local_release(generation);
        }
    }
}

fn invalidate_local_claim(counter: &AtomicU64, claim: u64) -> Option<u64> {
    let released = claim.wrapping_add(1);
    counter
        .compare_exchange(claim, released, Ordering::SeqCst, Ordering::SeqCst)
        .ok()
        .map(|_| released)
}

fn apply_local_release(owners: &mut MuteOwners, claim_is_current: bool, restore: impl FnOnce()) {
    if !claim_is_current {
        return;
    }
    let before = owners.muted();
    owners.local = false;
    if before && !owners.muted() {
        restore();
    }
}

fn queue_local_release(generation: u64) {
    tauri::async_runtime::spawn_blocking(move || {
        let mut owners = MUTE_OWNERS.lock().unwrap_or_else(|e| e.into_inner());
        apply_local_release(
            &mut owners,
            LOCAL_MUTE_CLAIM.load(Ordering::SeqCst) == generation,
            crate::system::volume::unmute,
        );
    });
}

pub fn coordinated_unmute() {
    let generation = LOCAL_MUTE_CLAIM
        .fetch_add(1, Ordering::SeqCst)
        .wrapping_add(1);
    queue_local_release(generation);
}

fn sound_tx() -> &'static mpsc::Sender<SoundCommand> {
    SOUND_TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<SoundCommand>();
        std::thread::spawn(move || sound_worker(rx));
        tx
    })
}

fn sound_worker(rx: mpsc::Receiver<SoundCommand>) {
    let mut output: Option<(rodio::OutputStream, rodio::OutputStreamHandle)> = None;
    let playback_id = Arc::new(AtomicU64::new(0));
    let mut current_sink: Option<Arc<rodio::Sink>> = None;

    loop {
        let command = match rx.recv_timeout(std::time::Duration::from_millis(250)) {
            Ok(command) => command,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if current_sink.as_ref().is_some_and(|sink| sink.empty()) {
                    current_sink = None;
                    output = None;
                }
                continue;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let SoundCommand {
            cue,
            generation,
            after,
        } = command;
        let superseded =
            move || generation.is_some_and(|g| START_CUE_GEN.load(Ordering::SeqCst) != g);

        if superseded() {
            continue;
        }

        let this_playback_id = playback_id.fetch_add(1, Ordering::SeqCst).wrapping_add(1);

        if current_sink.as_ref().is_some_and(|sink| sink.empty()) {
            current_sink = None;
            output = None;
        }

        if let Some(sink) = current_sink.take() {
            sink.stop();
        }

        let sink = match play_with_cached_output(&mut output, cue) {
            Ok(sink) => Arc::new(sink),
            Err(e) => {
                log::warn!("sound cue playback failed: {e:?}");
                output = None;

                if superseded() {
                    continue;
                }

                if let Some(after) = after {
                    after();
                }
                continue;
            }
        };

        current_sink = Some(sink.clone());

        if superseded() {
            sink.stop();
            continue;
        }

        if let Some(after) = after {
            let playback_id = playback_id.clone();
            tauri::async_runtime::spawn_blocking(move || {
                sink.sleep_until_end();

                if playback_id.load(Ordering::SeqCst) == this_playback_id && !superseded() {
                    after();
                }
            });
        }
    }
}

fn play_with_cached_output(
    output: &mut Option<(rodio::OutputStream, rodio::OutputStreamHandle)>,
    cue: SoundCue,
) -> anyhow::Result<rodio::Sink> {
    if output.is_none() {
        *output = Some(rodio::OutputStream::try_default()?);
    }

    let (_, handle) = output
        .as_ref()
        .expect("cached output stream must exist before creating a sink");
    let sink = match rodio::Sink::try_new(handle) {
        Ok(sink) => sink,
        Err(_) => {
            let (_, handle) = output.insert(rodio::OutputStream::try_default()?);
            rodio::Sink::try_new(handle)?
        }
    };

    let volume = f32::from_bits(SOUND_EFFECTS_VOLUME.load(Ordering::Relaxed));
    sink.append(SamplesBuffer::new(1, SAMPLE_RATE, render_samples(notes(cue), volume)));
    Ok(sink)
}

fn harmonics(timbre: Timbre) -> &'static [Harmonic] {
    match timbre {
        Timbre::Soft => const { &[
            harmonic(1.0, 1.0, 1.0),
            harmonic(2.0, 0.08, 1.6),
        ] },
        Timbre::Buzz => const { &[
            harmonic(1.0, 1.0, 1.0),
            harmonic(2.0, 0.20, 1.0),
            harmonic(3.0, 0.34, 1.0),
            harmonic(5.0, 0.12, 1.0),
        ] },
    }
}

fn notes(cue: SoundCue) -> &'static [Note] {
    match cue {
        SoundCue::Start => const { &[
            note(523.25, 0.0, 220.0, 1.0, Timbre::Soft),
            note(659.25, 60.0, 240.0, 1.05, Timbre::Soft),
            note(783.99, 120.0, 340.0, 1.1, Timbre::Soft),
        ] },
        SoundCue::Stop => const { &[
            note(587.33, 0.0, 200.0, 1.0, Timbre::Soft),
            note(880.00, 90.0, 360.0, 1.05, Timbre::Soft),
        ] },
        SoundCue::Error => const { &[
            note(220.00, 0.0, 150.0, 0.6, Timbre::Buzz),
            note(174.61, 165.0, 240.0, 0.6, Timbre::Buzz),
        ] },
        SoundCue::Cancel => const { &[
            note(392.00, 0.0, 150.0, 0.5, Timbre::Soft),
            note(293.66, 70.0, 220.0, 0.5, Timbre::Soft),
        ] },
    }
}

fn render_samples(notes: &[Note], volume: f32) -> Vec<f32> {
    let sr = SAMPLE_RATE as f32;
    let total_ms = notes
        .iter()
        .map(|n| n.start_ms + n.dur_ms)
        .fold(0.0_f32, f32::max);
    let total = ((total_ms / 1000.0) * sr).ceil() as usize + 1;
    let mut buf = vec![0.0_f32; total];

    let attack = (ATTACK_MS / 1000.0) * sr;
    for note in notes {
        let start = ((note.start_ms / 1000.0) * sr) as usize;
        let len = ((note.dur_ms / 1000.0) * sr) as usize;
        if len == 0 {
            continue;
        }
        let lenf = len as f32;
        let sustained = matches!(note.timbre, Timbre::Buzz);
        let base_decay = 6.9 / lenf;
        let release = ((RELEASE_MS / 1000.0) * sr).min(lenf * 0.5);

        for h in harmonics(note.timbre) {
            let freq = note.freq * h.ratio;
            if freq > 18_000.0 {
                continue;
            }
            let amp = AMPLITUDE * note.gain * h.gain * volume;
            let h_decay = base_decay * h.decay_mult;
            let w = TAU * freq / sr;
            let decay_step = (-h_decay).exp();
            let mut decay_env = (-(attack.ceil() - attack) * h_decay).exp();
            for i in 0..len {
                let idx = start + i;
                if idx >= total {
                    break;
                }
                let n = i as f32;
                let env = if n < attack {
                    0.5 - 0.5 * (PI * n / attack).cos()
                } else if sustained {
                    let tail = lenf - n;
                    if tail < release {
                        0.5 - 0.5 * (PI * tail / release).cos()
                    } else {
                        1.0
                    }
                } else {
                    let current = decay_env;
                    decay_env *= decay_step;
                    current
                };
                buf[idx] += (w * n).sin() * env * amp;
            }
        }
    }

    for s in &mut buf {
        *s = s.clamp(-1.0, 1.0);
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_volume_scales_generated_samples() {
        let full = render_samples(notes(SoundCue::Start), 1.0);
        let half = render_samples(notes(SoundCue::Start), 0.5);
        let full_peak = full.iter().map(|sample| sample.abs()).fold(0.0, f32::max);
        let half_peak = half.iter().map(|sample| sample.abs()).fold(0.0, f32::max);

        assert!(full_peak > 0.0);
        assert!((half_peak / full_peak - 0.5).abs() < 0.001);
        assert!(render_samples(notes(SoundCue::Start), 0.0)
            .iter()
            .all(|sample| *sample == 0.0));
    }
    #[cfg(target_os = "linux")]
    fn wpctl_default_sink_muted() -> bool {
        let out = std::process::Command::new("wpctl")
            .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
            .output()
            .expect("wpctl");
        String::from_utf8_lossy(&out.stdout).contains("[MUTED]")
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "mutes the real default sink and opens the real microphone"]
    fn live_mute_then_real_mic_open() {
        if wpctl_default_sink_muted() {
            eprintln!("default sink already muted; skipping");
            return;
        }
        for _ in 0..3 {
            let (opened, report) = crate::media::mute_gate::start_after_mute(
                Some(claim_local_mute().task()),
                crate::media::mute_gate::MUTE_CONFIRM_TIMEOUT,
                || {
                    let muted_before_open = wpctl_default_sink_muted();
                    let opening = std::time::Instant::now();
                    let session =
                        crate::media::audio::RecordingSession::start(None, false, 1.0, None, None, false, None);
                    (muted_before_open, session, opening.elapsed())
                },
            );
            coordinated_unmute();
            let (muted_before_open, session, open_time) = opened;
            let session = session.expect("default microphone failed to open");
            eprintln!(
                "LIVE mute confirmed in {:.1} ms; mic opened {:.1} ms after that",
                report.waited.as_secs_f64() * 1000.0,
                open_time.as_secs_f64() * 1000.0
            );
            let _ = session.stop();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
            while wpctl_default_sink_muted() && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(!wpctl_default_sink_muted(), "sink was not restored");
            assert!(report.gate.is_confirmed(), "gate: {:?}", report.gate);
            assert!(muted_before_open, "mic opened before the sink was muted");
        }
    }
}
