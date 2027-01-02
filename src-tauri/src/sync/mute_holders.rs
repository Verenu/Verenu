use std::collections::HashMap;
use std::time::{Duration, Instant};

const UNMENTIONED: Duration = Duration::from_millis(300);
const SAME_DICTATION: Duration = Duration::from_secs(15);
const LONGEST_NAME: usize = 30;
const LONGEST_OF_TWO: usize = 16;

struct Holder {
    id: u64,
    device: String,
    name: String,
    dictation: Option<String>,
    arrived: Instant,
    silent_since: Option<Instant>,
    overruled: bool,
}

struct Overruled {
    dictation: Option<String>,
    dropped: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct MuteHolders {
    holders: Vec<Holder>,
    heard: bool,
    overruled: HashMap<String, Overruled>,
}

impl MuteHolders {
    pub(crate) fn arrive(&mut self, id: u64, device: &str, name: &str, dictation: Option<String>, now: Instant) -> bool {
        let overruled = self.overruled.get(device).is_some_and(|before| match (&before.dictation, &dictation) {
            (Some(before), Some(dictation)) => before == dictation,
            (None, None) => before.dropped.is_none_or(|at| now.duration_since(at) < SAME_DICTATION),
            _ => false,
        });
        if overruled {
            if let Some(before) = self.overruled.get_mut(device) {
                before.dropped = None;
            }
        } else {
            self.overruled.remove(device);
        }
        self.holders.push(Holder { id, device: device.into(), name: name.into(), dictation, arrived: now, silent_since: None, overruled });
        !overruled
    }

    pub(crate) fn wants_silence(&self, id: u64) -> bool {
        self.holders.iter().any(|holder| holder.id == id && !holder.overruled)
    }

    pub(crate) fn silenced(&mut self, id: u64, silent: bool, now: Instant) {
        self.heard &= !silent;
        let shares = self.holds();
        for holder in &mut self.holders {
            if holder.silent_since.is_none() && (silent || shares && holder.id == id) {
                holder.silent_since = Some(now);
            }
        }
    }

    pub(crate) fn holds(&self) -> bool {
        self.holders.iter().any(|holder| !holder.overruled && holder.silent_since.is_some())
    }

    pub(crate) fn is_heard(&mut self, heard: bool) {
        self.heard = heard;
    }

    pub(crate) fn leave(&mut self, id: u64, ended: bool, now: Instant) {
        let Some(at) = self.holders.iter().position(|holder| holder.id == id) else { return };
        let gone = self.holders.remove(at);
        let Some(overruled) = self.overruled.get_mut(&gone.device).filter(|overruled| overruled.dictation == gone.dictation) else { return };
        let goes_on = |holder: &Holder| holder.device == gone.device && holder.dictation == gone.dictation && holder.overruled;
        if ended {
            if gone.dictation.is_none() {
                self.overruled.remove(&gone.device);
            }
        } else if gone.overruled && !self.holders.iter().any(goes_on) {
            overruled.dropped = Some(now);
        }
    }

    pub(crate) fn overrule(&mut self, clicked: Instant) -> Vec<u64> {
        let mut ended = Vec::new();
        for holder in self.holders.iter_mut().filter(|holder| !holder.overruled && holder.arrived <= clicked) {
            holder.overruled = true;
            self.overruled.insert(holder.device.clone(), Overruled { dictation: holder.dictation.clone(), dropped: None });
            ended.push(holder.id);
        }
        ended
    }

    fn names(&self, now: Instant) -> Vec<&str> {
        let mut devices: Vec<&Holder> = Vec::new();
        for holder in &self.holders {
            let counts = !self.heard && !holder.overruled && holder.silent_since.is_some_and(|since| now.duration_since(since) >= UNMENTIONED);
            if counts && !devices.iter().any(|other| other.device == holder.device) {
                devices.push(holder);
            }
        }
        devices.into_iter().map(|holder| holder.name.as_str()).collect()
    }

    pub(crate) fn who(&self, now: Instant) -> Option<String> {
        Some(match self.names(now)[..] {
            [] => return None,
            [one] => short(one, LONGEST_NAME),
            [one, two] => format!("{} and {}", short(one, LONGEST_OF_TWO), short(two, LONGEST_OF_TWO)),
            ref more => format!("{} devices", more.len()),
        })
    }

    pub(crate) fn describe(&self, now: Instant) -> Option<String> {
        self.who(now).map(|who| format!("{who} requested mute"))
    }
}

fn short(name: &str, most: usize) -> String {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return "Another device".into();
    }
    if name.chars().count() <= most {
        return name;
    }
    let (name, mark) = match name.rfind(" (") {
        Some(at) if name.ends_with(')') && name[at..].chars().count() == 7 => name.split_at(at),
        _ => (name.as_str(), ""),
    };
    let cut: String = name.chars().take(most - 1 - mark.chars().count()).collect();
    format!("{}…{mark}", cut.trim_end())
}

