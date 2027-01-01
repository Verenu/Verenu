//! Pages of old history that are kept for a moment and saved together. The two sessions here
//! are moved by hand, so that a cut lands exactly between arriving and being saved.

use super::super::link_tests::{Device, A, B};
use super::*;

const RAW: &str = "so um can you send the kitchen measurements to the carpenter before friday";
const CLEAN: &str = "Can you send the kitchen measurements to the carpenter before Friday?";

pub(super) fn session<'a>(device: &'a Device, peer: &'static str) -> Session<'a> {
    let setup = Setup { card: None, teach: Arc::default(), ..Setup::default() };
    let line = Some(Line { trouble: false, window: 31 * super::super::line::PACKET, round_trip: None });
    Session::new(&device.db, device.host.as_ref(), peer, None, line, Box::new(|| None), setup).unwrap()
}

/// Hands over everything one side has to say. Returns the pages that are kept afterwards.
fn pass(from: &mut Session, to: &mut Session, pages: usize) -> usize {
    while to.held.pages.len() < pages {
        let Some(message) = from.next_frame().unwrap() else { break };
        let frame = to.read(message).unwrap();
        let (saved, _) = to.take(frame, &mut |_| {}).unwrap();
        assert!(to.held.rows <= HOLD_ROWS && to.held.bytes <= HOLD_BYTES, "{} rows, {} bytes", to.held.rows, to.held.bytes);
        if saved > 0 { from.answered(saved as u64).unwrap(); }
    }
    to.held.pages.len()
}

pub(super) fn finish<'a>(a: &mut Session<'a>, b: &mut Session<'a>) {
    for _ in 0..1000 {
        let before = (a.sent, b.sent);
        for turn in 0..2 {
            let (from, to) = if turn == 0 { (&mut *a, &mut *b) } else { (&mut *b, &mut *a) };
            pass(from, to, usize::MAX);
            let saved = to.save_held(&mut |_| {}).unwrap();
            if saved > 0 { from.answered(saved as u64).unwrap(); }
        }
        if before == (a.sent, b.sent) { return; }
    }
    panic!("the two sessions never finish");
}

fn devices(dictations: usize, words: usize) -> (Device, Device) {
    let (a, b) = (Device::new(A), Device::new(B));
    a.pair(&b);
    for index in 0..dictations { a.dictate(&format!("{index} {RAW}"), &format!("{index} {CLEAN}{}", " again".repeat(words))); }
    (a, b)
}

#[test]
fn a_cut_between_arriving_and_saving_loses_and_repeats_nothing() {
    let (a, b) = devices(2400, 0);
    let (mut cuts, mut most) = (0, 0);
    let usual = b.count("PRAGMA cache_size");
    loop {
        let (mut left, mut right) = (session(&a, B), session(&b, A));
        pass(&mut right, &mut left, 1);
        // The first message greets, and the pages after it stay unsaved.
        let kept = pass(&mut left, &mut right, 1 + cuts % 3);
        let (rows, saved) = (right.held.rows, b.count("SELECT COUNT(*) FROM sync_log"));
        drop((left, right));
        assert_eq!(b.count("SELECT COUNT(*) FROM sync_log"), saved, "a cut saved something");
        most = most.max(rows);
        cuts += 1;
        if cuts == 5 { a.dictate("a late one", "A late one."); }
        // Moves on by a little, so that the next cut hits another place.
        let (mut left, mut right) = (session(&a, B), session(&b, A));
        pass(&mut right, &mut left, 1);
        pass(&mut left, &mut right, 1);
        let saved = right.save_held(&mut |_| {}).unwrap();
        assert_eq!(b.count("PRAGMA cache_size"), usual, "other sessions share the cache");
        left.answered(saved as u64).unwrap();
        if kept == 0 || cuts > 40 { break; }
    }
    assert!(cuts > 8 && most > MAX_ROWS, "{cuts} cuts, at most {most} rows unsaved");
    let (mut left, mut right) = (session(&a, B), session(&b, A));
    finish(&mut left, &mut right);
    drop((left, right));
    assert_eq!(b.count("PRAGMA cache_size"), usual, "the usual cache comes back");
    assert_eq!(b.count("SELECT COUNT(*) FROM transcriptions"), 2401);
    assert_eq!(b.count("SELECT COUNT(*) FROM api_calls"), a.count("SELECT COUNT(*) FROM api_calls"));
    assert_eq!(a.contents(), b.contents());
}

