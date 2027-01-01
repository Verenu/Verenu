//! When **Sync now** may say that it is done. Two sessions are moved by hand, one message at a
//! time, so that the other device is always slower than this one. A is where somebody pressed it.

use super::super::link_tests::{join, join_until, Device, A, B};
use super::super::tests::TestHost;
use super::hold_tests::{finish, session};
use super::*;
use crate::data::db;

/// A pair that is up to date, over a line or over a connection. Messages stay small.
fn sessions<'a>(a: &'a Device, b: &'a Device, line: bool) -> (Session<'a>, Session<'a>) {
    let (mut left, mut right) = (session(a, B), session(b, A));
    finish(&mut left, &mut right);
    let line = line.then_some(Line { trouble: false, window: super::super::line::PACKET, round_trip: None });
    for side in [&mut left, &mut right] { (side.line, side.window.limit, side.counted) = (line, 4 << 10, false); }
    (left, right)
}

fn press(session: &mut Session) -> oneshot::Receiver<()> {
    let (done, finished) = oneshot::channel();
    session.look = true;
    let had = session.has_now().unwrap();
    session.asks.push(Ask { number: u64::MAX, had, question: None, here: false, incomplete: false, done });
    finished
}

/// Moves one message, which is saved at once. False if there was none.
fn pass(from: &mut Session, to: &mut Session) -> bool {
    let Some(message) = from.next_frame().unwrap() else { return false };
    let frame = to.read(message).unwrap();
    let (saved, _) = to.take(frame, &mut |_| {}).unwrap();
    let saved = saved + to.save_held(&mut |_| {}).unwrap();
    if from.line.is_some() { from.answered(saved as u64).unwrap(); }
    true
}

/// Returns how many messages the other device sent until the answer. `meanwhile` runs before each one.
fn until_answered(a: &mut Session, b: &mut Session, mut answer: oneshot::Receiver<()>, mut meanwhile: impl FnMut()) -> usize {
    for sent in 0..300 {
        while pass(a, b) {}
        a.answer_asks();
        if answer.try_recv().is_ok() { return sent; }
        meanwhile();
        b.look = true;
        pass(b, a);
    }
    panic!("no answer");
}

fn words(device: &Device, count: usize) { for index in 0..count { device.word(&format!("Word{index}")); } }

/// Three changes each. Random text hardly gets smaller, so they take several messages.
fn dictations(device: &Device, count: usize) {
    for _ in 0..count { device.dictate(&std::array::from_fn::<_, 20, _>(|_| uuid::Uuid::new_v4().to_string()).join(" "), "A note."); }
}

const DICTATIONS: &str = "SELECT COUNT(*) FROM transcriptions";

#[test]
fn the_answer_waits_for_every_batch_of_new_changes() {
    for line in [false, true] {
        let (a, b) = (Device::new(A), Device::new(B));
        a.pair(&b);
        let (mut left, mut right) = sessions(&a, &b, line);
        dictations(&b, 15);
        a.word("Here");
        let answer = press(&mut left);
        let sent = until_answered(&mut left, &mut right, answer, || {});
        assert_eq!(a.count(DICTATIONS), 15, "line {line}: done after {sent} messages");
        assert!(sent > 2 && !right.counted, "line {line}: the changes have to come in several batches");
        drop((left, right));
        assert_eq!(a.contents(), b.contents());
    }
}

#[test]
fn the_answer_waits_for_history_that_has_not_started() {
    for line in [false, true] {
        let (a, b) = (Device::new(A), Device::new(B));
        a.pair(&b);
        let (mut left, mut right) = sessions(&a, &b, line);
        words(&b, 300);
        let answer = press(&mut left);
        let sent = until_answered(&mut left, &mut right, answer, || {});
        assert_eq!(a.count("SELECT COUNT(*) FROM dictionary"), 300, "line {line}: done after {sent} messages");
        assert!(right.counted, "line {line}: it has to be history");
    }
}