pub(crate) const MENTIONED_AFTER: Duration = Duration::from_millis(UNMENTIONED.as_millis() as u64 + 20);

#[cfg(test)]
mod tests {
    use super::*;

    const LATER: Duration = Duration::from_secs(1);

    fn silence(holders: &mut MuteHolders, id: u64, device: &str, dictation: Option<&str>, now: Instant) -> bool {
        let gets_it = holders.arrive(id, device, device, dictation.map(str::to_string), now);
        if gets_it {
            holders.silenced(id, true, now);
        }
        gets_it
    }

    #[test]
    fn names_who_asked_and_drops_a_name_when_its_dictation_ends() {
        let (mut holders, now) = (MuteHolders::default(), Instant::now());
        let said = |holders: &MuteHolders| holders.describe(now + LATER).unwrap_or_default();
        assert!(silence(&mut holders, 1, "Fold", Some("a"), now));
        assert_eq!(holders.describe(now), None, "a tap is not worth a word");
        assert_eq!(said(&holders), "Fold requested mute");
        assert_eq!(holders.who(now + LATER).unwrap(), "Fold", "a phone puts it in its own words");
        assert!(silence(&mut holders, 2, "Laptop", None, now));
        assert_eq!(said(&holders), "Fold and Laptop requested mute");
        assert!(silence(&mut holders, 3, "Tablet", None, now));
        assert_eq!(said(&holders), "3 devices requested mute");
        holders.leave(1, true, now);
        assert_eq!(said(&holders), "Laptop and Tablet requested mute");
        holders.leave(2, false, now);
        holders.leave(3, true, now);
        assert_eq!(holders.describe(now + LATER), None);
    }

    #[test]
    fn a_device_that_connects_again_is_named_once() {
        let (mut holders, now) = (MuteHolders::default(), Instant::now());
        silence(&mut holders, 1, "Fold", Some("a"), now);
        silence(&mut holders, 2, "Fold", Some("a"), now);
        assert_eq!(holders.describe(now + LATER).unwrap(), "Fold requested mute");
    }

    #[test]
    fn a_click_holds_for_the_rest_of_the_dictation_and_not_for_the_next() {
        let (mut holders, now) = (MuteHolders::default(), Instant::now());
        silence(&mut holders, 1, "Fold", Some("a"), now);
        assert_eq!(holders.overrule(now), [1]);
        assert_eq!(holders.overrule(now), [] as [u64; 0], "a second click has nothing left to do");
        assert_eq!(holders.describe(now + LATER), None);
        holders.leave(1, false, now);
        let late = now + Duration::from_secs(600);
        assert!(!silence(&mut holders, 2, "Fold", Some("a"), late));
        assert_eq!(holders.describe(late + LATER), None);
        holders.leave(2, false, late);
        assert!(silence(&mut holders, 3, "Fold", Some("b"), late), "the next dictation mutes again");
        assert_eq!(holders.describe(late + LATER).unwrap(), "Fold requested mute");
    }

    #[test]
    fn an_older_version_is_recognized_by_how_soon_it_returns() {
        let (mut holders, now) = (MuteHolders::default(), Instant::now());
        silence(&mut holders, 1, "Fold", None, now);
        holders.overrule(now);
        assert!(!silence(&mut holders, 2, "Fold", None, now));
        holders.leave(1, false, now);
        holders.leave(2, false, now);
        assert!(!silence(&mut holders, 3, "Fold", None, now + Duration::from_secs(14)));
        holders.leave(3, false, now);
        assert!(silence(&mut holders, 4, "Fold", None, now + Duration::from_secs(16)));
        holders.overrule(now + Duration::from_secs(16));
        holders.leave(4, true, now);
        assert!(silence(&mut holders, 5, "Fold", None, now));
        holders.overrule(now);
        assert!(!silence(&mut holders, 6, "Fold", None, now));
        holders.leave(6, true, now);
        holders.leave(5, false, now);
        assert!(silence(&mut holders, 7, "Fold", None, now));
    }

    #[test]
    fn a_click_is_for_everyone_who_asks_at_that_moment() {
        let (mut holders, now) = (MuteHolders::default(), Instant::now());
        silence(&mut holders, 1, "Fold", Some("a"), now);
        silence(&mut holders, 2, "Laptop", Some("b"), now);
        assert_eq!(holders.overrule(now), [1, 2]);
        assert!(silence(&mut holders, 3, "Tablet", Some("c"), now));
        assert_eq!(holders.describe(now + LATER).unwrap(), "Tablet requested mute");
        holders.leave(1, true, now);
        assert!(!silence(&mut holders, 4, "Laptop", Some("b"), now), "its dictation still runs");
    }

