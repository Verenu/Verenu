//! Two devices that are linked through a third one, over real links.

use std::time::Duration;

use rusqlite::params;

use super::introductions::{self, Introduction, LIFE_MS};
use super::link_tests::{join, Device, Joined, A, B, C, CLEAN, RAW};
use super::store as sync_store;
use crate::data::db;

/// The one in the middle. `A` asks for `C` in most tests.
const HUB: &str = B;

fn print_of(uuid: &str) -> String { uuid.replace('-', "").repeat(2) }

fn pair(a: &Device, b: &Device) {
    for (own, other, name) in [(a, b, b.uuid), (b, a, a.uuid)] {
        sync_store::upsert_peer(&own.db.lock().unwrap(), other.uuid, &format!("Device {}", &name[..1]), &print_of(other.uuid)).unwrap();
    }
}

fn now() -> i64 { sync_store::now_ms() }

impl Device {
    fn found(&self) -> Vec<Introduction> { introductions::list(&self.db.lock().unwrap(), self.uuid, now(), |_| false).unwrap() }
    /// The state of a device that is not paired, or nothing.
    fn sees(&self, other: &str) -> Option<String> { self.found().into_iter().find(|found| found.uuid == other).map(|found| found.state) }
    fn agree(&self, other: &str) { introductions::agree(&self.db.lock().unwrap(), other, now(), |_| true).unwrap(); self.poke(); }
    fn decline(&self, other: &str) { introductions::decline(&self.db.lock().unwrap(), other).unwrap(); self.poke(); }
    fn key_of(&self, other: &str) -> Option<String> { sync_store::get_peer(&self.db.lock().unwrap(), other).unwrap().map(|peer| peer.cert_fp) }
    fn run(&self, sql: &str) { self.db.lock().unwrap().execute(sql, []).unwrap(); }
    async fn waits_until(&self, what: &str, wanted: impl Fn(&Self) -> bool) {
        let started = std::time::Instant::now();
        while !wanted(self) {
            assert!(started.elapsed() < Duration::from_secs(10), "{}: {what}, but sees {:?}", &self.uuid[..1], self.found());
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

struct Three { a: Device, hub: Device, c: Device }

impl Three {
    fn new() -> Self {
        let three = Self { a: Device::new(A), hub: Device::new(HUB), c: Device::new(C) };
        pair(&three.a, &three.hub);
        pair(&three.c, &three.hub);
        three
    }
    /// Both links are up, and both ends have heard of each other.
    async fn meet(&self) -> (Joined, Joined) {
        let links = (join(&self.a, &self.hub), join(&self.c, &self.hub));
        self.a.waits_until("hears of the other", |a| a.sees(C).is_some()).await;
        self.c.waits_until("hears of the other", |c| c.sees(A).is_some()).await;
        links
    }
    fn is_linked(&self) -> bool { self.a.key_of(C).is_some() && self.c.key_of(A).is_some() }
    fn is_half_linked(&self) -> bool { self.a.key_of(C).is_some() || self.c.key_of(A).is_some() }
}

async fn pause() { tokio::time::sleep(Duration::from_millis(250)).await; }

#[tokio::test]
async fn two_taps_link_two_devices_and_one_does_not() {
    let three = Three::new();
    let _links = three.meet().await;
    let found = &three.a.found()[0];
    assert_eq!((found.name.as_str(), found.via.as_str(), found.state.as_str(), found.quiet), ("Device 7", "Device e", "known", false));
    three.a.agree(C);
    assert_eq!(three.a.sees(C).as_deref(), Some("asked"));
    three.c.waits_until("is asked", |c| c.sees(A).as_deref() == Some("asks")).await;
    pause().await;
    assert!(!three.is_half_linked(), "nobody has answered yet");
    three.c.agree(A);
    three.a.waits_until("is linked", |_| three.is_linked()).await;
    assert_eq!((three.a.key_of(C), three.c.key_of(A)), (Some(print_of(C)), Some(print_of(A))));
    // The same name for the pair on both sides, so that either can end it.
    let name = |device: &Device, other: &str| sync_store::pairing_id(&device.db.lock().unwrap(), other).unwrap().unwrap();
    assert!(name(&three.a, C).is_some() && name(&three.a, C) == name(&three.c, A));
    pause().await;
    for table in ["sync_requests", "sync_letters", "sync_links"] {
        for device in [&three.a, &three.hub, &three.c] { assert_eq!(device.count(&format!("SELECT COUNT(*) FROM {table}")), 0, "{table}"); }
    }
    // Until they have met, neither tells others about the other one.
    assert_eq!(introductions::introduced_by(&three.a.db.lock().unwrap(), C).as_deref(), Some("Device e"));
    assert!(introductions::met(&three.a.db.lock().unwrap(), C).unwrap());
    assert!(!introductions::met(&three.a.db.lock().unwrap(), C).unwrap());
}

#[tokio::test]
async fn everything_waits_for_whoever_is_away() {
    let three = Three::new();
    let (a, c) = three.meet().await;
    a.close().await;
    c.close().await;
    // Each link is up alone, one after the other, and every device starts anew in between.
    three.a.agree(C);
    let a = join(&three.a, &three.hub);
    three.hub.waits_until("has the request", |hub| hub.count("SELECT COUNT(*) FROM sync_requests") == 1).await;
    a.close().await;
    let c = join(&three.hub, &three.c);
    three.c.waits_until("is asked", |c| c.sees(A).as_deref() == Some("asks")).await;
    c.close().await;
    three.c.agree(A);
    assert_eq!(three.c.sees(A).as_deref(), Some("answered"));
    let c = join(&three.c, &three.hub);
    three.c.waits_until("is linked", |c| c.key_of(A).is_some()).await;
    c.close().await;
    assert!(three.a.key_of(C).is_none());
    let a = join(&three.hub, &three.a);
    three.a.waits_until("is linked", |a| a.key_of(C).is_some()).await;
    a.close().await;
}

#[tokio::test]
async fn both_can_tap_at_the_same_moment() {
    for apart in [false, true] {
        let three = Three::new();
        let (a, c) = three.meet().await;
        if apart {
            // Neither request has reached the device in the middle when the other one is made.
            a.close().await;
            c.close().await;
            three.a.agree(C);
            three.c.agree(A);
            let _links = (join(&three.a, &three.hub), join(&three.c, &three.hub));
            three.a.waits_until("is linked", |_| three.is_linked()).await;
        } else {
            three.a.agree(C);
            three.c.agree(A);
            three.a.waits_until("is linked", |_| three.is_linked()).await;
        }
        let name = |device: &Device, other: &str| sync_store::pairing_id(&device.db.lock().unwrap(), other).unwrap().unwrap();
        assert_eq!(name(&three.a, C), name(&three.c, A));
    }
}

#[tokio::test]
async fn two_requests_through_different_devices_meet() {
    let three = Three::new();
    let other = Device::new("44444444-4444-4444-8444-444444444444");
    pair(&three.a, &other);
    pair(&three.c, &other);
    let _links = (three.meet().await, join(&three.a, &other), join(&three.c, &other));
    for device in [&three.a, &three.c] { device.waits_until("hears twice", |device| device.count("SELECT COUNT(*) FROM sync_suggested WHERE device_uuid IN ('11111111-1111-4111-8111-111111111111','77777777-7777-4777-8777-777777777777')") == 2).await; }
    introductions::agree(&three.a.db.lock().unwrap(), C, now(), |via| via == HUB).unwrap();
    introductions::agree(&three.c.db.lock().unwrap(), A, now(), |via| via == other.uuid).unwrap();
    three.a.poke();
    three.c.poke();
    three.a.waits_until("is linked", |_| three.is_linked()).await;
}

#[tokio::test]
async fn a_no_is_passed_on_and_not_asked_again_by_itself() {
    let three = Three::new();
    let _links = three.meet().await;
    three.a.agree(C);
    three.c.waits_until("is asked", |c| c.sees(A).as_deref() == Some("asks")).await;
    three.c.decline(A);
    three.a.waits_until("hears the no", |a| a.sees(C).as_deref() == Some("declined")).await;
    assert!(three.c.found()[0].quiet, "it is only offered where somebody looks for it");
    assert!(!three.is_half_linked());
    three.a.decline(C);
    assert!(three.a.found()[0].quiet);
    // Both can still start it.
    three.c.agree(A);
    three.a.waits_until("is asked", |a| a.sees(C).as_deref() == Some("asks")).await;
    // And take it back.
    three.c.decline(A);
    three.a.waits_until("is no longer asked", |a| a.sees(C).as_deref() == Some("known")).await;
    three.a.agree(C);
    three.c.waits_until("is asked", |c| c.sees(A).as_deref() == Some("asks")).await;
    three.c.agree(A);
    three.a.waits_until("is linked", |_| three.is_linked()).await;
}

#[tokio::test]
async fn a_request_dies_with_the_pair_that_carries_it() {
    // Whoever removes it, before the second tap or right after it.
    for (who, answered) in [(HUB, false), (HUB, true), (A, false), (A, true), (C, false), (C, true)] {
        let three = Three::new();
        let (a, c) = three.meet().await;
        three.a.agree(C);
        three.c.waits_until("is asked", |c| c.sees(A).as_deref() == Some("asks")).await;
        a.close().await;
        c.close().await;
        if answered { three.c.agree(A); }
        match who {
            HUB => { sync_store::remove_peer(&three.hub.db.lock().unwrap(), A).unwrap(); }
            A => { sync_store::remove_peer(&three.a.db.lock().unwrap(), HUB).unwrap(); sync_store::remove_peer(&three.hub.db.lock().unwrap(), A).unwrap(); }
            _ => { sync_store::remove_peer(&three.c.db.lock().unwrap(), HUB).unwrap(); sync_store::remove_peer(&three.hub.db.lock().unwrap(), C).unwrap(); }
        }
        // Paired anew by hand, the old request is still dead.
        if who != HUB { pair(if who == A { &three.a } else { &three.c }, &three.hub); }
        let _c = join(&three.c, &three.hub);
        let _a = (who != HUB).then(|| join(&three.a, &three.hub));
        pause().await;
        if !answered { let _ = introductions::agree(&three.c.db.lock().unwrap(), A, now(), |_| true); three.c.run("DELETE FROM sync_letters WHERE body LIKE '{\"ask\"%'"); three.c.poke(); }
        pause().await;
        assert!(!three.is_half_linked(), "removed by {who}, answered: {answered}");
    }
}

#[tokio::test]
async fn time_runs_out_on_every_device() {
    let three = Three::new();
    let (a, c) = three.meet().await;
    three.a.agree(C);
    three.c.waits_until("is asked", |c| c.sees(A).as_deref() == Some("asks")).await;
    a.close().await;
    c.close().await;
    let expire = |device: &Device, at: i64| introductions::expire(&device.db.lock().unwrap(), at).unwrap();
    for device in [&three.a, &three.hub, &three.c] { assert_eq!(expire(device, now() + LIFE_MS - 60_000), (vec![], false)); }
    // A yes that comes a moment too late counts for nothing.
    three.hub.run("UPDATE sync_requests SET until_ms=1");
    three.c.agree(A);
    let link = join(&three.c, &three.hub);
    three.c.waits_until("hears that it is over", |c| c.sees(A).as_deref() == Some("known")).await;
    link.close().await;
    assert_eq!(expire(&three.a, now() + LIFE_MS + 1000), (vec![], true));
    assert_eq!(three.a.sees(C).as_deref(), Some("expired"));
    assert!(expire(&three.hub, now()).1);
    // A clock that was set back a month does not give it another month.
    three.a.agree(C);
    assert!(expire(&three.a, now() - 30 * 86_400_000).1);
    assert!(!three.is_half_linked());
}

#[tokio::test]
async fn devices_that_never_meet_are_not_a_pair_for_long() {
    let three = Three::new();
    let _links = three.meet().await;
    three.a.agree(C);
    three.c.waits_until("is asked", |c| c.sees(A).is_some_and(|state| state == "asks")).await;
    three.c.agree(A);
    three.a.waits_until("is linked", |_| three.is_linked()).await;
    introductions::met(&three.c.db.lock().unwrap(), A).unwrap();
    let later = now() + LIFE_MS + 1000;
    assert_eq!(introductions::expire(&three.a.db.lock().unwrap(), later).unwrap(), (vec![C.to_string()], true));
    assert!(three.a.key_of(C).is_none());
    assert_eq!(three.a.sees(C).as_deref(), Some("unmet"));
    assert_eq!(introductions::expire(&three.c.db.lock().unwrap(), later).unwrap(), (vec![], false), "the one that met it keeps the pair");
}

#[tokio::test]
async fn older_devices_are_left_out_of_it() {
    // The bench runs a real older build in the middle. Here it would be this one's code.
    for old in [0, 2] {
        let mut three = Three::new();
        let device = [&mut three.a, &mut three.hub, &mut three.c].into_iter().nth(old).unwrap();
        std::sync::Arc::get_mut(&mut device.host).unwrap().set_data_versions((2, 1));
        for _ in 0..300 { three.hub.word(&uuid::Uuid::new_v4().to_string()); }
        let links = (join(&three.a, &three.hub), join(&three.c, &three.hub));
        links.0.flush().await;
        links.1.flush().await;
        pause().await;
        assert!(three.a.found().is_empty() && three.c.found().is_empty(), "device {old} is older");
        assert_eq!(three.a.contents(), three.hub.contents());
        for device in [&three.a, &three.hub, &three.c] { assert_eq!(device.count("SELECT COUNT(*) FROM sync_letters"), 0); }
        links.0.close().await;
        links.1.close().await;
    }
}

/// One letter as it travels.
fn letter(body: serde_json::Value) -> Vec<u8> { serde_json::to_vec(&serde_json::json!([[7, body]])).unwrap() }
fn read(device: &Device, from: &str, body: serde_json::Value) { introductions::receive(&device.db.lock().unwrap(), device.uuid, from, &letter(body), now()).unwrap(); }

#[test]
fn an_introduction_counts_once_and_only_for_the_two_it_names() {
    use serde_json::json;
    let three = Three::new();
    for device in [&three.a, &three.hub, &three.c] { device.run("INSERT INTO sync_told(device_uuid, version) SELECT device_uuid, 3 FROM sync_peers"); }
    read(&three.a, HUB, json!({ "known": [[C, "Phone"]] }));
    let pair_id = uuid::Uuid::new_v4().to_string();
    let linked = |who: &str, id: &str, key: &str| json!({ "linked": { "who": who, "name": "Phone", "id": id, "pair": pair_id, "key": key, "at": ["127.0.0.1:1", "100.64.0.3:50000"] } });
    let stranger = "99999999-9999-4999-8999-999999999999";

    // Nobody here has tapped anything.
    read(&three.a, HUB, linked(C, &pair_id, &print_of(C)));
    assert!(three.a.key_of(C).is_none());
    three.a.agree(C);
    let id: String = three.a.db.lock().unwrap().query_row("SELECT id FROM sync_links", [], |r| r.get(0)).unwrap();
    // Another request, another device, another sender, and a key that is none.
    read(&three.a, HUB, linked(C, &pair_id, &print_of(C)));
    read(&three.a, HUB, linked(stranger, &id, &print_of(stranger)));
    pair(&three.a, &Device::new("44444444-4444-4444-8444-444444444444"));
    read(&three.a, "44444444-4444-4444-8444-444444444444", linked(C, &id, &print_of(stranger)));
    assert!(three.a.key_of(C).is_none() && three.a.key_of(stranger).is_none());
    // The real one, once. Later ones change nothing, also with another key.
    let news = introductions::receive(&three.a.db.lock().unwrap(), A, HUB, &letter(linked(C, &id, &print_of(C))), now()).unwrap().1;
    assert_eq!(news.linked, [(C.to_string(), vec!["100.64.0.3:50000".parse().unwrap()])]);
    read(&three.a, HUB, linked(C, &id, &print_of(stranger)));
    assert_eq!(three.a.key_of(C), Some(print_of(C)));
    sync_store::remove_peer(&three.a.db.lock().unwrap(), C).unwrap();
    read(&three.a, HUB, linked(C, &id, &print_of(C)));
    assert!(three.a.key_of(C).is_none(), "a replay after the pair was removed");

    // A device that is paired already keeps its key, whatever the one in the middle says.
    pair(&three.a, &three.c);
    read(&three.a, HUB, json!({ "asks": { "who": C, "name": "Phone", "id": pair_id, "left": 1000 } }));
    three.a.agree(C);
    read(&three.a, HUB, linked(C, &pair_id, &print_of(stranger)));
    assert_eq!(three.a.key_of(C), Some(print_of(C)));
    // Nor can it make this device a pair of itself or of the one in the middle.
    for who in [A, HUB] { read(&three.a, HUB, json!({ "asks": { "who": who, "name": "x", "id": pair_id, "left": 1000 } })); assert_eq!(three.a.sees(who), None); }
}

#[test]
fn the_middle_vouches_only_for_its_own_pairs_and_answers_only_whom_it_asked() {
    use serde_json::json;
    let three = Three::new();
    let id = uuid::Uuid::new_v4().to_string();
    let requests = || three.hub.count("SELECT COUNT(*) FROM sync_requests");
    let ask = |who: &str| json!({ "ask": { "who": who, "id": id, "left": 1000 } });
    // Not before both have said that they can do this.
    read(&three.hub, A, ask(C));
    assert_eq!(requests(), 0);
    three.hub.run("INSERT INTO sync_told(device_uuid, version) SELECT device_uuid, 3 FROM sync_peers");
    // One it has only heard about.
    read(&three.hub, A, json!({ "known": [["55555555-5555-4555-8555-555555555555", "Far away"]] }));
    read(&three.hub, C, ask("55555555-5555-4555-8555-555555555555"));
    assert_eq!(requests(), 0);
    // One it was introduced to and has not met.
    three.hub.db.lock().unwrap().execute("INSERT INTO sync_introduced VALUES (?1,'x','x',?2)", params![C, now() + 1000]).unwrap();
    read(&three.hub, A, ask(C));
    assert_eq!(requests(), 0);
    three.hub.run("DELETE FROM sync_introduced");
    read(&three.hub, A, ask(C));
    assert_eq!(requests(), 1);
    // The one who asked cannot say yes for the other, and neither can anyone else.
    let yes = |who: &str, id: &str| json!({ "answer": { "who": who, "id": id, "yes": true } });
    read(&three.hub, A, yes(C, &id));
    read(&three.hub, C, yes(A, &uuid::Uuid::new_v4().to_string()));
    let linked = || three.hub.count("SELECT COUNT(*) FROM sync_letters WHERE body LIKE '{\"linked\"%'");
    assert_eq!((linked(), requests()), (0, 1));
    read(&three.hub, C, yes(A, &id));
    assert_eq!((linked(), requests()), (2, 0));
    three.hub.run("DELETE FROM sync_letters");
    read(&three.hub, C, yes(A, &id));
    assert_eq!(linked(), 0, "a yes counts once");
}

/// A device that goes away before the receipt arrives sends its request once more later on.
#[test]
fn a_request_that_is_over_is_not_made_again_by_a_late_copy() {
    use serde_json::json;
    for (what, end) in [("linked", json!(true)), ("declined", json!(false)), ("withdrawn", json!(null))] {
        let three = Three::new();
        three.hub.run("INSERT INTO sync_told(device_uuid, version) SELECT device_uuid, 3 FROM sync_peers");
        let id = uuid::Uuid::new_v4().to_string();
        let ask = json!({ "ask": { "who": C, "id": id, "left": LIFE_MS } });
        let waiting = || three.hub.count("SELECT (SELECT COUNT(*) FROM sync_requests) + (SELECT COUNT(*) FROM sync_letters WHERE body LIKE '{\"asks\"%')");
        read(&three.hub, A, ask.clone());
        assert_eq!(waiting(), 2);
        if end.is_null() { read(&three.hub, A, json!({ "cancel": { "who": C, "id": id } })); }
        else { read(&three.hub, C, json!({ "answer": { "who": A, "id": id, "yes": end } })); }
        assert_eq!(waiting(), 0, "{what}");
        read(&three.hub, A, ask);
        assert_eq!(waiting(), 0, "{what}: the other one is asked again");
        read(&three.hub, A, json!({ "ask": { "who": C, "id": uuid::Uuid::new_v4().to_string(), "left": LIFE_MS } }));
        assert_eq!(waiting(), 2, "{what}: a new request counts");
    }
}

#[test]
fn a_late_copy_also_does_nothing_when_both_had_asked() {
    use serde_json::json;
    let three = Three::new();
    three.hub.run("INSERT INTO sync_told(device_uuid, version) SELECT device_uuid, 3 FROM sync_peers");
    let asks = [(A, C), (C, A)].map(|(from, who)| (from, json!({ "ask": { "who": who, "id": uuid::Uuid::new_v4().to_string(), "left": LIFE_MS } })));
    for (from, ask) in &asks { read(&three.hub, from, ask.clone()); }
    assert_eq!(three.hub.count("SELECT COUNT(*) FROM sync_letters WHERE body LIKE '{\"linked\"%'"), 2);
    for (from, ask) in &asks { read(&three.hub, from, ask.clone()); }
    assert_eq!(three.hub.count("SELECT COUNT(*) FROM sync_requests"), 0);
    assert_eq!(three.hub.count("SELECT COUNT(*) FROM sync_letters WHERE body LIKE '{\"linked\"%'"), 2);
}

#[test]
fn an_answer_to_an_old_request_does_not_swallow_the_new_one() {
    use serde_json::json;
    let three = Three::new();
    three.hub.run("INSERT INTO sync_told(device_uuid, version) SELECT device_uuid, 3 FROM sync_peers");
    let [old, new] = [(); 2].map(|_| uuid::Uuid::new_v4().to_string());
    for id in [&old, &new] { read(&three.hub, A, json!({ "ask": { "who": C, "id": id, "left": LIFE_MS } })); }
    read(&three.hub, C, json!({ "answer": { "who": A, "id": old, "yes": true } }));
    assert_eq!(three.hub.count(&format!("SELECT COUNT(*) FROM sync_letters WHERE device_uuid='{C}' AND body LIKE '{{\"asks\"%{new}%'")), 1);
}

#[test]
fn the_waiting_list_has_an_end() {
    use serde_json::json;
    let hub = Device::new(HUB);
    let devices: Vec<String> = (0..40).map(|index| format!("{index:08x}-1111-4111-8111-111111111111")).collect();
    for device in &devices { sync_store::upsert_peer(&hub.db.lock().unwrap(), device, "Device", &print_of(device)).unwrap(); }
    hub.run("INSERT INTO sync_told(device_uuid, version) SELECT device_uuid, 3 FROM sync_peers");
    for asker in &devices { for target in &devices[..12] { if asker != target { read(&hub, asker, json!({ "ask": { "who": target, "id": uuid::Uuid::new_v4().to_string(), "left": i64::MAX } })); } } }
    assert!(hub.count("SELECT COUNT(*) FROM sync_requests") <= 32);
    assert!(hub.count("SELECT MAX(n) FROM (SELECT COUNT(*) AS n FROM sync_requests GROUP BY asker)") <= 8);
    assert!(hub.count("SELECT MAX(until_ms) FROM sync_requests") <= now() + LIFE_MS);
    assert!(hub.count("SELECT COUNT(*) FROM sync_letters WHERE body LIKE '%\"full\"%'") > 0);
    assert!(introductions::receive(&hub.db.lock().unwrap(), HUB, A, &serde_json::to_vec(&vec![(1, json!({})); 9]).unwrap(), now()).is_err());
    // A list from a stranger thing is cut, and a letter from a newer version is only confirmed.
    let a = Device::new(A);
    pair(&a, &hub);
    read(&a, HUB, json!({ "known": (0..100).map(|index| (format!("{index:08x}-2222-4222-8222-222222222222"), "x\u{202e}".repeat(200))).collect::<Vec<_>>() }));
    assert_eq!(a.found().len(), 32);
    assert!(a.found()[0].name.chars().count() <= 60 && !a.found()[0].name.contains('\u{202e}'));
    let (receipt, news) = introductions::receive(&a.db.lock().unwrap(), A, HUB, &letter(json!({ "party": { "who": C } })), now()).unwrap();
    assert_eq!((receipt, news), (7u32.to_le_bytes().to_vec(), introductions::News::default()));
}

/// Both have the same history from the device in the middle, each with a little of its own.
#[tokio::test]
async fn linking_does_not_send_shared_history_again() {
    let three = Three::new();
    for index in 0..400 { three.hub.dictate(&format!("{RAW} {index}"), &format!("{CLEAN} {index}")); }
    db::insert_context_returning(&three.hub.db, "Work", Some("chat"), Some("formal"), None, Some("Short sentences."), false).unwrap();
    three.hub.word("Omarchy");
    let links = (join(&three.a, &three.hub), join(&three.c, &three.hub));
    for _ in 0..2 { links.0.flush().await; links.1.flush().await; }
    // Something only one of them has yet.
    links.1.close().await;
    three.c.dictate("only on the phone", "Only on the phone.");
    let deleted: i64 = three.a.count("SELECT id FROM transcriptions ORDER BY id LIMIT 1 OFFSET 100");
    three.a.delete_dictation(deleted);
    links.0.flush().await;
    links.0.close().await;

    pair(&three.a, &three.c);
    let words = |device: &Device| device.count("SELECT total_words FROM lifetime_stats WHERE id=1");
    let before = (words(&three.a), words(&three.c));
    let link = join(&three.a, &three.c);
    link.flush().await;
    let bytes = link.total();
    eprintln!("{bytes} bytes for a shared history of 400 dictations");
    assert_eq!(three.a.contents(), three.c.contents());
    assert_eq!(three.a.count("SELECT COUNT(*) FROM transcriptions"), 400);
    assert_eq!((words(&three.a), words(&three.c)), before);
    assert!(bytes < 6000, "{bytes} bytes");

    // All three linked: a change goes to each device, and nobody sends it on to one that has it.
    let links = [link, join(&three.a, &three.hub), join(&three.c, &three.hub)];
    for _ in 0..2 { for link in &links { link.flush().await; } }
    pause().await;
    let totals = || links.iter().map(Joined::total).collect::<Vec<_>>();
    let before = totals();
    three.a.dictate(&format!("{RAW} at last"), &format!("{CLEAN} At last."));
    three.c.waits_until("has it", |c| c.count("SELECT COUNT(*) FROM transcriptions") == 401).await;
    three.hub.waits_until("has it", |hub| hub.count("SELECT COUNT(*) FROM transcriptions") == 401).await;
    pause().await;
    let after = totals();
    pause().await;
    assert_eq!(totals(), after, "it does not go around in circles");
    eprintln!("one dictation among three: {:?} bytes", after.iter().zip(&before).map(|(after, before)| after - before).collect::<Vec<_>>());
    assert_eq!(three.a.contents(), three.c.contents());
    assert_eq!(three.a.contents(), three.hub.contents());
}

#[tokio::test]
async fn a_link_that_breaks_while_comparing_starts_over() {
    let three = Three::new();
    for index in 0..150 { three.hub.dictate(&format!("{RAW} {index}"), &format!("{CLEAN} {index}")); }
    let links = (join(&three.a, &three.hub), join(&three.c, &three.hub));
    for _ in 0..2 { links.0.flush().await; links.1.flush().await; }
    links.0.close().await;
    links.1.close().await;
    three.c.dictate("only on the phone", "Only on the phone.");
    pair(&three.a, &three.c);
    for limit in [40, 90, 150, 220, 300, 450, 700, 1000, 1500] {
        let link = super::link_tests::join_until(&three.a, &three.c, limit);
        link.breaks().await;
    }
    let link = join(&three.a, &three.c);
    link.flush().await;
    assert_eq!(three.a.contents(), three.c.contents());
    assert_eq!(three.a.count("SELECT COUNT(*) FROM transcriptions"), 151);
}
