//! What the note editor's link picker reads and asks for (`NoteEditor::new`): the campaign's
//! notes by name, the link that reads back to one of them, and the notes it can make. The app
//! gives one to every editor that writes campaign text, so each editor has `[[`, `/` and Ctrl+K
//! with no code of its own (`moves::links`).
//!
//! **Cost.** The picker asks `find` once for each change of the words or of the revision (the
//! best few and a count, never a sort of every match), and `row` only for the rows it shows.
use super::super::picker::PickerRow;
use gpui::{App, SharedString};
use splat_content_ui::note_editor::LinkContext;
use splat_content_ui::note_editor::history::BodyRevision;
use splat_content_ui::npc_generator::{Generated, OpenCard, Tables};
use std::rc::Rc;

/// A row of the picker: a note by its id and its FILE (its path in the campaign or in its
/// package, with `#heading` for a heading), or a Timeline event by its id. Two copies of one note
/// (a sync conflict gives two files one id) are two rows; a pick finds that file again
/// (`LinkSource::place`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoteKey {
    File { id: uuid::Uuid, path: SharedString },
    Event { id: SharedString },
}

/// The link written for a pick: one the vault reads (Obsidian opens it, and the Reader reads it
/// back to the file chosen), or one only Splat reads (a book's entry, a file no name or path can
/// name alone). The row says which before the pick.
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

/// A note the picker asks the campaign to make.
#[derive(Clone, Debug)]
pub enum Made {
    /// `Create “words”`: a plain World note of that name.
    Note { name: String, shown: Option<String> },
    /// A named World entry. Only a promoted session task supplies a summary.
    Entry {
        kind: crate::world::WorldType,
        name: String,
        shown: Option<String>,
        place: Option<uuid::Uuid>,
        summary: String,
    },
    /// `Save NPC` on a rolled NPC.
    Npc(Generated),
}

/// A note planned (`LinkSource::plan`): the file is free now, and `link` is the link to it.
#[derive(Clone, Debug)]
pub struct NewNote {
    pub made: Made,
    pub link: String,
}

/// A new file and the guarded removal of exactly that receipt. An existing
/// image has no receipt and cannot acquire an Undo.
#[derive(Clone)]
pub struct MadeFile {
    pub name: String,
    pub kind: MadeKind,
    pub unmake: Unmake,
}

/// What a made file is: the one owner of the words its result line and its Undo say.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MadeKind {
    /// A World note; the words link to it.
    Note,
    /// An image the DM pasted or dropped; the words embed it. `folder`: where it was saved, as
    /// the DM reads it (`Art`, `the note’s folder`).
    Image {
        folder: String,
        path: std::path::PathBuf,
    },
}

impl MadeKind {
    /// The result line of a file made and written into the note.
    pub fn done(&self, name: &str) -> String {
        match self {
            Self::Note => format!("Added “{name}” to the World and linked it."),
            Self::Image { folder, .. } => format!("Saved “{name}” in {folder} and embedded it."),
        }
    }

    /// Why the Undo cannot put the words back: the link or embed changed since Splat wrote it.
    pub fn words_changed(&self, name: &str) -> String {
        match self {
            Self::Note => format!(
                "The link to “{name}” changed since Splat wrote it, so Undo cannot put the words back. “{name}” stays in the World."
            ),
            Self::Image { folder, .. } => format!(
                "The embed of “{name}” changed since Splat wrote it, so Undo cannot put the words back. “{name}” stays in {folder}."
            ),
        }
    }

    /// The file went, but the words stayed: the note changed as Splat took them out.
    pub fn words_stay(&self, name: &str) -> String {
        match self {
            Self::Note => {
                format!("Removed “{name}”. Its link stays: the note changed as Splat took it out.")
            }
            Self::Image { .. } => {
                format!("Removed “{name}”. Its embed stays: the note changed as Splat took it out.")
            }
        }
    }
}

/// An image the DM gives a note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NewImage {
    /// The clipboard's image: its bytes, which say what kind it is (`world::attach::Format`).
    Pasted { bytes: Vec<u8> },
    /// A file chosen, pasted or dropped on the note.
    File(std::path::PathBuf),
}

