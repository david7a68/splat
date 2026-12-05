//! Session notes, the Timeline page, and recording and processing.
extern crate self as splat;
use splat_content::content;

pub use splat_design::design::layout;
pub use splat_design::{choice, create_reasons, frame_clock, lead, sentence, state_context, word};

use splat_content_ui::{
    auth, content_workspace, design, hermetic, library, lookup, note_editor, npc_generator,
    persistence, roll_table, world,
};
use splat_session_records::{difficulty, encounter_run, encounters, saved_runs};

#[cfg(any(test, feature = "test-support"))]
use splat_content_ui::test_support;

pub mod timeline;

#[path = "../../credentials.rs"]
pub mod credentials;
#[path = "../../processing.rs"]
pub mod processing;
#[path = "../../recording.rs"]
pub mod recording;
/// What a saved reference names now: the one type of a resolved reference (the design crate's,
/// which the encounters' plan offer uses too), which the app re-exports as
/// `crate::screen::resolved` for the DM screen's tiles.
pub use splat_design::design::resolved;
#[path = "../../sessions.rs"]
pub mod sessions;
