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
    /// Every read of the frame clock outside this file, by file, outside test modules: a count
    /// that can only shrink. Ruling L9 (layout PR 2a): a timed result or word ends in its
    /// owner's update, which also asks for a repaint at its end; a reader or a footer's
    /// construction never reads the clock. The reads left are the acts that start a timer and
    /// the owner updates that end one:
    ///
    /// - `design::results`: `Results::record_timed` (the act's time), `Results::expire` and
    ///   the entry's own end check;
    /// - `gui::recovery`: poll the draft timer and restart it after a checkpoint;
    /// - `recording`: the recorder's start, a heard sound (`poll`, `simulate_health`), and
    ///   `Recorder::expire`;
    /// - `sessions::page`: the stop (`stop_recorder`), `Sessions::settle_words`, and the page's
    ///   disk look and folder scan (`Sessions::poll`), so a test that holds the clock decides
    ///   when they come due.
    /// - `timeline`: the edit that starts a save timer and the poll that saves and checks
    ///   for file changes.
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
        assert_eq!(
            found, listed,
            "a timed word ends in its owner's update, not where it is read (ruling L9); a \
             removed read lowers its row"
        );
    }
}
