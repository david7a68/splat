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
use splat_content_ui::npc_generator::Generated;
use std::rc::Rc;

/// A note as a row of the picker: its id and its FILE (its path in the campaign or in its
/// package, with `#heading` for a heading). Two copies of one note (a sync conflict gives two
/// files one id) are two rows; a pick finds that file again (`LinkSource::place`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteKey {
    pub id: uuid::Uuid,
    pub path: SharedString,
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
    Note(String),
    /// `Save to World` on a rolled NPC.
    Npc(Generated),
}

/// A note planned (`LinkSource::plan`): the file is free now, and `link` is the link to it.
#[derive(Clone, Debug)]
pub struct NewNote {
    pub made: Made,
    pub link: String,
}

/// The campaign's notes as the link picker reads them. Each call reads the campaign as it is now.
pub trait LinkSource: 'static {
    /// Changes whenever the rows can change (a new read of the campaign's notes). O(1).
    fn revision(&self) -> u64;

    /// The campaign's notes are still being read: no row can show yet.
    fn loading(&self) -> bool;

    /// The `best` notes that `words` find (by name, heading or words in the note), best first,
    /// and how many it found: places in the source's own index, read only through `row` and
    /// `place`. It reads an index, never every note.
    fn find(&self, words: &str, best: usize) -> (Vec<usize>, usize);

    /// The row at place `at` of `find`'s answer: the note's file, its name, and what tells it
    /// from another of the same name (its path), with `Splat only` when its link works only in
    /// Splat.
    fn row(&self, at: usize) -> Option<PickerRow<NoteKey>>;

    /// Where the note `key` is in the source's index, if it is there.
    fn place(&self, key: &NoteKey) -> Option<usize>;

    /// The link to the note `key` that the Reader reads back to that file and no other, showing
    /// `shown` when it is given (Ctrl+K on selected words), else the note's name; written for
    /// `context` (`\|` in a table).
    fn link(&self, key: &NoteKey, shown: Option<&str>, context: LinkContext) -> Option<NoteLink>;

    /// Plan a note: where `make` would write it and the link to it, or why it would write none
    /// (the file is there), in the DM's words. Writes nothing.
    fn plan(&self, made: Made, context: LinkContext, cx: &mut App) -> Result<NewNote, String>;

    /// Make the planned note through the campaign's one create path (it never writes over a
    /// file); or why it was not made.
    fn make(&self, new: &NewNote, cx: &mut App) -> Result<(), String>;

    /// A new NPC from the campaign's tables, or why none was made.
    fn roll_npc(&self) -> Result<Generated, String>;

    /// One part of `npc` rolled again from the campaign's tables, the others kept; or why not
    /// (the part stays).
    fn reroll_npc_part(
        &self,
        npc: &mut Generated,
        part: splat_content_ui::npc_generator::Part,
    ) -> Result<(), String>;
}

/// The rows a search shows: its best. More belong in Lookup; the list says how many it found.
pub const BEST: usize = 8;

/// The link source an editor is given (`NoteEditor::new`).
pub type NoteLinks = Rc<dyn LinkSource>;
