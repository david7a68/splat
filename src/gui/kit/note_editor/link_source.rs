//! What the link picker reads and asks for: the campaign's notes, their links, and new notes.
use crate::world::{UnmakeError, WorldDefinition, WorldType};
use gpui::{App, SharedString};
use splat_content_ui::note_editor::history::InsertedLink;
use splat_content_ui::npc_generator::{Card, Generated, OpenCard, Reroll, TableProblem, Tables};
use std::path::PathBuf;
use std::rc::Rc;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteKey {
    File { id: Uuid, path: SharedString },
    Event { id: SharedString },
    Canvas { name: SharedString },
}

impl<V> crate::gui::kit::Identity<V> for NoteKey {}

/// A link that the vault reads, or one that only Splat reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteLink {
    Vault(String),
    SplatOnly(String),
}

impl NoteLink {
    pub fn text(&self) -> &str {
        match self {
            Self::Vault(text) | Self::SplatOnly(text) => text,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Made {
    Note {
        name: String,
        shown: Option<String>,
    },
    Entry {
        kind: WorldType,
        name: String,
        shown: Option<String>,
        place: Option<Uuid>,
        summary: String,
    },
    Npc(Generated),
}

#[derive(Clone, Debug)]
pub struct NewNote {
    pub made: Made,
    pub link: String,
}

#[derive(Clone)]
pub struct MadeFile {
    pub name: String,
    pub kind: MadeKind,
    pub unmake: Unmake,
    pub step: Option<MadeStep>,
}

/// The step that Ctrl+Z takes after the DM left the note with the link.
#[derive(Clone)]
pub struct MadeStep {
    /// The app and the note's result follow one insertion.
    pub keep: KeepMade,
    /// The step took the file away, so the note has no result to show.
    pub taken: Rc<std::cell::Cell<bool>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MadeKind {
    Note,
    /// `folder` is the DM's name for the folder that holds the image.
    Image {
        folder: String,
        path: PathBuf,
    },
}

impl MadeKind {
    pub fn done(&self, name: &str) -> String {
        match self {
            Self::Note => format!("Added “{name}” to the World and linked it."),
            Self::Image { folder, .. } => format!("Saved “{name}” in {folder} and embedded it."),
        }
    }

    /// The link went, and the file did not.
    pub fn kept(&self, name: &str) -> String {
        let place = match self {
            Self::Note => "the World",
            Self::Image { folder, .. } => folder,
        };
        format!("“{name}” is still in {place}.")
    }

    /// Why Undo cannot take the words out: `kept` says if the file is still there.
    pub fn words_changed(&self, name: &str, kept: bool) -> String {
        let (link, place) = match self {
            Self::Note => ("link to", "the World"),
            Self::Image { folder, .. } => ("embed of", folder.as_str()),
        };
        let file = if kept {
            format!("stays in {place}")
        } else {
            "was removed".to_owned()
        };
        format!("The {link} “{name}” changed, so Undo cannot put the words back. The file {file}.")
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum NewImage {
    Pasted { bytes: Vec<u8> },
    File(PathBuf),
}

pub struct Attached {
    pub embed: String,
    pub made: Option<(crate::world::attach::MadeImage, String)>,
}

pub type KeepMade = Rc<dyn Fn(Rc<InsertedLink>, &mut App)>;
pub type Unmake = Rc<dyn Fn(&mut App) -> Result<(), UnmakeError>>;

/// Keep the table warning with the roll through rerolls, Undo and a held card.
/// Only the character's words belong to the saved draft.
#[derive(Clone, PartialEq, serde::Serialize)]
#[serde(transparent)]
pub(crate) struct NoteRoll {
    pub npc: Generated,
    #[serde(skip)]
    pub problems: Vec<TableProblem>,
    #[serde(skip)]
    pub sources: Vec<String>,
}

impl Card for NoteRoll {
    fn npc_mut(&mut self) -> &mut Generated {
        &mut self.npc
    }

    fn set_tables(&mut self, tables: Tables, action: Reroll) {
        tables.update_sources(action, &mut self.sources, &mut self.problems);
    }
}

#[derive(Clone)]
pub struct NpcCard {
    pub(crate) id: Uuid,
    pub(crate) draft: Rc<std::cell::RefCell<OpenCard<NoteRoll>>>,
    /// The DM hid the reminder of this card.
    pub(crate) hidden: Rc<std::cell::Cell<bool>>,
}

impl NpcCard {
    pub(crate) fn new(npc: Generated) -> Self {
        Self::from_roll(NoteRoll {
            npc,
            problems: Vec::new(),
            sources: Vec::new(),
        })
    }

    pub(super) fn roll(tables: Tables) -> Result<Self, String> {
        let npc = splat_content_ui::npc_generator::roll(&tables)?;
        Ok(Self::from_roll(NoteRoll {
            npc,
            problems: tables.problems,
            sources: tables.sources,
        }))
    }

    pub(crate) fn from_roll(roll: NoteRoll) -> Self {
        Self {
            id: crate::hermetic::new_uuid(),
            draft: Rc::new(std::cell::RefCell::new(OpenCard::new(roll))),
            hidden: Rc::default(),
        }
    }
}

pub enum NpcAction {
    Rolled(NpcCard),
    Saved(Uuid),
    Discard(Uuid),
    UndoDiscard(Uuid),
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EntryName {
    pub words: String,
    pub place: Option<Uuid>,
}

pub enum NamePlace {
    Storyline(crate::sessions::StoryTask),
    Command(&'static WorldDefinition, String),
}

pub type NoteLinks = Rc<crate::gui::links::CampaignLinks>;
