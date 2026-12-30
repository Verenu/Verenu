//! How far local time is from UTC, by the system's rules. A web view brings its own list of
//! time zones, which can be older than the system's.

use chrono::{DateTime, Offset, TimeZone, Utc};

const DAY: i64 = 86_400;
/// Verenu is younger than this.
const FIRST: i64 = 1_704_067_200;
const AHEAD: i64 = 550 * DAY;

/// The moments since 2024 when the offset changed, in milliseconds since 1970, and the seconds
/// ahead of UTC from then on.
#[tauri::command]
pub async fn get_local_offsets() -> Vec<(i64, i32)> {
    super::run_blocking("get_local_offsets", || Ok(steps(&chrono::Local, FIRST, Utc::now().timestamp() + AHEAD))).await.unwrap_or_default()
}

fn steps<Z: TimeZone>(zone: &Z, first: i64, last: i64) -> Vec<(i64, i32)> {
    let offset = |at: i64| zone.offset_from_utc_datetime(&DateTime::from_timestamp(at, 0).unwrap_or_default().naive_utc()).fix().local_minus_utc();
    let mut current = offset(first);
    let mut found = vec![(first * 1000, current)];
    let mut day = first;
    while day < last {
        let next = day + DAY;
        let after = offset(next);
        if after != current {
            let (mut before, mut change) = (day, next);
            while change - before > 1 {
                let middle = before + (change - before) / 2;
                if offset(middle) == current { before = middle } else { change = middle }
            }
            found.push((change * 1000, after));
            current = after;
        }
        day = next;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, MappedLocalTime, NaiveDate, NaiveDateTime};

    /// UTC-8, and UTC-7 from 2026-03-08 10:00 UTC on for good.
    #[derive(Clone)]
    struct Vancouver;

    impl TimeZone for Vancouver {
        type Offset = FixedOffset;
        fn from_offset(_: &FixedOffset) -> Self { Self }
        fn offset_from_local_date(&self, _: &NaiveDate) -> MappedLocalTime<FixedOffset> { MappedLocalTime::None }
        fn offset_from_local_datetime(&self, _: &NaiveDateTime) -> MappedLocalTime<FixedOffset> { MappedLocalTime::None }
        fn offset_from_utc_date(&self, _: &NaiveDate) -> FixedOffset { unreachable!() }
        fn offset_from_utc_datetime(&self, utc: &NaiveDateTime) -> FixedOffset {
            FixedOffset::west_opt(if utc.and_utc().timestamp() < 1_772_964_000 { 8 } else { 7 } * 3600).unwrap()
        }
    }

    #[test]
    fn finds_the_second_when_the_clocks_change() {
        assert_eq!(steps(&Vancouver, FIRST, FIRST + 1500 * DAY), [(FIRST * 1000, -28_800), (1_772_964_000_000, -25_200)]);
        assert_eq!(steps(&Utc, FIRST, FIRST + 1500 * DAY), [(FIRST * 1000, 0)]);
    }

    #[test]
    fn agrees_with_the_system_at_any_time() {
        let now = Utc::now().timestamp();
        let found = steps(&chrono::Local, FIRST, now + AHEAD);
        for at in (FIRST..now + AHEAD).step_by(5 * 3600 + 17) {
            let (_, offset) = found.iter().rev().find(|(from, _)| *from <= at * 1000).unwrap();
            assert_eq!(*offset, chrono::Local.timestamp_opt(at, 0).unwrap().offset().fix().local_minus_utc());
        }
    }
}
