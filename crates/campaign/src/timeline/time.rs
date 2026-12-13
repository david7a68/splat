//! Timeline arithmetic. A minute is counted from the first Day.
pub const HOUR: u64 = 60;
pub const DAY: u64 = 24 * HOUR;

/// The first Day starts at zero. Later days advance to the next midnight.
pub fn next_day(now: Option<u64>) -> u64 {
    now.map_or(0, |minute| minute.saturating_add(DAY - minute % DAY))
}

/// A fight can overlap a journey. Keep the later end, even if the fight
/// started before the clock began. An unreadable duration adds no time.
pub fn advance(now: Option<u64>, start: Option<u64>, minutes: Option<u64>) -> Option<u64> {
    now.max(start.map(|at| at.saturating_add(minutes.unwrap_or(0))))
}

/// Whole-hour offsets strictly before the end. An unknown length has
/// just the check at zero. Never multiply an untrusted offset by 60.
pub fn check_hours(length: Option<u64>) -> u64 {
    length.map_or(1, |minutes| minutes.div_ceil(HOUR))
}

/// The clock shown beside a check. A journey before Day 1 counts from zero.
pub fn check_minute(start: Option<u64>, hours: u64) -> u64 {
    start
        .unwrap_or(0)
        .saturating_add(hours.saturating_mul(HOUR))
}
