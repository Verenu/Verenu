//! Lines over a pretend network that loses, repeats, delays, and damages packets.

use std::collections::VecDeque;
use std::time::Duration;

use rand::{rngs::StdRng, Rng, SeedableRng};
use tokio::time::Instant;

use super::line::{Call, Caller, Keys, Line, Way, FIRST, PACKET};

fn keys(name: &str) -> Keys { Keys::from_identity(name.as_bytes()).unwrap() }

fn open() -> (Line, Line) {
    let (a, b) = (keys("a"), keys("b"));
    let mut call = Call::new(&a, &b.public, false, 7, b"hello").unwrap();
    let caller = Caller::hear(&b, &a.public, &call.packet).unwrap();
    assert_eq!((caller.ts_ms, caller.message.as_slice()), (7, b"hello".as_slice()));
    let mut far = caller.answer(b"hi", Way::default()).unwrap();
    let now = Instant::now();
    let answer = far.due(now).remove(0);
    let (mut near, message) = call.answered(&answer, Way::default(), now).unwrap();
    assert_eq!(message, b"hi");
    near.handled(now);
    for packet in near.due(now) { assert_eq!(far.hear(&packet, now).unwrap().confirmed, 1); }
    assert!(near.is_idle() && far.is_idle());
    (near.way, far.way) = (Way::default(), Way::default());
    (near, far)
}

#[test]
fn a_change_costs_nine_bytes_more_than_its_content() {
    let (a, b) = (keys("a"), keys("b"));
    let call = Call::new(&a, &b.public, false, 7, &[1; 100]).unwrap();
    assert_eq!(call.packet.len(), 100 + 55);
    let mut far = Caller::hear(&b, &a.public, &call.packet).unwrap().answer(&[2; 100], Way::default()).unwrap();
    assert_eq!(far.due(Instant::now())[0].len(), 100 + 49);
    assert_eq!(Call::new(&a, &b.public, false, 7, &[1; FIRST]).unwrap().packet.len(), PACKET);

    let (mut near, mut far) = open();
    let now = Instant::now();
    near.send(&[3; 100]);
    let packets = near.due(now);
    assert_eq!(packets.iter().map(Vec::len).collect::<Vec<_>>(), [109]);
    assert_eq!(far.hear(&packets[0], now).unwrap().messages, [vec![3; 100]]);
    assert!(far.due(now).is_empty(), "confirmed before it was saved");
    far.handled(now);
    let packets = far.due(now);
    assert_eq!(packets.iter().map(Vec::len).collect::<Vec<_>>(), [9]);
    assert_eq!(near.hear(&packets[0], now).unwrap().confirmed, 1);
    assert_eq!((near.next(), far.next()), (None, None), "something is still planned on an idle line");
}

#[test]
fn only_the_right_device_can_open_a_line() {
    let (a, b, c) = (keys("a"), keys("b"), keys("c"));
    let mut call = Call::new(&a, &b.public, false, 7, b"hello").unwrap();
    assert!(Caller::hear(&b, &c.public, &call.packet).is_none(), "accepted as somebody else");
    assert!(Caller::hear(&c, &a.public, &call.packet).is_none(), "read by somebody else");
    for at in 1..call.packet.len() {
        let mut damaged = call.packet.clone();
        damaged[at] ^= 4;
        assert!(Caller::hear(&b, &a.public, &damaged).is_none(), "byte {at} changed unnoticed");
    }
    // Somebody who only saw the call cannot answer it, and a changed answer does not count.
    let now = Instant::now();
    let other = Call::new(&c, &b.public, false, 7, b"hello").unwrap();
    let forged = Caller::hear(&b, &c.public, &other.packet).unwrap().answer(b"hi", Way::default()).unwrap().due(now).remove(0);
    assert!(call.answered(&forged, Way::default(), now).is_none());
    let answer = Caller::hear(&b, &a.public, &call.packet).unwrap().answer(b"hi", Way::default()).unwrap().due(now).remove(0);
    let mut damaged = answer.clone();
    damaged[60 - 20] ^= 1;
    assert!(call.answered(&damaged, Way::default(), now).is_none());
    assert_eq!(call.answered(&answer, Way::default(), now).unwrap().1, b"hi", "a forged answer spoiled the call");
}

