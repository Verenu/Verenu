use std::collections::HashMap;
use std::hash::Hash;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::time::Instant;

const MOST_BUDGETS: usize = 256;
const SEATS: u32 = 3;
const KNOWN_SEATS: u32 = 6;
pub const RESERVED: usize = 2;
pub const MOST_MUTES: u32 = 4;

pub const TOO_MANY_TRIES: &str = "Too many tries. Wait a minute, then pair again.";
pub const TOO_MANY_CODES: &str = "Too many wrong codes. Wait five minutes, then pair again.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Connect,
    Call,
    Noise,
    Pair,
    Changes,
    History,
    App,
    Mute,
    Fact,
    Letter,
    Compare,
    Move,
    OwnChanges,
    OwnApp,
    OwnMute,
    OwnLetter,
}

impl Kind {
    const fn budget(self) -> (f64, f64) {
        match self {
            Self::Connect => (60.0, 2.0),
            Self::Call => (20.0, 1.0),
            Self::Noise => (100.0, 10.0),
            Self::Pair => (6.0, 0.05),
            Self::Changes => (600.0, 40.0),
            Self::History => (4000.0, 400.0),
            Self::App => (200.0, 2.0),
            Self::Mute => (40.0, 1.0),
            Self::Fact => (20.0, 0.2),
            Self::Letter => (40.0, 0.2),
            Self::Compare => (150.0, 1.0),
            Self::Move => (30.0, 1.0),
            Self::OwnChanges => (300.0, 20.0),
            Self::OwnApp => (150.0, 1.0),
            Self::OwnMute => (30.0, 0.5),
            Self::OwnLetter => (20.0, 0.1),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Budget { left: f64, at: Instant, most: f64, rate: f64 }

impl Budget {
    fn new((most, rate): (f64, f64), now: Instant) -> Self { Self { left: most, at: now, most, rate } }

    fn left(&self, now: Instant) -> f64 { (self.left + now.saturating_duration_since(self.at).as_secs_f64() * self.rate).min(self.most) }

    fn is_whole(&self, now: Instant) -> bool { self.left(now) >= self.most }

    fn take(&mut self, count: f64, now: Instant) { (self.left, self.at) = ((self.left(now) - count).min(self.most), now); }

    fn allow(&mut self, now: Instant) -> bool {
        let allowed = self.left(now) >= 1.0;
        if allowed { self.take(1.0, now); }
        allowed
    }

    fn wait(&self, count: f64, now: Instant) -> Duration { Duration::from_secs_f64(((count - self.left(now)) / self.rate).max(0.0)) }
}

#[derive(Debug)]
struct Budgets<K>(Mutex<HashMap<(Kind, K), Budget>>, #[cfg(test)] std::sync::atomic::AtomicU32);

impl<K> Default for Budgets<K> { fn default() -> Self { Self(Mutex::default(), #[cfg(test)] 1.into()) } }

impl<K: Hash + Eq + Clone> Budgets<K> {
    fn with<T>(&self, kind: Kind, who: &K, use_it: impl FnOnce(&mut Budget, Instant) -> T) -> T {
        let now = Instant::now();
        let mut budgets = lock(&self.0);
        let key = (kind, who.clone());
        if budgets.len() >= MOST_BUDGETS && !budgets.contains_key(&key) {
            budgets.retain(|_, budget| !budget.is_whole(now));
            if budgets.len() >= MOST_BUDGETS {
                let part = |budget: &Budget| budget.left(now) / budget.most;
                let least = budgets.iter().max_by(|(_, a), (_, b)| part(a).total_cmp(&part(b))).map(|(key, _)| key.clone());
                if let Some(least) = least { budgets.remove(&least); }
            }
        }
        #[cfg(not(test))] let budget = kind.budget();
        #[cfg(test)] let budget = {
            let part = f64::from(self.1.load(std::sync::atomic::Ordering::Relaxed));
            (kind.budget().0 / part, kind.budget().1 / part)
        };
        use_it(budgets.entry(key).or_insert_with(|| Budget::new(budget, now)), now)
    }
}

type Seats = Arc<Mutex<HashMap<String, u32>>>;

pub type Place = (tokio::sync::OwnedSemaphorePermit, Seat, Option<Seat>);

pub struct Seat { seats: Seats, who: String }

impl Drop for Seat {
    fn drop(&mut self) {
        let mut seats = lock(&self.seats);
        if let Some(count) = seats.get_mut(&self.who) { *count -= 1; if *count == 0 { seats.remove(&self.who); } }
    }
}

fn sit(seats: &Seats, who: String, most: u32) -> Option<Seat> {
    let mut taken = lock(seats);
    if taken.get(&who).is_some_and(|count| *count >= most) { return None; }
    *taken.entry(who.clone()).or_default() += 1;
    Some(Seat { seats: seats.clone(), who })
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> { mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }

#[derive(Default)]
pub struct Limits {
    devices: Budgets<String>,
    addresses: Budgets<IpAddr>,
    callers: Seats,
    mutes: Seats,
    codes: Mutex<Option<Budget>>,
    #[cfg(test)] pub used: Mutex<HashMap<Kind, f64>>,
    #[cfg(test)] pub ignored: bool,
}

impl Limits {
    #[cfg(test)] pub fn small(ignored: bool) -> Self {
        let limits = Self { ignored, ..Self::default() };
        limits.devices.1.store(20, std::sync::atomic::Ordering::Relaxed);
        limits
    }

    fn note(&self, _kind: Kind, _budget: &Budget, _wanted: f64, _now: Instant) {
        #[cfg(test)] {
            let used = (_budget.most - _budget.left(_now) + _wanted) / _budget.most;
            let mut most = lock(&self.used);
            let most = most.entry(_kind).or_default();
            *most = most.max(used);
        }
    }

    pub fn allow(&self, kind: Kind, device: &str) -> bool {
        self.devices.with(kind, &device.to_string(), |budget, now| { self.note(kind, budget, 1.0, now); budget.allow(now) })
    }

    pub fn ready(&self, kind: Kind, device: &str) -> Instant {
        self.devices.with(kind, &device.to_string(), |budget, now| match budget.wait(1.0, now) { Duration::ZERO => now, wait => now + wait + Duration::from_millis(1) })
    }

    pub fn spend(&self, kind: Kind, device: &str) -> Duration {
        self.devices.with(kind, &device.to_string(), |budget, now| { budget.take(1.0, now); self.note(kind, budget, 0.0, now); budget.wait(0.0, now) })
    }

    pub fn allow_address(&self, kind: Kind, address: IpAddr) -> bool {
        self.addresses.with(kind, &address, |budget, now| { self.note(kind, budget, 1.0, now); budget.allow(now) })
    }

    pub fn has_left(&self, kind: Kind, address: IpAddr) -> bool {
        lock(&self.addresses.0).get(&(kind, address)).is_none_or(|budget| budget.left(Instant::now()) >= 1.0)
    }

    pub fn give_back(&self, kind: Kind, address: IpAddr) { self.addresses.with(kind, &address, |budget, now| budget.take(-1.0, now)); }

    pub fn sit_down(&self, address: IpAddr, known: bool) -> Option<Seat> { sit(&self.callers, address.to_string(), if known { KNOWN_SEATS } else { SEATS }) }

    pub fn sit_down_device(&self, device: &str) -> Option<Seat> { sit(&self.callers, device.to_string(), KNOWN_SEATS) }

    pub fn start_mute(&self, device: &str) -> Option<Seat> { sit(&self.mutes, device.to_string(), MOST_MUTES) }

    fn codes<T>(&self, use_them: impl FnOnce(&mut Budget, Instant) -> T) -> T {
        let now = Instant::now();
        use_them(lock(&self.codes).get_or_insert_with(|| Budget::new((5.0, 1.0 / 300.0), now)), now)
    }

    pub fn may_try_code(&self) -> bool { self.codes(|codes, now| codes.left(now) >= 1.0) }

    pub fn try_code(&self) -> bool { self.codes(Budget::allow) }

    #[cfg(any(test, lean_tray))]
    pub fn codes_are_settled(&self) -> bool { lock(&self.codes).as_ref().is_none_or(|codes| codes.is_whole(Instant::now())) }

    pub fn code_was_right(&self) { self.codes(|codes, now| codes.take(-1.0, now)); }
}

#[derive(Clone, Default)]
pub struct Quota { pub limits: Arc<Limits>, pub peer: String }

impl Quota {
    pub fn new(limits: &Arc<Limits>, peer: &str) -> Self { Self { limits: limits.clone(), peer: peer.to_string() } }

    pub fn spend(&self, kind: Kind) -> Option<Instant> {
        let wait = self.limits.spend(kind, &self.peer);
        (!wait.is_zero()).then(|| Instant::now() + wait)
    }

    pub fn left(&self, kind: Kind) -> Result<usize, Instant> {
        #[cfg(test)] if self.limits.ignored { return Ok(usize::MAX / 2); }
        self.limits.devices.with(kind, &self.peer, |budget, now| match budget.left(now) {
            left if left >= 1.0 => Ok(left as usize),
            _ => Err(now + budget.wait(1.0, now) + Duration::from_millis(1)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(number: u32) -> IpAddr { std::net::Ipv4Addr::from(0x0a00_0000 + number).into() }

    #[tokio::test(start_paused = true)]
    async fn a_noisy_device_waits_recovers_and_disturbs_nobody() {
        let limits = Limits::default();
        assert_eq!((0..1000).filter(|_| limits.allow(Kind::Mute, "noisy")).count(), 40);
        assert!(limits.allow(Kind::Mute, "quiet"));
        assert!(limits.allow(Kind::Connect, "noisy"), "each kind counts for itself");
        tokio::time::sleep(Duration::from_millis(1100)).await;
        assert!(limits.allow(Kind::Mute, "noisy"));
        assert!(!limits.allow(Kind::Mute, "noisy"));
        tokio::time::sleep(Duration::from_secs(3600)).await;
        assert_eq!((0..1000).filter(|_| limits.allow(Kind::Mute, "noisy")).count(), 40, "nothing is saved up beyond the budget");
    }

    #[tokio::test(start_paused = true)]
    async fn messages_are_slowed_down_and_never_refused() {
        let quota = Quota::default();
        let start = Instant::now();
        for _ in 0..1000 { if let Some(at) = quota.spend(Kind::Changes) { tokio::time::sleep_until(at).await; } }
        let took = start.elapsed().as_secs_f64();
        assert!((9.9..10.2).contains(&took), "600 at once and then 40 a second, not {took}");
        for _ in 0..500 { quota.spend(Kind::OwnApp); }
        let Err(at) = quota.left(Kind::OwnApp) else { panic!("nothing is left") };
        tokio::time::sleep_until(at).await;
        assert_eq!(quota.left(Kind::OwnApp), Ok(1));
    }

    #[test]
    fn a_sender_holds_back_before_the_receiver_does() {
        for (own, theirs) in [(Kind::OwnChanges, Kind::Changes), (Kind::OwnApp, Kind::App), (Kind::OwnMute, Kind::Mute), (Kind::OwnMute, Kind::Connect), (Kind::OwnLetter, Kind::Letter)] {
            assert!(own.budget().0 < theirs.budget().0 && own.budget().1 < theirs.budget().1, "{own:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_million_addresses_fit_into_a_fixed_size_and_free_nobody() {
        let limits = Limits::default();
        while limits.allow_address(Kind::Pair, ip(0)) {}
        for number in 1..100_000 { limits.allow_address(Kind::Pair, ip(number)); }
        assert_eq!(lock(&limits.addresses.0).len(), MOST_BUDGETS);
        assert!(!limits.allow_address(Kind::Pair, ip(0)), "a flood must not wipe the record of who overdid it");
        assert!(limits.has_left(Kind::Noise, ip(5)));
        assert_eq!(lock(&limits.addresses.0).len(), MOST_BUDGETS);
        limits.give_back(Kind::Pair, ip(0));
        assert!(limits.allow_address(Kind::Pair, ip(0)));
    }

    #[test]
    fn one_address_cannot_take_all_places() {
        let limits = Limits::default();
        let mut seats: Vec<_> = (0..10).filter_map(|_| limits.sit_down(ip(1), false)).collect();
        assert_eq!(seats.len(), 3);
        assert!(limits.sit_down(ip(2), false).is_some());
        seats.pop();
        assert!(limits.sit_down(ip(1), false).is_some(), "a place that was left is free again");
        drop(seats);
        let seats: Vec<_> = (0..10).filter_map(|_| limits.sit_down_device("noisy")).collect();
        assert!(seats.len() + RESERVED <= crate::sync::manager::MAX_INCOMING_CONNECTIONS, "others still get in");
        assert!(limits.sit_down_device("quiet").is_some());
        drop(seats);
        assert!(lock(&limits.callers).is_empty());
        assert_eq!((0..10).filter_map(|_| limits.start_mute("noisy")).collect::<Vec<_>>().len(), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn guessing_codes_leads_nowhere() {
        let limits = Limits::default();
        for _ in 0..50 { assert!(limits.try_code()); limits.code_was_right(); }
        assert!(limits.codes_are_settled());
        assert!(limits.try_code());
        assert!(!limits.codes_are_settled(), "starting over would give this try back");
        tokio::time::sleep(Duration::from_secs(300)).await;
        assert!(limits.codes_are_settled());
        let mut tries = 0;
        for _ in 0..24 * 3600 { if limits.may_try_code() && limits.try_code() { tries += 1; } tokio::time::sleep(Duration::from_secs(1)).await; }
        assert!((290..=294).contains(&tries), "{tries} of a million codes in a whole day");
    }
}