#[test]
fn unsaved_pages_have_a_limit_in_bytes() {
    // About 6 KB of text each, so that the bytes run out long before the rows do.
    let (a, b) = devices(300, 1000);
    let (mut left, mut right) = (session(&a, B), session(&b, A));
    // They pack so well that a page could have the most rows.
    left.line = Some(Line { trouble: false, window: 4 << 20, round_trip: None });
    finish(&mut left, &mut right);
    drop((left, right));
    assert_eq!(a.contents(), b.contents());
}

#[test]
fn a_device_that_is_slow_to_save_is_no_slow_network() {
    let quick = Some(Duration::from_millis(3));
    let mut window = Window { limit: 12 << 10, fastest: None };
    window.answered(5000, Duration::from_millis(5), quick);
    for _ in 0..10 { window.answered(5000, Duration::from_millis(900), quick); }
    assert_eq!(window.limit, (12 << 10) + 11 * 5000, "saving slowed the sender down");
    for _ in 0..10 { window.answered(5000, Duration::from_secs(3), quick); }
    assert_eq!(window.limit, (12 << 10) + 11 * 5000, "the queue at a slow device grows without end");
    for _ in 0..10 { window.answered(5000, Duration::from_secs(4), quick); }
    assert!(window.limit < 12 << 10, "a device that became slow keeps a long queue");
    window.limit = (12 << 10) + 11 * 5000;
    window.answered(5000, Duration::from_secs(3), Some(Duration::from_millis(700)));
    assert!(window.limit < (12 << 10) + 11 * 5000, "a slow network has to shrink the window");
}

#[test]
fn a_report_has_numbers_and_nothing_else() {
    let (a, b) = devices(3, 0);
    let (mut left, mut right) = (session(&a, B), session(&b, A));
    finish(&mut left, &mut right);
    let report = left.tally.report("complete").unwrap();
    assert!(left.tally.sent_rows >= 6 && left.tally.sent > 0, "{report}");
    let words = report.split(|letter: char| !letter.is_ascii_alphabetic()).filter(|word| !word.is_empty()).collect::<Vec<_>>();
    assert_eq!(words, ["sync", "complete", "after", "ms", "sent", "records", "in", "bytes", "received", "records", "in", "bytes"]);
    assert!(Tally::new().report("complete").is_none(), "an idle link has nothing to report");
}

#[test]
fn a_kept_change_comes_back_exactly() {
    let payload = serde_json::json!({ "text": "tea \u{1F375} \"for\" two\n", "count": i64::MAX, "speed": 0.1 + 0.2, "none": null, "list": [1, "two"] });
    for payload in [payload.clone(), { let mut whole = payload; whole["speed"] = 7.into(); whole }] {
        let op = SyncOp { table: "contexts".into(), row_uuid: A.into(), op: "upsert".into(), ts_ms: 1, origin: B.into(), origin_seq: 2, payload: Some(payload.clone()) };
        let kept = Kept::new(Page { place: Backfill::new(0, 9), ops: vec![Change { op, base: None, patch: None }] });
        assert!(kept.bytes() >= payload.to_string().len());
        assert_eq!(kept.open().unwrap()[0].op.payload, Some(payload));
    }
}

