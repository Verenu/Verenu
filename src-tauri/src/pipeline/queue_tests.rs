use super::*;
use crate::core::context::ResolvedContextIdentity;
use crate::core::window_geometry::WindowTarget;
use crate::pipeline::state::tests::{fake_active, fresh_state};

type Cancel = tokio::sync::watch::Receiver<bool>;

fn processing(generation: u64) -> (DictationLifecycle, Cancel) {
    let mut active = fake_active(generation);
    let (cancel_tx, cancelled) = tokio::sync::watch::channel(false);
    active.cancel_tx = cancel_tx;
    (DictationLifecycle::Processing(active), cancelled)
}

fn recording() -> DictationLifecycle {
    DictationLifecycle::Recording {
        session: audio::RecordingSession::lifecycle_fixture(),
        mute_claim: None,
        exclusive_mic_session_id: None,
        handless: false,
        handless_from_hold: false,
        prepend_audio: None,
    }
}

fn set(state: &SharedState, lifecycle: DictationLifecycle) {
    lock_state(state).unwrap().lifecycle = lifecycle;
}

fn describe(state: &SharedState) -> &'static str {
    describe_lifecycle(&lock_state(state).unwrap().lifecycle)
}

fn owner(state: &SharedState, run: u64) -> PillOwner {
    lock_state(state).unwrap().pill_owner(Some(run))
}

/// Records and stops another dictation on top of whatever is running, up to its processing.
fn speak_another(state: &SharedState) -> u64 {
    reserve_next(state).unwrap();
    set(state, recording());
    let generation = state::take_recording_for_stopping(state, None).expect("the recording").3;
    assert!(state::install_processing(state, generation, fake_active(generation)));
    generation
}

fn retry(spoken: f32) -> RetryCapture {
    RetryCapture {
        speech_vocabulary: Default::default(),
        audio: CapturedAudio::from_samples(vec![spoken; 4], 16_000, 1000),
        captured_at: std::time::Instant::now(),
        target: WindowTarget::default(),
        process_name: String::new(),
        context: ResolvedContextIdentity::everywhere(),
        profile: String::new(),
        caps_lock_on: false,
        paste_in_chunks: false,
        before: Vec::new(),
    }
}

#[test]
fn a_new_dictation_starts_in_every_phase_of_the_last_one_and_cancels_nothing() {
    let (busy, cancelled) = processing(1);
    for lifecycle in [
        DictationLifecycle::Stopping { generation: 1, prepend_audio: None },
        busy,
        DictationLifecycle::Finalizing { generation: 1 },
    ] {
        let state = fresh_state();
        let phase = describe_lifecycle(&lifecycle);
        set(&state, lifecycle);
        assert_eq!(reserve_next(&state), Ok(true), "{phase}");
        let mut st = lock_state(&state).unwrap();
        assert!(
            matches!(st.lifecycle, DictationLifecycle::Starting { prepend_audio: None }),
            "{phase}: the new one has only its own audio"
        );
        assert_eq!(describe_lifecycle(st.working_mut(1).expect("still going")), phase);
    }
    assert!(!*cancelled.borrow());
}

#[test]
fn a_second_start_does_not_replace_a_recording_or_an_app() {
    let state = fresh_state();
    assert_eq!(reserve_next(&state), Ok(false));
    assert!(reserve_next(&state).is_err());
    set(&state, recording());
    assert!(reserve_next(&state).is_err());
    assert_eq!(describe(&state), "recording");
}

#[test]
fn a_quick_tap_leaves_the_dictation_before_it_running() {
    let state = fresh_state();
    let (busy, cancelled) = processing(1);
    set(&state, busy);
    // A double-tap is two of these in a row, and the first is let go before it recorded anything.
    for _ in 0..2 {
        reserve_next(&state).unwrap();
        set(&state, recording());
        assert!(take_recording_for_cancel(&state).is_some());
        assert_eq!(describe(&state), "processing");
        assert_eq!(lock_state(&state).unwrap().pill_owner(None), PillOwner::Older);
    }
    assert!(!*cancelled.borrow());
    assert!(!lock_state(&state).unwrap().newer_is_running(), "the cancelled recording can still be kept for Undo");
}

#[test]
fn a_start_that_fails_gives_the_older_dictation_its_place_back() {
    let state = fresh_state();
    set(&state, processing(1).0);
    reserve_next(&state).unwrap();
    crate::pipeline::release_starting_reservation(&state);
    assert_eq!(describe(&state), "processing");
    reserve_next(&state).unwrap();
    assert!(cancel_starting_reservation(&state));
    assert_eq!(describe(&state), "processing");
}

