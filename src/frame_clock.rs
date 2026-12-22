//! The clock of words that end by themselves and of save timers: seconds since the app started, set
//! at the start of each pass of the frame logic. A test holds it and moves it.
use std::{cell::Cell, time::Duration};

thread_local! {
    static NOW: Cell<f64> = const { Cell::new(0.0) };
    #[cfg(any(test, feature = "test-support"))]
    static HELD: Cell<bool> = const { Cell::new(false) };
}

pub fn tick(seconds: f64) {
    #[cfg(any(test, feature = "test-support"))]
    if HELD.get() {
        return;
    }
    NOW.set(seconds);
}

pub fn now() -> f64 {
    NOW.get()
}

pub fn passed(at: f64, duration: Duration) -> bool {
    now() - at >= duration.as_secs_f64()
}

#[cfg(any(test, feature = "test-support"))]
pub fn set(seconds: f64) {
    NOW.set(seconds);
}

/// From now on only the test moves this thread's clock.
#[cfg(any(test, feature = "test-support"))]
pub fn hold() {
    HELD.set(true);
}

#[cfg(any(test, feature = "test-support"))]
pub fn advance(by: Duration) {
    NOW.set(NOW.get() + by.as_secs_f64());
}

#[cfg(test)]
mod tests {
    /// The files that read the clock, and how often. A timed result ends in its owner's update,
    /// never where it is drawn.
    const READS: &[(&str, usize)] = &[
        ("src/design/results.rs", 4),
        ("src/gui/recovery.rs", 2),
        ("src/recording.rs", 3),
        ("src/sessions/page.rs", 1),
        ("src/sessions/recordings.rs", 2),
        ("src/timeline.rs", 2),
    ];

    #[test]
    fn the_frame_clock_is_read_only_where_a_timer_starts_or_ends() {
        let mut found = Vec::new();
        crate::rust_sources(&["src"], |path, text| {
            if path == "src/frame_clock.rs" {
                return;
            }
            let code = text
                .split_once("\n#[cfg(test)]\nmod tests {")
                .map_or(text, |(code, _)| code);
            let reads = code.matches("frame_clock::now(").count()
                + code.matches("frame_clock::passed(").count();
            if reads > 0 {
                found.push((path.to_owned(), reads));
            }
        });
        found.sort();
        let listed: Vec<(String, usize)> = READS
            .iter()
            .map(|(path, reads)| ((*path).to_owned(), *reads))
            .collect();
        assert_eq!(found, listed);
    }
}
