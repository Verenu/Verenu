//! What happens when a dictation starts while the one before is still being worked on.
//!
//! The older one keeps going in the background. `AppState::lifecycle` always holds the newest
//! dictation, and `Queue` the ones behind it. Each text is inserted only after the texts spoken
//! before it, and never while the user is talking, because the shortcut may be held down then.

// Android dictates through its own keyboard sheet, one at a time.
#![cfg_attr(not(desktop), allow(dead_code))]

use super::*;

tokio::task_local! {
    /// The dictation the current task works for, so that an older one leaves the pill alone.
    pub(super) static RUN: u64;
}

/// Wakes the dictations that wait for their turn.
static TURN: tokio::sync::Notify = tokio::sync::Notify::const_new();

pub(super) fn current_run() -> Option<u64> {
    RUN.try_with(|run| *run).ok()
}

/// Something an older dictation has to tell the user once the pill is free.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HeldNotice {
    pub(super) state: String,
    pub(super) message: Option<String>,
}

#[derive(Default)]
pub struct Queue {
    /// Oldest first. Only dictations that are past their recording.
    earlier: Vec<DictationLifecycle>,
    /// An older dictation that became the current one again, because the newer one is over.
    returned: Option<u64>,
    held: Option<HeldNotice>,
    /// Failed dictations that the user can still retry, kept until all of them are over.
    failed: Vec<(u64, RetryCapture)>,
}

/// Whose turn it is to use the pill, seen from one dictation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PillOwner {
    Mine,
    /// The user has started another dictation since.
    Newer,
    /// This one is over, and an older one is still being worked on.
    Older,
}

fn working_generation(lifecycle: &DictationLifecycle) -> Option<u64> {
    match lifecycle {
        DictationLifecycle::Stopping { generation, .. } | DictationLifecycle::Finalizing { generation } => Some(*generation),
        DictationLifecycle::Processing(active) => Some(active.generation),
        _ => None,
    }
}

impl AppState {
    fn is_capturing(&self) -> bool {
        matches!(self.lifecycle, DictationLifecycle::Starting { .. } | DictationLifecycle::Recording { .. })
    }

    /// Makes room for a new dictation. Returns false when the current one is not past its recording.
    fn step_aside(&mut self) -> bool {
        let Some(generation) = working_generation(&self.lifecycle).filter(|_| self.current_app().is_none()) else {
            return false;
        };
        log::info!("lifecycle: {} continues in the background gen={generation}", describe_lifecycle(&self.lifecycle));
        crate::core::hotkey::clear_processing_generation(generation);
        self.queue.returned = None;
        self.queue.earlier.push(std::mem::replace(&mut self.lifecycle, DictationLifecycle::Idle));
        true
    }

    /// The current dictation is over. The one before it takes its place if it is still going.
    pub(super) fn finish_current(&mut self) {
        self.lifecycle = self.queue.earlier.pop().unwrap_or(DictationLifecycle::Idle);
        self.queue.returned = working_generation(&self.lifecycle);
        if let DictationLifecycle::Processing(active) = &self.lifecycle {
            crate::core::hotkey::set_processing_generation(active.generation);
        }
        if self.lifecycle.is_idle() {
            self.offer_failed_for_retry();
        }
        TURN.notify_waiters();
    }

    /// Finds a dictation that is being worked on, current or not.
    pub(super) fn working_mut(&mut self, generation: u64) -> Option<&mut DictationLifecycle> {
        std::iter::once(&mut self.lifecycle)
            .chain(&mut self.queue.earlier)
            .find(|lifecycle| working_generation(lifecycle) == Some(generation))
    }

    pub(super) fn is_current(&self, generation: u64) -> bool {
        working_generation(&self.lifecycle) == Some(generation)
    }

    /// Ends the dictation with this number, current or not.
    pub(super) fn finish(&mut self, generation: u64) {
        if self.is_current(generation) {
            self.finish_current();
        } else {
            self.queue.earlier.retain(|earlier| working_generation(earlier) != Some(generation));
            TURN.notify_waiters();
        }
    }

    fn may_insert(&self, generation: u64) -> bool {
        !self.is_capturing()
            && match self.queue.earlier.first() {
                Some(oldest) => working_generation(oldest) == Some(generation),
                None => true,
            }
    }