#[test]
fn the_answer_waits_for_settings_and_for_rows_that_are_sent_again() {
    for line in [false, true] {
        let (a, b) = (Device::new(A), Device::new(B));
        a.pair(&b);
        let context = db::insert_context_returning(&b.db, "Mail", None, None, None, Some("Keep the greeting and the closing."), false).unwrap().id;
        let (mut left, mut right) = sessions(&a, &b, line);
        // A no longer has the version that the next edit builds on.
        a.db.lock().unwrap().execute("DELETE FROM sync_shapes", []).unwrap();
        db::update_context(&b.db, context, "Work mail").unwrap();
        b.host.settings.lock().unwrap().insert("default_tone".into(), "formal".into());
        b.host.stamps.lock().unwrap().insert("default_tone".into(), (sync_store::now_ms(), B.into()));
        let answer = press(&mut left);
        until_answered(&mut left, &mut right, answer, || {});
        assert_eq!(left.asked_all, 2, "line {line}: the row has to be asked for");
        assert_eq!(a.count("SELECT COUNT(*) FROM contexts WHERE name='Work mail'"), 1, "line {line}");
        assert_eq!(a.host.settings.lock().unwrap().get("default_tone"), Some(&"formal".into()), "line {line}");
    }
}

#[test]
fn someone_who_keeps_dictating_does_not_hold_up_the_answer() {
    for line in [false, true] {
        let (a, b) = (Device::new(A), Device::new(B));
        a.pair(&b);
        let (mut left, mut right) = sessions(&a, &b, line);
        words(&b, 300);
        let mut later = 0;
        let answer = press(&mut left);
        until_answered(&mut left, &mut right, answer, || { later += 1; if later % 2 == 0 { b.dictate(&format!("later {later}"), "Later."); } });
        assert!(later > 4, "line {line}: nobody dictated meanwhile");
        assert_eq!(a.count("SELECT COUNT(*) FROM dictionary"), 300, "line {line}");
    }
}

/// New changes fill every message, so history never has one to itself. Or there are always so
/// many more that they would be history themselves.
#[test]
fn new_changes_in_every_message_do_not_hold_up_history() {
    for (line, count) in [(false, 4), (true, 4), (false, 20), (true, 20)] {
        let (a, b) = (Device::new(A), Device::new(B));
        a.pair(&b);
        let (mut left, mut right) = sessions(&a, &b, line);
        words(&b, 300);
        let answer = press(&mut left);
        until_answered(&mut left, &mut right, answer, || dictations(&b, count));
        assert_eq!(a.count("SELECT COUNT(*) FROM dictionary"), 300, "line {line}, {count} at a time");
    }
}

/// A first sync, where cleaning up the log does not look at what the other device still needs.
#[test]
fn the_answer_waits_for_history_that_changed_again() {
    for line in [false, true] {
        let (a, b) = (Device::new(A), Device::new(B));
        a.pair(&b);
        let (mut left, mut right) = sessions(&a, &b, line);
        words(&b, 60);
        let mut answer = press(&mut left);
        while pass(&mut left, &mut right) {}
        // Long rows, so eight in a message.
        let mut next = |left: &mut Session| { (right.row_bytes, right.look) = (10_000.0, true); pass(&mut right, left); while pass(left, &mut right) {} right.backfill.is_some() };
        for _ in 0..6 { assert!(next(&mut left), "line {line}: history has to go on"); }
        // Enough that the new version still waits when history ends.
        dictations(&b, 30);
        {
            let conn = b.db.lock().unwrap();
            conn.execute("UPDATE sync_peers SET needs_snapshot=1", []).unwrap();
            conn.execute("UPDATE dictionary SET term='Changed' WHERE term='Word59'", []).unwrap();
            sync_store::compact_log(&conn).unwrap();
        }
        let done = (0..50).any(|_| { next(&mut left); left.answer_asks(); answer.try_recv().is_ok() });
        assert!(done, "line {line}: no answer");
        assert_eq!(a.count("SELECT COUNT(*) FROM dictionary WHERE term='Changed'"), 1, "line {line}: done too early");
    }
}

