//! Encounter planning and live fights.

extern crate self as splat;
use splat_character::character;
use splat_content::{content, dice};
use splat_content_ui::requests;
pub use splat_design::state_context;

use splat_content_ui::{
    art, auth, campaigns, content_workspace, design, file_batch, hermetic, library, lookup,
    matching, persistence, roll_table, rolls, session_notes as sessions, world,
};

#[cfg(feature = "test-support")]
pub mod tournament_fixtures;

use splat_party::{combat_sync, party};
use splat_session_records::{difficulty, timeline};
#[path = "../../encounter_run.rs"]
pub mod encounter_run;
#[path = "../../encounter_settings.rs"]
pub mod encounter_settings;
#[path = "../../encounters/mod.rs"]
pub mod encounters;
#[path = "../../loot_editor.rs"]
pub mod loot_editor;
