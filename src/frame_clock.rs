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
