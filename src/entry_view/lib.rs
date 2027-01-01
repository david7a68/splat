//! The shared reader for catalogue entries and combat cards.
use splat_combat::encounter_run;
use splat_content_ui::{art, hermetic, library, lookup, markdown_view, requests, rolls};
use splat_design::{design, state_context};
use splat_gui_kit::gui;

#[path = "../gui/pages/reader/entry/mod.rs"]
mod entry;

#[cfg(feature = "test-support")]
pub use entry::stat_block;
pub use entry::{
    EntryLink, EntryText, EntryView, LibraryWidth, Member, OnNamed, OnNote, RosterWords, Source,
    art_beside, combat, lookup_subtitle, measured_art, name_line, sheet_read, title_width,
    title_with_art,
};