#[test]
fn repeated_and_damaged_packets_change_nothing() {
    let (mut near, mut far) = open();
    let now = Instant::now();
    near.send(b"one");
    let packet = near.due(now).remove(0);
    for at in 0..packet.len() {
        for bit in 0..8 { let mut damaged = packet.clone(); damaged[at] ^= 1 << bit; assert!(far.hear(&damaged, now).is_none_or(|heard| heard.messages.is_empty())); }
    }
    assert_eq!(far.hear(&packet, now).unwrap().messages, [b"one"]);
    let again = far.hear(&packet, now).unwrap();
    assert!(again.messages.is_empty() && !again.fresh);
    let ping = near.ping(true);
    let heard = far.hear(&ping, now).unwrap();
    let (reply, unused_port) = heard.reply.unwrap();
    assert!(unused_port && ping.len() == 11 && reply.len() == 11);
    assert!(far.hear(&ping, now).is_none(), "answered a repeated ping");
    assert!(near.hear(&reply, now).unwrap().reachable);
    assert!(near.hear(&reply, now).is_none());
}

struct Net { random: StdRng, loss: f64, one_way: Duration, flying: VecDeque<(Instant, bool, Vec<u8>)>, sent: [usize; 2], down: bool }

impl Net {
    fn new(seed: u64, loss: f64, one_way: u64) -> Self { Self { random: StdRng::seed_from_u64(seed), loss, one_way: Duration::from_millis(one_way), flying: VecDeque::new(), sent: [0; 2], down: false } }

    fn carry(&mut self, to_far: bool, packets: Vec<Vec<u8>>, now: Instant) {
        for mut packet in packets {
            self.sent[usize::from(to_far)] += packet.len() + 28;
            if self.down || self.random.gen_bool(self.loss) { continue; }
            for _ in 0..if self.random.gen_bool(self.loss / 3.0) { 2 } else { 1 } {
                let late = self.one_way.mul_f64(self.random.gen_range(0.0..0.6));
                self.flying.push_back((now + self.one_way + late, to_far, packet.clone()));
                if self.random.gen_bool(self.loss / 5.0) { let at = self.random.gen_range(0..packet.len()); packet[at] ^= 1 << self.random.gen_range(0..8); }
            }
        }
    }
}

/// Runs both ends until nothing is left to do. Returns what arrived and how long it took.
fn run(near: &mut Line, far: &mut Line, net: &mut Net, start: Instant, limit: Duration) -> ([Vec<Vec<u8>>; 2], [usize; 2], Duration) {
    let (mut arrived, mut confirmed) = ([Vec::new(), Vec::new()], [0; 2]);
    let mut saving: VecDeque<(Instant, usize)> = VecDeque::new();
    let mut now = start;
    loop {
        for (index, line) in [&mut *near, &mut *far].into_iter().enumerate() {
            let packets = line.due(now);
            net.carry(index == 0, packets, now);
        }
        let next = near.next().into_iter().chain(far.next()).chain(net.flying.iter().map(|(at, ..)| *at)).chain(saving.iter().map(|(at, _)| *at)).min();
        let Some(next) = next else { break };
        assert!(next > now || !net.flying.is_empty() || !saving.is_empty() || next == now, "time runs backwards");
        now = now.max(next);
        if now - start > limit { break; }
        if std::env::var_os("STEPS").is_some() { eprintln!("{:?}\n  near {near:?}\n  far  {far:?}", now - start); }
        while let Some(index) = saving.iter().position(|(at, _)| *at <= now) {
            let (_, end) = saving.remove(index).unwrap();
            [&mut *near, &mut *far][end].handled(now);
        }
        while let Some(index) = net.flying.iter().position(|(at, ..)| *at <= now) {
            let (_, to_far, packet) = net.flying.remove(index).unwrap();
            let end = usize::from(to_far);
            if let Some(heard) = [&mut *near, &mut *far][end].hear(&packet, now) {
                confirmed[end] += heard.confirmed;
                for message in heard.messages { arrived[end].push(message); saving.push_back((now + Duration::from_millis(3), end)); }
                if let Some((reply, _)) = heard.reply { net.carry(!to_far, vec![reply], now); }
            }
        }
    }
    (arrived, confirmed, now - start)
}