#[test]
fn an_older_dictation_can_move_on_and_end_behind_a_newer_one() {
    let state = fresh_state();
    set(&state, DictationLifecycle::Stopping { generation: 1, prepend_audio: None });
    reserve_next(&state).unwrap();
    set(&state, recording());
    assert!(state::install_processing(&state, 1, fake_active(1)));
    assert!(state::leave_processing_if_owned(&state, 1));
    assert_eq!(describe(&state), "recording", "the newer recording goes on");
    assert!(lock_state(&state).unwrap().queue.earlier.is_empty());
}

#[tokio::test]
async fn texts_are_inserted_in_the_order_they_were_spoken() {
    let state = fresh_state();
    let first = speak_another(&state);
    let second = speak_another(&state);
    let third = speak_another(&state);
    assert!(first < second && second < third);

    let inserted = Arc::new(Mutex::new(Vec::new()));
    // The last one is ready first, and the first one last.
    let mut waiting = tokio::task::JoinSet::new();
    for generation in [third, second] {
        let (state, inserted) = (state.clone(), inserted.clone());
        waiting.spawn(async move {
            assert!(enter_finalizing_in_turn(&state, generation).await);
            inserted.lock().unwrap().push(generation);
            state::leave_finalizing(&state, generation);
        });
        tokio::task::yield_now().await;
    }
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert!(inserted.lock().unwrap().is_empty(), "nothing overtakes the first");
    assert!(enter_finalizing_in_turn(&state, first).await);
    inserted.lock().unwrap().push(first);
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(*inserted.lock().unwrap(), [first], "the first is still being inserted");
    state::leave_finalizing(&state, first);
    tokio::time::timeout(std::time::Duration::from_secs(5), async { while waiting.join_next().await.is_some() {} })
        .await
        .expect("the others follow");
    assert_eq!(*inserted.lock().unwrap(), [first, second, third]);
    assert_eq!(describe(&state), "idle");
}

#[tokio::test]
async fn nothing_is_inserted_while_the_user_talks() {
    let state = fresh_state();
    let first = speak_another(&state);
    reserve_next(&state).unwrap();
    set(&state, recording());
    let waiting = {
        let state = state.clone();
        tokio::spawn(async move { enter_finalizing_in_turn(&state, first).await })
    };
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert!(!waiting.is_finished());
    assert!(state::take_recording_for_stopping(&state, None).is_some());
    let inserted = tokio::time::timeout(std::time::Duration::from_secs(5), waiting).await;
    assert!(inserted.expect("letting go is enough").unwrap());
}

#[tokio::test]
async fn cancelling_a_waiting_dictation_ends_its_wait() {
    let state = fresh_state();
    let first = speak_another(&state);
    let second = speak_another(&state);
    let waiting = {
        let state = state.clone();
        tokio::spawn(async move { enter_finalizing_in_turn(&state, second).await })
    };
    tokio::task::yield_now().await;
    assert_eq!(take_active_pipeline_for_escape(&state).map(|active| active.generation), Some(second));
    assert!(!tokio::time::timeout(std::time::Duration::from_secs(5), waiting).await.unwrap().unwrap());
    // Escape reaches the older one next.
    assert_eq!(take_active_pipeline_for_escape(&state).map(|active| active.generation), Some(first));
}

#[test]
fn the_pill_belongs_to_the_newest_dictation() {
    let state = fresh_state();
    let first = speak_another(&state);
    assert_eq!(owner(&state, first), PillOwner::Mine);
    reserve_next(&state).unwrap();
    assert_eq!(owner(&state, first), PillOwner::Newer);
    assert_eq!(lock_state(&state).unwrap().pill_owner(None), PillOwner::Mine, "the shortcut acts for the newest");
    set(&state, recording());
    let second = state::take_recording_for_stopping(&state, None).unwrap().3;
    assert_eq!((owner(&state, first), owner(&state, second)), (PillOwner::Newer, PillOwner::Mine));
    assert!(state::leave_stopping_if_owned(&state, second));
    assert_eq!((owner(&state, first), owner(&state, second)), (PillOwner::Mine, PillOwner::Older));
    assert!(lock_state(&state).unwrap().is_returned(Some(first)));
}

#[test]
fn one_retry_covers_every_failed_dictation_in_order() {
    let state = fresh_state();
    let first = speak_another(&state);
    let second = speak_another(&state);
    // The newer one fails first.
    for (generation, spoken) in [(second, 0.2), (first, 0.1)] {
        let mut failed = retry(spoken);
        failed.process_name = format!("app {spoken}");
        keep_failed(&state, generation, &failed);
        assert!(state::leave_processing_if_owned(&state, generation));
    }
    let kept = state::retry_source(&state, true).expect("something to retry");
    let kept: Vec<_> = kept.split().into_iter().map(|one| (one.audio.samples_16k[0], one.process_name)).collect();
    assert_eq!(kept, [(0.1, "app 0.1".to_string()), (0.2, "app 0.2".to_string())], "each for its own window");
}

