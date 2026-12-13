//! One step from any campaign minute. Use wider arithmetic for the expected end.
#[path = "../crates/campaign/src/timeline/time.rs"]
mod time;
use time::{advance, check_hours, check_minute, next_day};

#[kani::proof]
fn day_starts_at_the_first_later_midnight_or_the_clock_limit() {
    assert_eq!(next_day(None), 0);
    let now: u64 = kani::any();
    let next = next_day(Some(now));
    let midnight = (u128::from(now) / 1440 + 1) * 1440;
    assert_eq!(next, u64::try_from(midnight).unwrap_or(u64::MAX));
}

#[kani::proof]
fn elapsed_time_counts_once_and_cannot_move_the_clock_back() {
    let now: Option<u64> = kani::any();
    let start: Option<u64> = kani::any();
    let minutes: Option<u64> = kani::any();
    let end = advance(now, start, minutes);
    let expected = match (start, minutes) {
        (Some(at), Some(length)) => Some(at.checked_add(length).unwrap_or(u64::MAX)),
        _ => start,
    };
    assert_eq!(end, if expected > now { expected } else { now });
    let a: u64 = kani::any();
    let b: u64 = kani::any();
    let middle = advance(now, now, Some(a));
    assert_eq!(
        advance(middle, middle, Some(b)),
        advance(now, now, Some(a.saturating_add(b)))
    );
}

#[kani::proof]
fn journey_checks_start_before_the_end_even_at_extreme_offsets() {
    let length: Option<u64> = kani::any();
    let hours: u64 = kani::any();
    let start: Option<u64> = kani::any();
    let offset = u128::from(hours) * 60;
    assert_eq!(
        hours < check_hours(length),
        length.map_or(hours == 0, |m| offset < u128::from(m))
    );
    let at = offset + u128::from(start.unwrap_or(0));
    assert_eq!(
        check_minute(start, hours),
        u64::try_from(at).unwrap_or(u64::MAX)
    );
}