#[test]
fn everything_arrives_once_and_in_order_on_a_terrible_network() {
    for seed in std::env::var("SEED").ok().and_then(|seed| seed.parse().ok()).map_or(0..60, |seed: u64| seed..seed + 1) {
        let (mut near, mut far) = open();
        let mut net = Net::new(seed, [0.0, 0.03, 0.1, 0.3][seed as usize % 4], [1, 150, 400][seed as usize % 3]);
        let mut random = StdRng::seed_from_u64(seed + 1000);
        let mut start = Instant::now();
        let mut slowest = 0.0f64;
        for round in 0..6 {
            let messages: [Vec<Vec<u8>>; 2] = std::array::from_fn(|_| (0..random.gen_range(0..12)).map(|_| {
                let size = [0, 5, 80, 700, 3_000, 40_000][random.gen_range(0..6)];
                (0..size).map(|_| random.gen()).collect()
            }).collect());
            for message in &messages[0] { near.send(message); }
            for message in &messages[1] { far.send(message); }
            let (arrived, confirmed, took) = run(&mut near, &mut far, &mut net, start, Duration::from_secs(1200));
            assert!(arrived[1] == messages[0] && arrived[0] == messages[1], "seed {seed} round {round} after {took:?}: {:?} of {:?} messages", arrived.each_ref().map(Vec::len), [messages[1].len(), messages[0].len()]);
            if std::env::var_os("TRACE").is_some() { eprintln!("loss {} one way {:?}: {} bytes in {took:?}", net.loss, net.one_way, messages.iter().flatten().map(Vec::len).sum::<usize>()); }
            slowest = slowest.max(took.as_secs_f64());
            assert_eq!(confirmed, [messages[0].len(), messages[1].len()], "seed {seed} round {round}");
            assert!(near.is_idle() && far.is_idle(), "seed {seed} round {round}");
            start += took + Duration::from_secs([0, 5, 4000][round % 3]);
        }
    }
}

#[test]
fn a_dead_spot_costs_little_and_ends_soon() {
    for (away, most) in [(45, 1_600), (600, 3_500), (8 * 3600, 5_500)] {
        let (mut near, mut far) = open();
        let mut net = Net::new(1, 0.0, 150);
        near.send(&[7; 60]);
        net.down = true;
        let start = Instant::now();
        run(&mut near, &mut far, &mut net, start, Duration::from_secs(away));
        assert!(near.is_silent(start + Duration::from_secs(away)));
        eprintln!("{away} s without signal: {} bytes", net.sent[1]);
        assert!(net.sent[1] < most, "{} bytes in {away} s without signal", net.sent[1]);
        net.down = false;
        let back = start + Duration::from_secs(away);
        let (arrived, _, took) = run(&mut near, &mut far, &mut net, back, Duration::from_secs(1000));
        assert_eq!(arrived[1].len(), 1);
        assert!(took < Duration::from_secs(4 + away / 8).min(Duration::from_secs(902)), "back after {took:?}");
        assert!(!near.in_trouble());
    }
}

#[test]
fn a_slower_network_is_noticed_after_a_few_changes() {
    for (before, after) in [(1, 500), (25, 300), (150, 1500)] {
        let (mut near, mut far) = open();
        let mut net = Net::new(1, 0.0, before);
        let mut start = Instant::now();
        for round in 0..20u64 {
            if round == 10 { net.one_way = Duration::from_millis(after); }
            let sent = net.sent;
            // Both sides take turns, and sometimes write at the same time.
            if round % 3 != 1 { near.send(&[7; 60]); }
            if round % 3 != 0 { far.send(&[8; 60]); }
            start += run(&mut near, &mut far, &mut net, start, Duration::from_secs(600)).2 + Duration::from_secs(1);
            let (changes, cost) = (if round % 3 == 2 { 2 } else { 1 }, net.sent[0] + net.sent[1] - sent[0] - sent[1]);
            eprintln!("{before} to {after} ms, round {round}: {changes} changes, {cost} bytes");
            if !(10..14).contains(&round) { assert_eq!(cost, changes * (69 + 9 + 2 * 28), "round {round}"); }
        }
    }
}

#[test]
fn a_new_change_does_not_wait_for_the_next_attempt() {
    let (mut near, mut far) = open();
    let mut net = Net::new(1, 0.0, 150);
    near.send(&[7; 60]);
    net.down = true;
    let start = Instant::now();
    run(&mut near, &mut far, &mut net, start, Duration::from_secs(3600));
    net.down = false;
    near.nudge(start + Duration::from_secs(3600));
    let (arrived, _, took) = run(&mut near, &mut far, &mut net, start + Duration::from_secs(3600), Duration::from_secs(600));
    assert_eq!(arrived[1].len(), 1);
    assert!(took < Duration::from_secs(3), "{took:?}");
}
