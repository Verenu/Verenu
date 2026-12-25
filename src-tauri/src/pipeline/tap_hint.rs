//! Tells new users what a quick tap of the dictation shortcut did wrong.

use std::sync::atomic::{AtomicU64, Ordering};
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

static LATEST_TAP: AtomicU64 = AtomicU64::new(0);

fn should_show_pill(setup_complete: bool, hints_shown: u64, dictations: i64) -> bool {
    // Setup shows the hint in its own window.
    setup_complete && hints_shown < MAX_HINTS && dictations < LEARNED_AFTER_DICTATIONS
}

/// Call when the shortcut was pressed and let go too fast to record anything.
pub(crate) fn note_quick_tap(app: &AppHandle, state: &SharedState) {
    let tap = LATEST_TAP.fetch_add(1, Ordering::Relaxed) + 1;
    let (app, state) = (app.clone(), state.clone());
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(TAP_HINT_DELAY).await;
        let idle = || lock_state(&state).is_ok_and(|st| st.lifecycle.is_idle());
        if LATEST_TAP.load(Ordering::Relaxed) != tap || !idle() {
            return;
        }
        app.emit(TAP_HINT_EVENT, ()).ok();
        let owner = app.clone();
        let show = tokio::task::spawn_blocking(move || claim_pill_hint(&owner))
            .await
            .unwrap_or(false);
        if show && idle() && super::current_pill_state() == "idle" {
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
    should_show_pill(setup_complete, shown, dictations)
        && settings
            .save_value(store::TAP_HINTS_SHOWN, (shown + 1).into())
            .is_ok()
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
    fn the_hint_waits_out_the_longest_double_tap_window() {
        assert!(TAP_HINT_DELAY > Duration::from_millis(350));
    }
}