/// The other device confirmed the question and went silent before its answer.
#[test]
fn giving_up_does_not_count_as_in_sync_until_the_answer() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    let (mut left, mut right) = sessions(&a, &b, true);
    let mut settled = Vec::new();
    let answer = press(&mut left);
    while pass(&mut left, &mut right) {}
    left.report(&mut |event| settled.push(matches!(event, Event::Settled))).unwrap();
    drop(answer);
    left.answer_asks();
    left.report(&mut |event| settled.push(matches!(event, Event::Settled))).unwrap();
    assert!(left.asks.is_empty() && !settled.contains(&true), "{settled:?}");
    // It is back and confirms something. What it still has comes before its answer.
    left.hear();
    left.report(&mut |event| settled.push(matches!(event, Event::Settled))).unwrap();
    assert!(!settled.contains(&true), "{settled:?}");
    while pass(&mut right, &mut left) {}
    left.report(&mut |event| settled.push(matches!(event, Event::Settled))).unwrap();
    assert_eq!(settled.last(), Some(&true));
}

/// The other device answers, and what it needs again whole is still on its way to it.
#[test]
fn the_answer_waits_until_the_other_device_has_rows_that_are_sent_again() {
    for line in [false, true] {
        let (a, b) = (Device::new(A), Device::new(B));
        a.pair(&b);
        let context = db::insert_context_returning(&a.db, "Mail", None, None, None, Some("Keep the greeting and the closing."), false).unwrap().id;
        let (mut left, mut right) = sessions(&a, &b, line);
        b.db.lock().unwrap().execute("DELETE FROM sync_shapes", []).unwrap();
        db::update_context(&a.db, context, "Work mail").unwrap();
        let mut answer = press(&mut left);
        // The edit and the question arrive before the other device says that it needs the row.
        while pass(&mut left, &mut right) {}
        let answered = (0..50).any(|_| {
            while pass(&mut right, &mut left) {}
            left.answer_asks();
            let answered = answer.try_recv().is_ok();
            if !answered { pass(&mut left, &mut right); }
            answered
        });
        assert!(answered, "line {line}: no answer");
        assert_eq!(b.count("SELECT COUNT(*) FROM contexts WHERE name='Work mail'"), 1, "line {line}");
    }
}

/// More arrives on this device than one message holds, before every message.
#[test]
fn someone_who_keeps_adding_here_does_not_hold_up_the_question() {
    for line in [false, true] {
        let (a, b) = (Device::new(A), Device::new(B));
        a.pair(&b);
        let (mut left, mut right) = sessions(&a, &b, line);
        b.word("There");
        dictations(&a, 4);
        let mut answer = press(&mut left);
        let done = (0..40).any(|_| {
            dictations(&a, 4);
            left.look = true;
            pass(&mut left, &mut right);
            while pass(&mut right, &mut left) {}
            left.answer_asks();
            answer.try_recv().is_ok()
        });
        assert!(done, "line {line}: no answer");
        assert!(left.look && b.count(DICTATIONS) >= 4, "line {line}: the queue has to stay full");
        assert_eq!(a.count("SELECT COUNT(*) FROM dictionary WHERE term='There'"), 1, "line {line}");
    }
}

/// Only the newest version of a row is sent, and that one comes after what was asked for.
#[test]
fn the_answer_waits_for_a_row_that_changed_again_before_it_was_sent() {
    for line in [false, true] {
        let (a, b) = (Device::new(A), Device::new(B));
        a.pair(&b);
        let (mut left, mut right) = sessions(&a, &b, line);
        let context = db::insert_context_returning(&b.db, "Mail", None, None, None, None, false).unwrap().id;
        let answer = press(&mut left);
        while pass(&mut left, &mut right) {}
        dictations(&b, 12);
        db::update_context(&b.db, context, "Work mail").unwrap();
        // Another device has everything, so entries that were replaced are cleaned up.
        let sent = until_answered(&mut left, &mut right, answer, || { sync_store::compact_log(&b.db.lock().unwrap()).unwrap(); });
        assert_eq!(a.count("SELECT COUNT(*) FROM contexts WHERE name='Work mail'"), 1, "line {line}: done after {sent} messages");
    }
}

