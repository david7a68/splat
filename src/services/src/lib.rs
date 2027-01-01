//! Desktop settings, sign-in, recording and transcript processing.
use splat_content::content;
use splat_content_ui::{auth, content_workspace, persistence, session_notes as sessions};
use splat_design::{design, frame_clock, state_context};
#[cfg(test)]
use splat_session_records::timeline;

#[path = "../../credentials.rs"]
pub mod credentials;
#[path = "../../processing.rs"]
pub mod processing;
#[path = "../../recording.rs"]
pub mod recording;
#[path = "../../settings.rs"]
pub mod settings;
