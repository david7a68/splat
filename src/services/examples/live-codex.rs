//! Check both Codex passes on an invented transcript. This uses Codex quota.
use splat_campaign::file_batch;
use splat_design::state_context::StateContext;
use splat_services::{
    processing::{
        self, AudioPlan, Config, ProcessingPlan, Request, cleaned_path, marked_path, review_path,
        summary_path, transcript_path,
    },
    recording::wav_bytes,
};
use splat_session_records::timeline;
use std::{fs, time::Duration};

fn main() {
    if cfg!(feature = "test-support") {
        panic!("Run without test-support for the real Codex command");
    }
    let dir = tempfile::tempdir().unwrap();
    let recording = dir.path().join("night.wav");
    let heard = "um so the the wolfs come out of the ash at dusk and uh Mira rolls a nineteen to hit and does eleven damage. ok everyone we long rest at the old mill for eight hours. next morning we walk to Emberfall which takes uh two days";
    file_batch::create(&recording, &wav_bytes(&[0; 16_000])).unwrap();
    let transcript = format!(
        "---\ntranscript_parts_done: 1\ntranscript_parts: 1\n---\n\n## 00:00:00\n\n{heard}\n"
    );
    file_batch::create(&transcript_path(&recording), transcript.as_bytes()).unwrap();
    let request = Request {
        campaign: None,
        recording: recording.clone(),
        config: Config::default(),
        context: "Session 3. Mira is a character. Emberfall is a town.".into(),
        speech_hint: String::new(),
        speech_key: None,
        llm_key: None,
        codex_program: "codex".into(),
        replace: None,
    };
    let ctx = StateContext::new();
    let approved = ProcessingPlan::read(&recording).unwrap();
    assert_eq!(approved.audio, AudioPlan::TranscriptOnly);
    let mut job = processing::start(&ctx, request, approved, |_| Ok(()));
    let result = loop {
        if let processing::JobUpdate::Done(result) = job.poll() {
            break result;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    for path in [
        cleaned_path(&recording),
        review_path(&recording),
        marked_path(&recording),
        summary_path(&recording),
    ] {
        println!(
            "--- {}\n{}",
            path.display(),
            fs::read_to_string(&path).unwrap_or_default()
        );
    }
    assert_eq!(result, Ok(None));
    let marked = fs::read_to_string(marked_path(&recording)).unwrap();
    let kinds: Vec<_> = timeline::parse_markers(&marked)
        .into_iter()
        .map(|marker| marker.kind)
        .collect();
    println!("{kinds:?}");
    assert!(kinds.contains(&timeline::Kind::LongRest), "{marked}");
    assert!(
        marked.contains("nineteen") || marked.contains("19"),
        "{marked}"
    );
}