/// A version that does not know the question must not get it. It answers as it always did.
#[test]
fn an_older_device_is_not_asked() {
    for line in [false, true] {
        let (a, mut b) = (Device::new(A), Device::new(B));
        let mut older = TestHost::new(B);
        older.set_data_versions((SAYS_ALL_SENT - 1, 1));
        b.host = Arc::new(older);
        a.pair(&b);
        let (mut left, mut right) = sessions(&a, &b, line);
        dictations(&a, 5);
        dictations(&b, 5);
        let answer = press(&mut left);
        until_answered(&mut left, &mut right, answer, || {});
        assert_eq!((left.answered_all, b.count(DICTATIONS)), (0, 10), "line {line}");
        for _ in 0..50 { left.look = true; pass(&mut left, &mut right); right.look = true; pass(&mut right, &mut left); }
        drop((left, right));
        assert_eq!(a.contents(), b.contents());
    }
}

#[test]
fn a_link_that_ends_halfway_is_never_done() {
    for line in [false, true] {
        let (a, b) = (Device::new(A), Device::new(B));
        a.pair(&b);
        let (mut left, mut right) = sessions(&a, &b, line);
        dictations(&b, 15);
        let mut answer = press(&mut left);
        right.look = true;
        while pass(&mut left, &mut right) {}
        pass(&mut right, &mut left);
        pass(&mut left, &mut right);
        left.answer_asks();
        let arrived = a.count(DICTATIONS);
        assert!(arrived > 0 && arrived < 15, "line {line}: {arrived}");
        assert_eq!(answer.try_recv(), Err(oneshot::error::TryRecvError::Empty), "line {line}");
        drop(left);
        assert_eq!(answer.try_recv(), Err(oneshot::error::TryRecvError::Closed), "line {line}");
    }
}

#[tokio::test]
async fn a_connection_that_breaks_fails_with_the_usual_reason() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    for index in 0..300 { b.dictate(&format!("{index} {}", uuid::Uuid::new_v4()), "A note."); }
    let link = join_until(&a, &b, 4000);
    let error = tokio::time::timeout(Duration::from_secs(20), link.handles[0].flush()).await.unwrap().unwrap_err();
    assert_eq!(Reason::of(&error), Reason::Interrupted);
    assert!(a.count("SELECT COUNT(*) FROM transcriptions") < 300);
    link.breaks().await;
}

/// The system may keep a connection open for an app that no longer runs.
#[tokio::test(start_paused = true)]
async fn a_device_that_says_nothing_any_more_ends_the_wait() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    let (left, _right) = sessions(&a, &b, false);
    let (handle, control) = control(Box::new(|| None), Setup::default());
    let (_changes, changed) = watch::channel(0);
    let synced = || a.db.lock().unwrap().query_row("SELECT last_sync_at FROM sync_peers", [], |r| r.get::<_, Option<String>>(0)).unwrap();
    a.db.lock().unwrap().execute("UPDATE sync_peers SET last_sync_at='2020-01-01 00:00:00'", []).unwrap();
    // An idle hour before that does not count.
    let press = async { tokio::time::sleep(Duration::from_secs(3600)).await; let at = Instant::now(); (tokio::time::timeout(STUCK * 5, handle.flush()).await.expect("it waits forever"), at.elapsed()) };
    let (result, took) = tokio::select! {
        result = press => result,
        _ = work(left, futures_util::stream::pending(), |_| {}, changed, control, |_| {}) => panic!("the link ended"),
    };
    assert_eq!(Reason::of(&result.unwrap_err()), Reason::Interrupted);
    assert!(took >= STUCK && took < STUCK + CHORES * 2, "{took:?}");
    assert_eq!(synced().as_deref(), Some("2020-01-01 00:00:00"), "nothing was synced");
}

/// A request and its answer, and nothing afterwards.
#[tokio::test]
async fn the_question_costs_a_few_bytes_and_only_when_asked() {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    let link = join(&a, &b);
    link.flush().await;
    let before = link.total();
    link.handles[0].flush().await.unwrap();
    let cost = link.total() - before;
    assert!(cost < 15, "{cost} bytes");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(link.total(), before + cost);
    link.close().await;
}