/// What `LinkSource::attach` did: the embed to write (`![[name.png]]`), and the file it saved,
/// with its Undo; none for a file that was already in the campaign.
#[derive(Clone)]
pub struct Attached {
    pub embed: String,
    pub made: Option<MadeFile>,
}

/// A folder warning means the file was removed. The host edit must still follow.
pub type Unmake = Rc<dyn Fn(&mut App) -> Result<Option<String>, crate::world::UnmakeError>>;

/// All editors of one note share a card. Each roll, recovery or Undo
/// starts a new draft, even if every word is the same as before.
#[derive(Clone)]
pub struct NpcCard {
    pub(crate) id: uuid::Uuid,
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
    Saved(uuid::Uuid),
    Discard(uuid::Uuid),
    UndoDiscard(uuid::Uuid),
}

/// The title and its current Place form one draft. None includes an explicit Clear.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EntryName {
    pub words: String,
    pub place: Option<uuid::Uuid>,
}

/// The source found a saved title for a task, or a command for this note.
/// A saved name never owns an insertion offset.
pub enum NamePlace {
    Storyline(crate::sessions::StoryTask),
    Command(&'static crate::world::WorldDefinition, String),
}

/// The campaign's notes and Timeline events as the link picker reads them. Each call reads the
/// campaign as it is now.
pub trait LinkSource: 'static {
    /// Whether every index `find` reads is there. O(1). An open picker asks for the rest
    /// (`prepare`), outside a draw; a closed one never does, so no index is made for it.
    fn prepared(&self) -> bool {
        true
    }

    /// Make the indexes `find` reads that are not there yet (the Timeline's names). Called only
    /// while a picker lists notes, and never in a draw.
    fn prepare(&self, _: &mut App) {}

    /// Changes whenever the rows can change (a new read of the campaign's notes). O(1).
    fn revision(&self) -> u64;

    /// The campaign's notes are still being read: no row can show yet.
    fn loading(&self) -> bool;

    /// Campaign-defined types use the same index as the canvas and World form.
    fn custom_types(&self) -> crate::matching::choices::ChoiceList<crate::world::WorldType> {
        Default::default()
    }

    fn proposed_place(&self, _: bool, _: &App) -> Option<uuid::Uuid> {
        None
    }

    fn place_picker(
        &self,
        _: gpui::ElementId,
        _: Rc<std::cell::Cell<Option<uuid::Uuid>>>,
        _: Option<(crate::world::WorldType, String)>,
        _: &mut App,
    ) -> Option<gpui::AnyElement> {
        None
    }

    /// The file and template that the chosen type would use.
    fn destination(&self, name: &str, kind: &crate::world::WorldType) -> Result<String, String> {
        Ok(crate::world::new_entry_path(None, name, kind))
    }

    /// The `best` rows that `words` find (a note by name, heading or words in it; an event by
    /// its name), best first, and how many it found: places in the source's own indexes, read
    /// only through `lower_name`, `row` and `place`. It reads an index, never every note or event.
    fn find(&self, words: &str, best: usize) -> (Vec<usize>, usize);

    /// The lower-case display name of one of the best hits, without resolving its link.
    fn lower_name(&self, at: usize) -> Option<String>;

    /// The literal name tier and whether the best match came from an alias.
    /// A match found only in prose, or by correcting a typo, has no name tier.
    fn name_match(&self, at: usize, words: &str) -> Option<(u8, bool)> {
        splat_content::matching::name_rank(&self.lower_name(at)?, words).map(|tier| (tier, false))
    }

    fn matched_alias(&self, _: usize, _: &str) -> Option<String> {
        None
    }

    /// Prefer a campaign completion to a Library completion. Exact names tie
    /// regardless of origin, including exact aliases.
    fn completion_rank(&self, at: usize, words: &str) -> Option<(u8, bool)> {
        self.name_match(at, words).map(|(tier, _)| (tier, false))
    }

    fn note_type(&self, _: usize) -> Option<String> {
        None
    }

    /// The row at place `at` of `find`'s answer: the note's file, its name, and what tells it
    /// from another of the same name (its path), with `Splat only` when its link works only in
    /// Splat.
    fn row(&self, at: usize) -> Option<PickerRow<NoteKey>>;

    /// Where the note `key` is in the source's index, if it is there.
    fn place(&self, key: &NoteKey) -> Option<usize>;