    #[test]
    fn a_click_before_the_mute_has_begun_prevents_it() {
        let (mut holders, now) = (MuteHolders::default(), Instant::now());
        assert!(holders.arrive(1, "Fold", "Fold", None, now));
        assert!(holders.wants_silence(1));
        assert_eq!(holders.overrule(now), [1]);
        assert!(!holders.wants_silence(1));
        holders.silenced(1, true, now);
        assert_eq!(holders.describe(now + LATER), None);
        assert!(!holders.wants_silence(9), "gone already");
    }

    #[test]
    fn the_late_end_of_one_dictation_does_not_undo_a_click_on_the_next() {
        let (mut holders, now) = (MuteHolders::default(), Instant::now());
        silence(&mut holders, 1, "Fold", Some("a"), now);
        holders.overrule(now);
        silence(&mut holders, 2, "Fold", Some("b"), now);
        assert_eq!(holders.overrule(now), [2]);
        holders.leave(1, true, now);
        holders.leave(2, false, now);
        assert!(!silence(&mut holders, 3, "Fold", Some("b"), now));
        holders.leave(3, true, now);
        assert!(silence(&mut holders, 4, "Fold", Some("c"), now));
    }

    #[test]
    fn a_click_that_arrives_late_counts_from_when_it_happened() {
        let (mut holders, now) = (MuteHolders::default(), Instant::now());
        let after = |ms| now + Duration::from_millis(ms);
        silence(&mut holders, 1, "Fold", Some("a"), now);
        silence(&mut holders, 2, "Laptop", Some("b"), after(200));
        silence(&mut holders, 3, "Tablet", Some("c"), after(300));
        assert_eq!(holders.overrule(after(250)), [1, 2]);
        assert_eq!(holders.describe(now + LATER * 2).unwrap(), "Tablet requested mute");
    }

    #[test]
    fn a_device_that_turns_its_mute_off_and_on_stays_overruled_for_that_dictation() {
        let (mut holders, now) = (MuteHolders::default(), Instant::now());
        silence(&mut holders, 1, "Fold", Some("a"), now);
        holders.overrule(now);
        holders.leave(1, true, now);
        assert!(!silence(&mut holders, 2, "Fold", Some("a"), now));
        assert!(silence(&mut holders, 3, "Fold", Some("b"), now));
    }

    #[test]
    fn sound_that_was_turned_on_elsewhere_ends_the_message_until_the_next_mute() {
        let (mut holders, now) = (MuteHolders::default(), Instant::now());
        silence(&mut holders, 1, "Fold", Some("a"), now);
        holders.is_heard(true);
        assert_eq!(holders.describe(now + LATER), None);
        assert!(holders.holds(), "it may be back on the silent output later");
        holders.is_heard(false);
        assert_eq!(holders.describe(now + LATER).unwrap(), "Fold requested mute");
        holders.is_heard(true);
        silence(&mut holders, 2, "Laptop", Some("b"), now);
        assert_eq!(holders.describe(now + LATER).unwrap(), "Fold and Laptop requested mute");
        holders.leave(2, true, now);
        assert_eq!(holders.describe(now + LATER).unwrap(), "Fold requested mute", "it is still silent for this one");
    }

    #[test]
    fn a_device_that_asks_while_another_output_is_used_counts_after_the_switch_back() {
        let (mut holders, now) = (MuteHolders::default(), Instant::now());
        silence(&mut holders, 1, "Fold", Some("a"), now);
        holders.is_heard(true);
        assert!(holders.arrive(2, "Laptop", "Laptop", None, now));
        holders.silenced(2, false, now);
        assert_eq!(holders.describe(now + LATER), None);
        holders.is_heard(false);
        holders.leave(1, true, now);
        assert_eq!(holders.describe(now + LATER).unwrap(), "Laptop requested mute");
    }

    #[test]
    fn a_device_that_was_silent_already_has_nothing_to_say() {
        let (mut holders, now) = (MuteHolders::default(), Instant::now());
        assert!(holders.arrive(1, "Fold", "Fold", None, now));
        holders.silenced(1, false, now);
        assert_eq!(holders.describe(now + LATER), None);
    }

    #[test]
    fn long_and_missing_names_leave_room_for_the_rest() {
        let (mut holders, now) = (MuteHolders::default(), Instant::now());
        holders.arrive(1, "one", &"Long name ".repeat(9), None, now);
        holders.silenced(1, true, now);
        assert_eq!(holders.describe(now + LATER).unwrap(), "Long name Long name Long name… requested mute");
        holders.arrive(2, "two", " ", None, now);
        holders.silenced(2, true, now);
        assert_eq!(holders.describe(now + LATER).unwrap(), "Long name Long… and Another device requested mute");
        holders.leave(1, true, now);
        holders.arrive(3, "three", "Kitchen computer (AB12)", None, now);
        holders.silenced(3, true, now);
        assert_eq!(holders.describe(now + LATER).unwrap(), "Another device and Kitchen… (AB12) requested mute");
    }
}