    pub(super) fn pill_owner(&self, run: Option<u64>) -> PillOwner {
        match (working_generation(&self.lifecycle), run) {
            (None, Some(_)) if self.is_capturing() => PillOwner::Newer,
            (None, _) => PillOwner::Mine,
            (Some(current), Some(run)) if run < current => PillOwner::Newer,
            (Some(current), Some(run)) if run > current => PillOwner::Older,
            (Some(current), None) if self.queue.returned == Some(current) => PillOwner::Older,
            _ => PillOwner::Mine,
        }
    }

    /// Whether the user has moved on to a newer dictation since the current task's one ended.
    /// An older one that is still being worked on does not count.
    pub(super) fn newer_is_running(&self) -> bool {
        self.user_is_dictating() && self.pill_owner(None) != PillOwner::Older
    }

    /// Whether no other dictation has a claim on what is on disk or on the pill.
    pub(super) fn is_alone(&self, run: Option<u64>) -> bool {
        self.pill_owner(run) == PillOwner::Mine && self.queue.returned.is_none() && self.queue.earlier.is_empty()
    }

    pub(super) fn is_returned(&self, run: Option<u64>) -> bool {
        run.is_some() && self.queue.returned == run
    }

    /// Whether the pill has more to show once the current dictation is over.
    pub(super) fn has_more_to_show(&self) -> bool {
        !self.queue.earlier.is_empty() || self.queue.held.is_some()
    }

    pub(super) fn hold_notice(&mut self, state: &str, message: Option<&str>) {
        self.queue.held = Some(HeldNotice { state: state.into(), message: message.map(str::to_owned) });
    }

    pub(super) fn holds_paste_failure(&self) -> bool {
        self.queue.held.as_ref().is_some_and(|held| held.state == "paste_failed")
    }

    pub(super) fn take_notice_if_idle(&mut self) -> Option<HeldNotice> {
        self.lifecycle.is_idle().then(|| self.queue.held.take()).flatten()
    }

    pub(super) fn forget_notice(&mut self) {
        self.queue.held = None;
    }

    /// One Retry covers every dictation that failed, in the order they were spoken.
    fn offer_failed_for_retry(&mut self) {
        let mut failed = std::mem::take(&mut self.queue.failed);
        failed.sort_by_key(|(generation, _)| *generation);
        if let Some(retry) = failed.into_iter().map(|(_, capture)| capture).reduce(join) {
            self.retry_capture = Some(retry);
            self.retry_is_newest = true;
        }
    }
}

fn join(older: RetryCapture, newer: RetryCapture) -> RetryCapture {
    let mut samples = (*older.audio.samples_16k).clone();
    samples.extend_from_slice(&newer.audio.samples_16k);
    let duration_ms = older.audio.duration_ms + newer.audio.duration_ms;
    RetryCapture { audio: CapturedAudio::from_samples(samples, newer.audio.sample_rate, duration_ms), ..newer }
}

/// Reserves the start of a dictation of the user, also while an earlier one is being worked on.
/// Returns whether there is one.
pub(crate) fn reserve_next(state: &SharedState) -> Result<bool, String> {
    let mut st = lock_state(state).map_err(|e| e.to_string())?;
    let behind = cfg!(desktop) && st.step_aside();
    if let Err(error) = state::reserve_locked(&mut st, None) {
        if behind {
            st.finish_current();
        }
        return Err(error);
    }
    if !behind {
        st.forget_notice();
    }
    st.retry_is_newest = false;
    st.last_error = None;
    Ok(behind)
}

/// Waits until every text spoken before this one is inserted and the user is not talking.
/// False when the dictation was cancelled meanwhile.
pub(super) async fn enter_finalizing_in_turn(state: &SharedState, generation: u64) -> bool {
    loop {
        let changed = TURN.notified();
        tokio::pin!(changed);
        // Counts from here, so a change right after the check below is not missed.
        changed.as_mut().enable();
        match lock_state(state) {
            Ok(mut st) => {
                if st.working_mut(generation).is_none() {
                    return false;
                }
                if st.may_insert(generation) {
                    return state::enter_finalizing_locked(&mut st, generation);
                }
            }
            Err(_) => return false,
        }
        changed.await;
    }
}

/// Keeps a failed dictation, so that a newer one cannot take its place before Retry is offered.
pub(super) fn keep_failed(state: &SharedState, generation: u64, capture: &RetryCapture) {
    if let Ok(mut st) = lock_state(state) {
        st.queue.failed.push((generation, capture.clone()));
    }
}

/// Lets waiting dictations look again after a recording ended.
pub(super) fn recording_ended() {
    TURN.notify_waiters();
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
