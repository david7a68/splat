//! Optional per-window costs. Concurrent windows overlap, so use libtest for elapsed time.
use super::capture::DIRECTORY;
use std::io::Write;
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

static ENABLED: LazyLock<bool> =
    LazyLock::new(|| std::env::var("SPLAT_GUI_PROFILE").as_deref() == Ok("1"));

pub(super) fn start() -> Option<Instant> {
    ENABLED.then(Instant::now)
}

pub(super) fn micros(start: Option<Instant>) -> u128 {
    start.map_or(0, |time| time.elapsed().as_micros())
}

#[derive(Default, serde::Serialize)]
pub(super) struct Profile {
    pub fixture_us: u128,
    pub window_us: u128,
    pub settle_draws: usize,
    pub draw_us: u128,
    pub image_reads: usize,
    pub readback_us: u128,
    pub pngs: usize,
    pub png_bytes: usize,
    pub encode_us: u128,
    pub write_us: u128,
}

impl Drop for Profile {
    #[allow(
        clippy::disallowed_methods,
        reason = "a test profile outside the campaign"
    )]
    fn drop(&mut self) {
        if !*ENABLED || std::thread::panicking() {
            return;
        }
        static LOG: LazyLock<Mutex<std::fs::File>> = LazyLock::new(|| {
            Mutex::new(
                std::fs::File::create(DIRECTORY.join("windows.jsonl"))
                    .expect("create the GUI profile"),
            )
        });
        let row = serde_json::json!({"test": std::thread::current().name(), "window": self});
        writeln!(LOG.lock().unwrap(), "{row}").expect("write the GUI profile");
    }
}