#[tokio::test]
async fn a_link_that_is_closed_saves_nothing_more() {
    let (a, b) = devices(300, 0);
    let (mut left, mut right) = (session(&a, B), session(&b, A));
    pass(&mut right, &mut left, 1);
    assert_eq!(pass(&mut left, &mut right, 1), 1);
    let saved = b.count("SELECT COUNT(*) FROM sync_log");
    let (handle, control) = control(Box::new(|| None), Setup::default());
    handle.close();
    let (_changes, changed) = watch::channel(0);
    assert!(work(right, futures_util::stream::pending(), |_| {}, changed, control, |_| {}).await.unwrap());
    assert_eq!(b.count("SELECT COUNT(*) FROM sync_log"), saved);
}

/// A pair moves from its first connection to a line as soon as nothing is left to do.
#[test]
fn a_connection_is_done_only_when_the_other_device_has_saved_everything() {
    let (a, b) = devices(300, 0);
    let (mut left, mut right) = (session(&a, B), session(&b, A));
    (left.line, right.line) = (None, None);
    let settled = |session: &mut Session| { session.report(&mut |_| {}); session.settled };
    let mut waited = 0;
    for _ in 0..1000 {
        let mut quiet = true;
        while let Some(message) = left.next_frame().unwrap() {
            quiet = false;
            let frame = right.read(message).unwrap();
            right.take(frame, &mut |_| {}).unwrap();
            if !right.held.pages.is_empty() { assert!(!settled(&mut right), "done before everything was saved"); }
        }
        if left.unanswered.iter().any(|sent| sent.asked) { assert!(!settled(&mut left), "done before the other device was"); waited += 1; }
        right.save_held(&mut |_| {}).unwrap();
        while let Some(message) = right.next_frame().unwrap() {
            quiet = false;
            let frame = left.read(message).unwrap();
            left.take(frame, &mut |_| {}).unwrap();
        }
        if quiet { break; }
    }
    assert!(waited > 0 && settled(&mut left) && settled(&mut right), "waited {waited} times");
    drop((left, right));
    assert_eq!(a.contents(), b.contents());
}

/// It asks for a receipt every time and never confirms one. Afterwards it does, and nothing is missing.
#[tokio::test(start_paused = true)]
async fn receipts_that_nobody_confirms_do_not_pile_up() {
    let (a, b) = devices(0, 0);
    let (mut left, mut right) = (session(&a, B), session(&b, A));
    (left.line, right.line) = (None, None);
    let mut unread = Vec::new();
    for _ in 0..MOST_UNANSWERED + 500 {
        let message = right.write(Frame { want_ack: true, ..Frame::default() }).unwrap();
        let frame = left.read(message).unwrap();
        left.take(frame, &mut |_| {}).unwrap();
        while let Some(message) = left.next_frame().unwrap() { unread.push(message); }
    }
    assert_eq!((left.unanswered.len(), unread.len()), (MOST_UNANSWERED, MOST_UNANSWERED));
    a.word("Gdynia");
    left.look = true;
    tokio::time::advance(STUCK / 2).await;
    assert!(left.next_frame().unwrap().is_none());
    for message in unread { let frame = right.read(message).unwrap(); right.take(frame, &mut |_| {}).unwrap(); }
    right.answer_now = true;
    for _ in 0..10 {
        while let Some(message) = right.next_frame().unwrap() { let frame = left.read(message).unwrap(); left.take(frame, &mut |_| {}).unwrap(); }
        while let Some(message) = left.next_frame().unwrap() { let frame = right.read(message).unwrap(); right.take(frame, &mut |_| {}).unwrap(); }
        for side in [&mut left, &mut right] { side.save_held(&mut |_| {}).unwrap(); }
    }
    assert!(left.unanswered.len() < 10 && right.unanswered.len() < 10, "{} {}", left.unanswered.len(), right.unanswered.len());
    assert_eq!(b.count("SELECT COUNT(*) FROM dictionary WHERE term = 'Gdynia'"), 1);
    // With a device that never does, the link starts over.
    while left.next_frame().unwrap().is_some() || !left.is_full() { left.answer_now = true; }
    tokio::time::advance(STUCK).await;
    assert!(left.next_frame().is_err());
}
