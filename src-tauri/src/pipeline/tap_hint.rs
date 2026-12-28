//! Tells new users what a quick tap of the dictation shortcut did wrong.

use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Emitter, Manager};

use super::state::{lock_state, SharedState};
use crate::{data::store, DbHandle};

pub(crate) const TAP_HINT_EVENT: &str = "verenu:tap-hint";
const TAP_HINT_MESSAGE: &str = "Hold to talk, or double-tap for hands-free";
/// Longer than every platform's double-tap window, so a double-tap never sees it.
const TAP_HINT_DELAY: Duration = Duration::from_millis(500);
const MAX_HINTS: u64 = 3;
/// Someone who has finished this many dictations knows how to hold the shortcut.
const LEARNED_AFTER_DICTATIONS: i64 = 3;

static TAP: Mutex<TapTracker> = Mutex::new(TapTracker::new());

/// Follows one press of the shortcut, so only a lone tap from idle gets a hint.
struct TapTracker {
    expected: bool,
    latest: u64,
}

impl TapTracker {
    const fn new() -> Self {
        Self { expected: false, latest: 0 }
    }

    /// The shortcut started a fresh recording, so letting go early is a tap.
    fn expect(&mut self) {
        self.expected = true;
    }

    /// Drops the current press and any hint still waiting to show.
    fn forget(&mut self) {
        self.expected = false;
        self.latest += 1;
    }

    fn take(&mut self) -> Option<u64> {
        std::mem::take(&mut self.expected).then(|| {
            self.latest += 1;
            self.latest
        })
    }
}

fn tracker() -> std::sync::MutexGuard<'static, TapTracker> {
    TAP.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn expect_tap() {
    tracker().expect();
}

pub(crate) fn forget_tap() {
    tracker().forget();
}

fn should_show_pill(setup_complete: bool, hints_shown: u64, dictations: i64) -> bool {
    // Setup shows the hint in its own window.
    setup_complete && hints_shown < MAX_HINTS && dictations < LEARNED_AFTER_DICTATIONS
}

/// Call when the shortcut was pressed and let go too fast to record anything.
pub(crate) fn note_quick_tap(app: &AppHandle, state: &SharedState) {
    let Some(tap) = tracker().take() else {
        return;
    };
    let (app, state) = (app.clone(), state.clone());
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(TAP_HINT_DELAY).await;
        let waiting = || {
            tracker().latest == tap
                && lock_state(&state).is_ok_and(|st| st.lifecycle.is_idle())
        };
        if !waiting() {
            return;
        }
        app.emit(TAP_HINT_EVENT, ()).ok();
        // Checked first so a hint that cannot show does not use up a turn.
        if super::current_pill_state() != "idle" {
            return;
        }
        let owner = app.clone();
        let show = tokio::task::spawn_blocking(move || claim_pill_hint(&owner))
            .await
            .unwrap_or(false);
        if show && waiting() && super::current_pill_state() == "idle" {
            super::show_hint_pill(&app, TAP_HINT_MESSAGE);
        }
    });
}

/// Whether to show the pill, counting it against the limit when so.
fn claim_pill_hint(app: &AppHandle) -> bool {
    let Ok(settings) = store::settings_handle(app) else {
        return false;
    };
    let Ok(snapshot) = settings.snapshot() else {
        return false;
    };
    let setup_complete = snapshot
        .get(store::SETUP_COMPLETE)
        .and_then(|value| value.as_bool())
        .unwrap_or(false);
    let shown = snapshot
        .get(store::TAP_HINTS_SHOWN)
        .and_then(|value| value.as_u64())
        .unwrap_or(0);
    if !should_show_pill(setup_complete, shown, 0) {
        return false;
    }
    let Some(db) = app.try_state::<DbHandle>() else {
        return false;
    };
    let dictations = match crate::data::db::completed_dictations(db.inner()) {
        Ok(count) => count,
        Err(error) => {
            log::warn!("tap hint: could not count dictations: {error}");
            return false;
        }
    };
    let show = should_show_pill(setup_complete, shown, dictations);
    // Use up every turn once learned, so clearing history cannot bring it back.
    let used = if show { shown + 1 } else { MAX_HINTS };
    settings.save_value(store::TAP_HINTS_SHOWN, used.into()).is_ok() && show
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_users_see_the_hint_a_few_times_and_then_never_again() {
        assert!((0..MAX_HINTS).all(|shown| should_show_pill(true, shown, 0)));
        assert!(!should_show_pill(true, MAX_HINTS, 0));
    }

    #[test]
    fn people_who_already_dictate_never_see_it() {
        assert!(should_show_pill(true, 0, LEARNED_AFTER_DICTATIONS - 1));
        assert!(!should_show_pill(true, 0, LEARNED_AFTER_DICTATIONS));
    }

    #[test]
    fn setup_uses_its_own_window_instead_of_the_pill() {
        assert!(!should_show_pill(false, 0, 0));
    }

    #[test]
    fn only_a_lone_tap_from_idle_waits_for_a_hint() {
        let mut tap = TapTracker::new();
        // Not started from idle, such as a tap that interrupts processing.
        assert_eq!(tap.take(), None);

        tap.expect();
        let waiting = tap.take().unwrap();
        assert_eq!(tap.latest, waiting);
        assert_eq!(tap.take(), None);

        // The second half of a double-tap drops the hint for good.
        tap.forget();
        assert_ne!(tap.latest, waiting);

        // Escape during the hold, then letting go.
        tap.expect();
        tap.forget();
        assert_eq!(tap.take(), None);
    }

    #[test]
    fn the_hint_waits_out_the_longest_double_tap_window() {
        assert!(TAP_HINT_DELAY > Duration::from_millis(350));
    }
}