    /// Split note and heading. A literal note name such as "Room #3" wins.
    fn link_text<'a>(&self, target: &'a str) -> splat::content::links::LinkText<'a> {
        splat::content::links::LinkText::of(target)
    }

    /// Heading and block candidates in one unambiguous note, after typing `#`.
    fn sections(&self, _name: &str) -> Option<(NoteKey, Vec<String>)> {
        None
    }

    /// May a change of file keep this heading or block from the previous target?
    fn has_section(&self, key: &NoteKey, heading: &str) -> bool;

    /// A section pick still has to resolve to the file shown by the picker.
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

    /// The link to the note `key` that the Reader reads back to that file and no other, showing
    /// `shown` when it is given (Ctrl+K on selected words), else the note's name; written for
    /// `context` (`\|` in a table). Why there is none, in the DM's words: the note is gone, or
    /// no link can name that file alone.
    fn link(
        &self,
        key: &NoteKey,
        shown: Option<&str>,
        context: LinkContext,
    ) -> Result<NoteLink, String>;

    /// The link to an entry a row handed on (`kit::drag::Entry`, a drop on the note): that file
    /// in that folder, at its heading, as `link` writes it; or why there is none.
    fn entry_link(
        &self,
        entry: &crate::lookup::EntryFile,
        shown: Option<&str>,
        context: LinkContext,
    ) -> Result<NoteLink, String>;

    /// Plan a note: where `make` would write it and the link to it, or why it would write none
    /// (the file is there), in the DM's words. Writes nothing.
    fn plan(&self, made: Made, context: LinkContext, cx: &mut App) -> Result<NewNote, String>;

    /// Make the planned note through the campaign's one create path (it never writes over a
    /// file), and its Undo; or why it was not made.
    fn make(&self, new: &NewNote, cx: &mut App) -> Result<MadeFile, String>;

    /// Before removing a file made by this editor, check the note that contains its link or
    /// embed. The editor checked `link` at `base`. A host with its own store must still
    /// be able to take the link back. A failed read leaves Undo available.
    fn check_host(
        &self,
        base: BodyRevision,
        link: &str,
        cx: &App,
    ) -> Result<(), crate::world::UnmakeError>;

    /// `image` for the note whose file is `note` (its path in the campaign, or a whole path):
    /// saved, whole and under a free name, where
    /// Obsidian puts the vault's attachments while Splat can show it there, else beside the note;
    /// or, for a dropped file already in the campaign, nothing saved. Or why not, in the DM's
    /// words. It writes nothing into the note: the editor writes the embed.
    fn attach(
        &self,
        note: &std::path::Path,
        image: NewImage,
        cx: &mut App,
    ) -> Result<Attached, String>;

    /// An interrupted World name belongs to the source note, its kind and the
    /// originating task or slash command. Empty words clear it.
    fn entry_name(&self, _: crate::world::WorldType, _: &str) -> Option<EntryName> {
        None
    }

    fn set_entry_name(&self, _: crate::world::WorldType, _: &str, _: &str, _: Option<uuid::Uuid>) {}

    /// Offer a requested name to its editor once. Keep it available for copying
    /// if the editor cannot identify a safe destination in the current words.
    fn resume_name(
        &self,
        _: &splat_content_ui::note_editor::history::Snapshot,
        _: &mut dyn FnMut(NamePlace) -> bool,
    ) {
    }

    /// One card per host, shared by its editors. Closing the layer keeps the card.
    fn held_npc(&self) -> Option<NpcCard> {
        None
    }

    fn discarded_npc(&self) -> Option<(uuid::Uuid, Rc<Generated>)> {
        None
    }

    /// Return the restored card only when Undo consumed this exact discard.
    fn npc_action(&self, _: NpcAction) -> Option<NpcCard> {
        None
    }

    /// The indexed destination shown on a generated NPC card. Does no file I/O.
    fn npc_destination(&self, name: &str) -> Result<String, String>;

    /// The same campaign tables feed the initial roll and every reroll.
    fn npc_tables(&self) -> Result<Tables, String>;
}

/// The rows a search shows: its best. More belong in Lookup; the list says how many it found.
pub const BEST: usize = 8;

/// The link source an editor is given (`NoteEditor::new`).
pub type NoteLinks = Rc<dyn LinkSource>;