#[tokio::test]
async fn a_dictation_can_start_during_a_retry_and_follows_it() {
    let state = fresh_state();
    let retry = state::RetryReservation::new(&state).unwrap();
    let generation = retry.generation.expect("counts as a dictation");
    let next = speak_another(&state);
    assert_eq!(owner(&state, generation), PillOwner::Newer);
    let following = {
        let state = state.clone();
        tokio::spawn(async move { enter_finalizing_in_turn(&state, next).await })
    };
    // Two texts of the same retry.
    for _ in 0..2 {
        assert!(retry_in_turn(&state, generation).await);
        tokio::task::yield_now().await;
        assert!(!following.is_finished());
    }
    drop(retry);
    assert!(tokio::time::timeout(std::time::Duration::from_secs(5), following).await.unwrap().unwrap());
}

#[test]
fn work_that_ends_unexpectedly_does_not_hold_up_the_next_text() {
    let state = fresh_state();
    let first = speak_another(&state);
    let second = speak_another(&state);
    let work = EndOnDrop { state: state.clone(), generation: first };
    assert!(!lock_state(&state).unwrap().may_insert(second));
    assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
        let _work = work;
        panic!("synthetic");
    }))
    .is_err());
    assert!(lock_state(&state).unwrap().may_insert(second));
}

#[test]
fn the_pill_tells_about_a_failed_paste_and_a_failed_dictation_one_after_the_other() {
    let state = fresh_state();
    let mut st = lock_state(&state).unwrap();
    st.hold_notice("paste_failed", None);
    st.hold_notice("error", Some("No connection"));
    st.hold_notice("error", Some("Request was refused"));
    assert!(st.holds_paste_failure());
    assert_eq!(st.take_notice_if_idle().unwrap().state, "paste_failed");
    assert!(st.has_more_to_show());
    assert_eq!(st.take_notice_if_idle().unwrap().message.as_deref(), Some("Request was refused"));
    assert!(st.take_notice_if_idle().is_none());
}

#[test]
fn a_failure_behind_a_newer_dictation_is_told_and_can_be_retried_afterwards() {
    let state = fresh_state();
    let first = speak_another(&state);
    reserve_next(&state).unwrap();
    keep_failed(&state, first, &retry(0.1));
    lock_state(&state).unwrap().hold_notice("error", Some("No connection"));
    assert!(state::leave_processing_if_owned(&state, first));
    assert!(lock_state(&state).unwrap().take_notice_if_idle().is_none(), "not while the user talks");

    set(&state, recording());
    let second = state::take_recording_for_stopping(&state, None).unwrap().3;
    assert!(state::install_processing(&state, second, fake_active(second)));
    lock_state(&state).unwrap().retry_capture = Some(retry(0.2));
    assert!(state::leave_processing_if_owned(&state, second));
    assert_eq!(state::retry_source(&state, true).unwrap().audio.samples_16k[0], 0.1);
    let notice = lock_state(&state).unwrap().take_notice_if_idle().expect("the failure");
    assert_eq!((notice.state.as_str(), notice.message.as_deref()), ("error", Some("No connection")));

    lock_state(&state).unwrap().hold_notice("error", None);
    reserve_next(&state).unwrap();
    assert!(!lock_state(&state).unwrap().has_more_to_show(), "an old failure does not follow the next dictation");
}

#[test]
fn each_recording_keeps_its_own_ids() {
    let state = fresh_state();
    let name = |id: &str| {
        let mut st = lock_state(&state).unwrap();
        st.failover_session_id = Some(id.into());
        st.failover_started_at_unix = 7;
        st.analytics_run_id = Some(id.into());
    };
    reserve_next(&state).unwrap();
    set(&state, recording());
    name("first");
    let (.., generation, _, _, ids) = state::take_recording_for_stopping(&state, None).unwrap();
    let mut active = fake_active(generation);
    active.ids = ids;
    assert!(state::install_processing(&state, generation, active));

    reserve_next(&state).unwrap();
    name("second");
    assert!(cancel_starting_reservation(&state));
    // Escape now stops the first one, which is stored under its own name.
    assert!(take_active_pipeline_for_escape(&state).is_some());
    let st = lock_state(&state).unwrap();
    assert_eq!(st.failover_session_id.as_deref(), Some("first"));
    assert_eq!(st.analytics_run_id.as_deref(), Some("first"));
    assert_eq!(st.failover_started_at_unix, 7);
}
