//! What one part of the app asks of another.
use crate::{
    content_workspace::CopySource,
    lookup::{EntryFile, NoteFile, card::Destination},
    persistence::Campaign,
    state_context::Slot,
    world::{
        MadeNote, SceneSession,
        reader::{AddToFight, Join},
    },
};
use std::{path::PathBuf, sync::Arc};
use uuid::Uuid;

/// A new name of an encounter, and what it does with the links in the plans.
pub struct EncounterRenamed {
    pub id: Uuid,
    /// The path of its file, without `.md`.
    pub file: String,
    pub old: String,
    /// Whether the links that say the old name go to the file, or why one in a plan stays.
    pub moves: Result<bool, String>,
}

/// A planned start stopped at the editor. Back can point to the same line, never start it.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanRetry {
    pub session: Uuid,
    pub encounter: Uuid,
    pub key: Arc<str>,
    pub copies: usize,
}

/// A part that has no app in hand leaves this in its own `asks`. `Splat::route` takes them all.
pub enum Ask {
    Entry(Uuid),
    Open(Destination),
    NoteLink(String, Option<NoteFile>),
    /// The words of a `lookup:` link.
    Words(String),
    /// Search for a name that no note has.
    Find(String),
    Event(String),
    /// This long rest counts for the starting HP of its session.
    FullHp(String),
    Session(Uuid),
    /// The session whose plan opened the editor, and the file that it showed.
    BackToSession(Uuid, Option<Uuid>),
    BackToFight(PlanRetry),
    SessionsPage,
    /// The form of a new session. The way out of it goes back to the page that asked.
    SessionForm,
    Encounters,
    NewEncounter,
    Rule(Uuid),
    /// A participant of the run, by its place.
    Arrival(usize),
    AddToFight(AddToFight),
    Join(Join),
    SceneLog(SceneLog),
    Evening(Evening),
    /// Add a saved encounter or group to the plan that asked for it.
    PlanLink(Uuid, Result<String, String>),
    /// The old name and the new one.
    GroupRenamed(String, String),
    EncounterRenamed(EncounterRenamed),
    NpcMade(Campaign, MadeNote),
    Copy(CopySource),
    /// This campaign's settings file changed.
    Manifest,
    CampaignWritten,
    ReadFiles,
    ReadRuns,
    ContinueRun,
    File(EntryFile),
    Packages,
    /// A group of the run, by its file.
    RunGroup(String),
}

/// A line for the Log of `entry` from a task of a session’s note.
#[derive(Clone)]
pub struct SceneLog {
    pub entry: Uuid,
    pub name: String,
    pub words: String,
    pub session: SceneSession,
}

/// What the note of `session` gets from its play: Timeline events by id, and World notes.
#[derive(Clone)]
pub struct Evening {
    pub session: Uuid,
    pub events: Vec<String>,
    pub notes: SeenNotes,
}

/// World notes as they were at one moment, each by its id and its file: a note without a type gets
/// another id with a type or another file name.
#[derive(Clone, Default)]
pub struct SeenNotes {
    pub notes: Vec<(Uuid, String)>,
    /// The number of moves in Splat that came before.
    pub moves: usize,
}

/// A file to repair in the Library, and the link in it that is wrong.
#[derive(Clone)]
pub struct LibraryRepair {
    pub path: PathBuf,
    pub link: Option<RepairLink>,
}

impl LibraryRepair {
    pub fn file(path: PathBuf) -> Self {
        Self { path, link: None }
    }
}

#[derive(Clone)]
pub struct RepairLink {
    pub owner: Uuid,
    pub target: crate::content::Reference,
    pub words: String,
}

pub enum RepairPlace {
    StatBlock,
    Row(usize),
}

impl RepairLink {
    /// Use the same reference for the button and the current draft. A correction ends its warning.
    pub fn place(&self, entry: &crate::content::Entry) -> Option<RepairPlace> {
        if entry.id != self.owner {
            return None;
        }
        if entry.kind == "world" && crate::world::creature(entry).as_ref() == Some(&self.target) {
            return Some(RepairPlace::StatBlock);
        }
        crate::content::list_formats::row_linking(entry, &self.target).map(RepairPlace::Row)
    }
}

pub const LINK_INDEX: Slot<Arc<crate::lookup::ContentIndex>> = Slot::new("reader_link_index");
/// A link that the DM pressed in drawn Markdown.
pub const PRESSED_LINK: Slot<Ask> = Slot::new("pressed_link");
/// The window got the focus back: Lookup checks the files again.
pub const WINDOW_ACTIVATED: Slot<bool> = Slot::new("window_activated");
