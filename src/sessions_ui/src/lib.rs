//! Session notes, the Timeline page, and their shared state.
extern crate self as splat;
use splat_content::content;

pub use splat_design::{frame_clock, state_context};

use splat_content_ui::{
    content_workspace, design, hermetic, lookup, matching, note_editor, persistence, world,
};
use splat_session_records::{difficulty, encounter_run, encounters, saved_runs};

pub mod timeline;

pub use splat_services::{credentials, processing, recording};
#[path = "../../sessions.rs"]
pub mod sessions;
