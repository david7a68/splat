//! What the note editor's link picker reads and asks for (`NoteEditor::new`): the campaign's
//! notes by name, the link that reads back to one of them, and the notes it can make. The app
//! gives one to every editor that writes campaign text, so each editor has `[[`, `/` and Ctrl+K
//! with no code of its own (`moves::links`).
//!
//! **Cost.** The picker asks `find` once for each change of the words or of the revision, and
//! `row` only for the rows in view: a key costs O(rows on screen) at any campaign size.
use super::super::picker::PickerRow;
use gpui::App;
use splat_content_ui::npc_generator::Generated;
use std::rc::Rc;
use uuid::Uuid;

/// The campaign's notes as the link picker reads them. Each call reads the campaign as it is now.
pub trait LinkSource: 'static {
    /// Changes whenever the rows can change (a new read of the campaign's notes). O(1).
    fn revision(&self) -> u64;

    /// The notes whose names hold `words` (trimmed, in lower case, not empty), best first: places
    /// in the source's own index, read only through `row` and `place`. It reads an index, never
    /// every note.
    fn find(&self, words: &str) -> Vec<usize>;

    /// The row at place `at` of `find`'s answer: the note's id, its name, and what tells it from
    /// another of the same name.
    fn row(&self, at: usize) -> Option<PickerRow<Uuid>>;

    /// Where the note `id` is in the source's index, if it is there.
    fn place(&self, id: Uuid) -> Option<usize>;

    /// The link to the note `id` that the Reader reads back to that note and no other, showing
    /// `shown` when it is given (Ctrl+K on selected words), else the note's name.
    fn link(&self, id: Uuid, shown: Option<&str>) -> Option<String>;

    /// Make a note named `name` through the campaign's one create path (it never writes over a
    /// file), and give the link to it; or why it was not made, in the DM's words.
    fn create(&self, name: &str, cx: &mut App) -> Result<String, String>;

    /// A new NPC from the campaign's tables, or why none was made.
    fn roll_npc(&self) -> Result<Generated, String>;

    /// Save `npc` as a World note, and give the link to it; or why it was not saved.
    fn save_npc(&self, npc: &Generated, cx: &mut App) -> Result<String, String>;
}

/// The link source an editor is given (`NoteEditor::new`).
pub type NoteLinks = Rc<dyn LinkSource>;
