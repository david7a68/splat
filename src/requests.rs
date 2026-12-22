//! The requests that one part of the app leaves for another in the state context. The frame logic
//! (`Splat::route`) takes each one and acts.
use crate::state_context::Slot;
use std::{path::PathBuf, sync::Arc};
use uuid::Uuid;

/// The content index that readers resolve their links in.
pub const LINK_INDEX: Slot<Arc<crate::lookup::ContentIndex>> = Slot::new("reader_link_index");
/// The file a reader showed when the DM pressed a note link in it, if it showed one.
pub const CLICKED_READER_DOCUMENT: Slot<Option<crate::lookup::NoteFile>> =
    Slot::new("clicked_reader_document");
/// Use a package's entry in the campaign: the package and the entry.
pub const USE_PACKAGE_ENTRY: Slot<(Uuid, Uuid)> = Slot::new("use_package_entry");

#[derive(Clone)]
pub struct LibraryRepair {
    pub path: PathBuf,
    /// The missing member, among several in one file.
    pub link: Option<(crate::content::Reference, String)>,
}

impl LibraryRepair {
    pub fn file(path: PathBuf) -> Self {
        Self { path, link: None }
    }
}

pub const OPEN_LIBRARY_REPAIR: Slot<LibraryRepair> = Slot::new("open_library_repair");
pub const REVEAL_ENCOUNTER_NPC: Slot<Uuid> = Slot::new("reveal_encounter_npc");
pub const EDIT_RUN_ENCOUNTER: Slot<Uuid> = Slot::new("edit_run_encounter");
pub const OPEN_CAMPAIGN_PACKAGES: Slot<bool> = Slot::new("open_campaign_packages");
pub const OPEN_ACCOUNT_SETTINGS: Slot<bool> = Slot::new("open_account_settings");
/// An encounter's identity changed on disk, so the run and the plan read it again.
pub const ENCOUNTER_IDENTITY_CHANGED: Slot<bool> = Slot::new("encounter_identity_changed");
/// The window got the focus back: Lookup checks the files again.
pub const WINDOW_ACTIVATED: Slot<bool> = Slot::new("window_activated");
