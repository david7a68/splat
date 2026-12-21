//! What the link picker reads and asks for: the campaign's notes, their links, and new notes.
use super::super::picker::PickerRow;
use crate::lookup::EntryFile;
use crate::matching::choices::ChoiceList;
use crate::world::{UnmakeError, WorldDefinition, WorldType};
use gpui::{App, SharedString};
use splat_content_ui::note_editor::LinkContext;
use splat_content_ui::note_editor::history::{BodyRevision, Snapshot};
use splat_content_ui::npc_generator::{Generated, OpenCard, Tables};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteKey {
    File { id: Uuid, path: SharedString },
    Event { id: SharedString },
}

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NewImage {
    Pasted { bytes: Vec<u8> },
    File(PathBuf),
}

#[derive(Clone)]
pub struct Attached {
    pub embed: String,
    pub made: Option<MadeFile>,
}

pub type Unmake = Rc<dyn Fn(&mut App) -> Result<(), UnmakeError>>;

#[derive(Clone)]
pub struct NpcCard {
    pub(crate) id: Uuid,
    pub(crate) draft: Rc<std::cell::RefCell<OpenCard<Generated>>>,
}

impl NpcCard {
    pub(crate) fn new(npc: Generated) -> Self {
        Self {
            id: crate::hermetic::new_uuid(),
            draft: Rc::new(std::cell::RefCell::new(OpenCard::new(npc))),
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

pub trait LinkSource: 'static {
    /// Changes when the rows can change.
    fn revision(&self) -> u64;
    fn loading(&self) -> bool;
    /// The best places in the source's index, and how many it found.
    fn find(&self, words: &str, best: usize) -> (Vec<usize>, usize);
    fn lower_name(&self, at: usize) -> Option<String>;
    fn row(&self, at: usize) -> Option<PickerRow<NoteKey>>;
    fn place(&self, key: &NoteKey) -> Option<usize>;
    fn has_section(&self, key: &NoteKey, heading: &str) -> bool;
    /// The link that reads back to this file and no other, or why there is none.
    fn link(
        &self,
        key: &NoteKey,
        shown: Option<&str>,
        context: LinkContext,
    ) -> Result<NoteLink, String>;
    fn entry_link(
        &self,
        entry: &EntryFile,
        shown: Option<&str>,
        context: LinkContext,
    ) -> Result<NoteLink, String>;
    /// The new note and its link, without a write.
    fn plan(&self, made: Made, context: LinkContext, cx: &mut App) -> Result<NewNote, String>;
    fn make(&self, new: &NewNote, cx: &mut App) -> Result<MadeFile, String>;
    /// Whether the note that holds the link can still give it back.
    fn check_host(&self, base: BodyRevision, link: &str, cx: &App) -> Result<(), UnmakeError>;
    /// Saves an image for the note at this path. The editor writes the embed.
    fn attach(&self, note: &Path, image: NewImage, cx: &mut App) -> Result<Attached, String>;
    fn npc_destination(&self, name: &str) -> Result<String, String>;
    fn npc_tables(&self) -> Result<Tables, String>;

    /// Whether the indexes that `find` reads are made. `prepare` makes them, outside a draw.
    fn prepared(&self) -> bool {
        true
    }

    fn prepare(&self, _: &mut App) {}

    fn custom_types(&self) -> ChoiceList<WorldType> {
        Default::default()
    }

    fn proposed_place(&self, _: bool, _: &App) -> Option<Uuid> {
        None
    }

    fn place_picker(
        &self,
        _: gpui::ElementId,
        _: Rc<std::cell::Cell<Option<Uuid>>>,
        _: Option<(WorldType, String)>,
        _: &mut App,
    ) -> Option<gpui::AnyElement> {
        None
    }

    fn destination(&self, name: &str, kind: &WorldType) -> Result<String, String> {
        Ok(crate::world::new_entry_path(None, name, kind))
    }

    /// How well the name matches, and whether an alias does.
    fn name_match(&self, at: usize, words: &str) -> Option<(u8, bool)> {
        splat_content::matching::name_rank(&self.lower_name(at)?, words).map(|tier| (tier, false))
    }

    fn matched_alias(&self, _: usize, _: &str) -> Option<String> {
        None
    }

    fn completion_rank(&self, at: usize, words: &str) -> Option<(u8, bool)> {
        self.name_match(at, words).map(|(tier, _)| (tier, false))
    }

    fn note_type(&self, _: usize) -> Option<String> {
        None
    }

    /// Splits a note's name from its heading.
    fn link_text<'a>(&self, target: &'a str) -> splat::content::links::LinkText<'a> {
        splat::content::links::LinkText::of(target)
    }

    fn sections(&self, _name: &str) -> Option<(NoteKey, Vec<String>)> {
        None
    }

    fn section_link(
        &self,
        key: &NoteKey,
        heading: &str,
        shown: Option<&str>,
        context: LinkContext,
    ) -> Result<String, String> {
        let link = self.link(key, shown, context)?;
        crate::gui::links::with_section(link.text(), heading, context)
    }

    fn entry_name(&self, _: WorldType, _: &str) -> Option<EntryName> {
        None
    }

    fn set_entry_name(&self, _: WorldType, _: &str, _: &str, _: Option<Uuid>) {}

    /// Offers an unfinished name to its editor once.
    fn resume_name(&self, _: &Snapshot, _: &mut dyn FnMut(NamePlace) -> bool) {}

    fn held_npc(&self) -> Option<NpcCard> {
        None
    }

    fn discarded_npc(&self) -> Option<(Uuid, Rc<Generated>)> {
        None
    }

    fn npc_action(&self, _: NpcAction) -> Option<NpcCard> {
        None
    }
}

pub const BEST: usize = 8;

pub type NoteLinks = Rc<dyn LinkSource>;
