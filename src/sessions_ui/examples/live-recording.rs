//! Check that pw-record finishes a WAV from a silent virtual input.
use splat_sessions_ui::recording::{Health, Layout, Recorder, Tool};
use std::time::Duration;

fn main() {
    let source = std::env::var("SPLAT_TEST_SOURCE").expect("a silent source to record");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("live.wav");
    let mut recorder = Recorder::start(Tool::PwRecord, Some(&source), path.clone()).unwrap();
    // Let it settle, because the stream takes a moment to open.
    std::thread::sleep(Duration::from_secs(1));
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        recorder.poll();
    }
    let health = recorder.health().clone();
    recorder.stop();
    let layout = Layout::read(&path).unwrap();
    println!("{health:?} {layout:?}");
    assert_eq!(
        health,
        Health::Starting,
        "Silence, and not long enough to warn"
    );
    assert_eq!((layout.rate, layout.channels, layout.bits), (16_000, 1, 16));
    assert!(layout.seconds() >= 1, "{layout:?}");
    assert!(!layout.header_wrong);
}
