//! A world entry's text while the DM writes it where it is read: one draft per note, shared by
//! World's reader and Lookup's, and the one path every World write to a note's file takes.
//!
//! - **One owner of the words.** `Texts` holds at most one draft (`Text`) per campaign and note.
//!   The window gives every host a handle to its `WorldNotes` at construction.
//! - **One writer of one file.** `Texts::write` is the only way a World act (a value change, a
//!   Log line, a tick, a rename, the edit form's Save, an Undo) changes a note's file. When the
//!   note's draft holds unsaved words, they are saved first, as an ordinary save by the draft;
//!   then the change is written over what that save wrote. Two writes in order by one owner:
//!   Splat makes no disk conflict with itself, the act's write never carries typing, and the
//!   bytes its Undo puts back hold the DM's words. A failed save stops the act. The change takes
//!   the plain path (read, patch, write while the file holds what was read), and the draft then
//!   takes the file's new words.
//! - **Line endings.** The words hold `\n` endings (`NoteBody`), and a file whose text Splat
//!   saves has `\n` endings throughout (`FileDraft::save`). The byte guard compares the raw
//!   bytes, and a note the DM only reads, or changes only by a value, keeps its bytes.
//! - **Saved work stays saved.** Typed words are saved `SAVE_AFTER` after the DM stops
//!   (`Texts::poll`), at Ctrl+S and on the way to anything that can lose them. The file is
//!   replaced only while it holds the bytes Splat read (`FileDraft::save`); other bytes make a
//!   conflict, and the DM chooses (`overwrite`, `reload` with its Undo).
//! - **The index follows at the end.** An autosave does not reload the content index. The
//!   notes saved since the last reload wait until the DM leaves them (`Texts::poll`).
use super::Change;
use crate::file_act::WriteUndo;
use crate::lookup::Item;
use crate::note_draft::{DraftState, FileDraft, NoteFile, ReloadUndo, Save};
use crate::persistence::Campaign;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

/// How often a shown draft looks at its file for an edit made elsewhere.
const CHECK_DISK_EVERY: Duration = Duration::from_secs(1);

/// Only edited notes take a place. Closing a reader must not make its saved
/// history another live draft for timers, writes, recovery or read-only tiles.
const RECENT_EDITS: usize = 32;

/// What a write refused for, in the DM's words.
pub const CHOOSE_FIRST: &str =
    "The note changed on disk. Choose between your text and the file first.";

/// The blocks of a world entry's text that Splat manages (`NoteEditor::managed`): the Splat data
/// call-out and a Splat comment, each drawn as one muted line with its name.
pub fn managed_block(block: &str) -> Option<String> {
    let block = block.trim_start();
    if let Some(found) = crate::note_editor::callout::callout(block)
        && found.fold == crate::note_editor::callout::Fold::Folded
        && block[found.kind.clone()].eq_ignore_ascii_case("note")
        && found.title_words(block).starts_with("Splat data")
    {
        return Some("Splat data".to_owned());
    }
    let tag = block.trim_start().strip_prefix("<!-- splat:")?;
    let tag: String = tag
        .chars()
        .take_while(|letter| letter.is_alphanumeric() || *letter == '_' || *letter == '-')
        .collect();
    Some(if tag.is_empty() {
        "Splat data".to_owned()
    } else {
        format!("Splat {}", tag.replace(['_', '-'], " "))
    })
}

/// What Overwrite says when the file changed again after its comparison was drawn.
pub const CHANGED_AGAIN: &str =
    "The file changed again. Nothing was written. Look at its words below, then choose.";

/// An entry keeps its ID through a move. A plain World note has the ID of its
/// campaign-relative path only while the file is still a plain World note.
pub(super) fn file_id(relative: &str, text: &str) -> Option<Uuid> {
    splat::content::file_id(text).whole().or_else(|| {
        let front = crate::session_notes::split_note(text).map(|(front, _)| front);
        (super::role_of(relative, front, None) == Some(super::Role::World))
            .then(|| super::note_id(relative))
    })
}

/// A World note's properties (if any) and matching title stay outside the editor.
#[derive(Clone, Debug)]
pub struct WorldFile {
    root: std::path::PathBuf,
    /// The note's name: a first `# <name>` line is the title, part of the head.
    name: String,
}

impl NoteFile for WorldFile {
    type Record = ();
    fn split<'a>(&self, text: &'a str) -> Option<(&'a str, &'a str)> {
        super::edit::split_text(text, &self.name)
    }

    fn note_id(&self, path: &Path, text: &str) -> Option<Uuid> {
        file_id(&super::indexed_path(&self.root, path), text)
    }
}

/// The reader that last edited the shared draft. It shows any notices about the draft.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Place {
    World,
    Lookup,
}

/// What the editor should show beside the words. A conflict pauses file writes only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextState {
    /// The words are saved, or wait for the timer.
    Writing,
    /// The file changed on disk under unsaved words: the DM chooses.
    Conflict { disk: Arc<str>, seen_at: u64 },
    /// The file is gone from its place.
    Missing,
    /// The last save failed; the words wait in the draft. Its words.
    Failed(String),
}

/// What one frame draws of a text.
#[derive(Clone, Debug)]
pub struct TextView {
    /// The draft's words, their revision and the log that leads to them: what an editor follows
    /// (`NoteEditor::new`). One note, one history, in World and in Lookup alike.
    pub snapshot: crate::note_editor::history::Snapshot,
    /// The words (`snapshot.words`).
    pub words: Arc<str>,
    pub state: TextState,
    /// A hint from opening the file or the last disk check. The writer always checks again.
    pub read_only: Option<&'static str>,
    /// Only a confirmed file write earns this receipt. A recovery copy is independent.
    pub saved: bool,
    pub choice_warning: Option<String>,
}

/// One note's text draft.
struct Text {
    draft: FileDraft<WorldFile>,
    read_only: Option<crate::library::ReadOnly>,
    #[cfg(any(test, feature = "test-support"))]
    save_attempts: usize,
    campaign: Uuid,
    id: Uuid,
    /// The file, relative to the campaign's folder. It follows the index (a move in Obsidian).
    relative: String,
    /// The draft and its original baseline, until the next edit.
    dropped: Option<ReloadUndo>,
    /// The draw that last drew an editor of it (`Store::draw`): it is shown while that is the
    /// last completed draw, however many times the frame logic runs between two draws.
    drawn_in: u64,
    /// The draw in which its editor had the keyboard.
    writing_in: u64,
    /// Saved since the content index last read it.
    stale: bool,
    /// The place whose editor last wrote it (or first drew it): a notice about it shows in
    /// that reader's footer only, so one cause is said once.
    place: Place,
}

impl Text {
    fn open(campaign: &Campaign, item: &Item) -> Result<Self, String> {
        let text = super::file_fault::read_note(&campaign.path, &item.entry.path)?;
        let draft = FileDraft::of_text(
            &campaign.path.join(&item.entry.path),
            WorldFile {
                root: campaign.path.clone(),
                name: item.entry.name.clone(),
            },
            Some(item.entry.id),
            text,
        )?;
        Ok(Self::with_draft(
            campaign,
            item.entry.id,
            item.entry.path.clone(),
            Place::World,
            draft,
        ))
    }

    fn with_draft(
        campaign: &Campaign,
        id: Uuid,
        relative: String,
        place: Place,
        mut draft: FileDraft<WorldFile>,
    ) -> Self {
        draft.root = Some(campaign.path.clone());
        Self {
            read_only: crate::library::ReadOnly::of(&campaign.path, &draft.path),
            draft,
            #[cfg(any(test, feature = "test-support"))]
            save_attempts: 0,
            campaign: campaign.id,
            id,
            relative,
            dropped: None,
            drawn_in: 0,
            writing_in: 0,
            stale: false,
            place,
        }
    }

    fn view(&self) -> TextView {
        let snapshot = self.draft.body.snapshot();
        TextView {
            words: snapshot.words.clone(),
            snapshot,
            state: self.state(),
            read_only: self.read_only.map(|why| match why {
                crate::library::ReadOnly::File => {
                    "This file is read only. Changes stay in your local draft."
                }
                crate::library::ReadOnly::Folder => {
                    "The campaign folder is read only. Changes stay in your local draft."
                }
            }),
            saved: self.draft.state == DraftState::Saved,
            choice_warning: self.draft.choice_warning(),
        }
    }

    /// An editor can have unsaved words or a fault, or have saved before `poll` asks the
    /// index to read the file. After that the index is the source, and it takes in the write
    /// a moment later. A clean note kept for Undo cannot override the index.
    fn ahead_of_index(&self) -> bool {
        self.draft.unsaved() || (self.stale && self.draft.state == DraftState::Saved)
    }

    fn state(&self) -> TextState {
        match &self.draft.state {
            DraftState::Conflict { words, seen_at, .. } => TextState::Conflict {
                disk: words.clone(),
                seen_at: *seen_at,
            },
            DraftState::Missing { .. } => TextState::Missing,
            _ => self
                .draft
                .problem()
                .map_or(TextState::Writing, TextState::Failed),
        }
    }

    fn check_access(&mut self) {
        self.read_only = crate::library::ReadOnly::of(&self.draft.file.root, &self.draft.path);
    }

    /// A draft whose file went: when its note is at its path again (the same path or a new
    /// one), its words can be saved over the bytes it read, or meet other bytes as a conflict.
    fn recheck(&mut self) {
        if self.draft.waits_for_file() {
            // Only this note's bytes: another note at the path is not this note come back, and
            // bytes whose id cannot be read are not shown to be it.
            drop(self.draft.meet_file());
        }
    }

    /// The index moved the note (a rename or a move in Obsidian keeps its identity): the draft
    /// follows its file and its name.
    fn follow_item(&mut self, campaign: &Campaign, item: &Item) {
        if self.relative != item.entry.path {
            self.relative.clone_from(&item.entry.path);
            self.draft.path = campaign.path.join(&item.entry.path);
            self.check_access();
        }
        if self.draft.file.name != item.entry.name && !self.draft.unsaved() {
            self.draft.file.name.clone_from(&item.entry.name);
        }
    }

    /// Save now, when there is something to save. A save that wrote marks the note for the
    /// index. True when it wrote the file.
    fn save(&mut self) -> bool {
        if self.draft.can_save() {
            #[cfg(any(test, feature = "test-support"))]
            {
                self.save_attempts += 1;
            }
            if self.draft.save().published().is_some() {
                self.read_only = None;
                self.stale = true;
                return true;
            }
        }
        false
    }
}

/// A text draft that `Discard draft` let go, kept whole for its `Undo discard`.
pub struct Discarded(Box<Text>);

impl Discarded {
    /// The note's name.
    pub fn name(&self) -> &str {
        &self.0.draft.file.name
    }

    /// The campaign the draft is of.
    pub fn campaign(&self) -> Uuid {
        self.0.campaign
    }

    /// The note the draft is of.
    pub fn id(&self) -> Uuid {
        self.0.id
    }
}

/// What a write did: the whole text the act was made from and the file it left (equal when the
/// act changed nothing), and the Undo made from what the guarded writer did (`None` when nothing
/// was written).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub before: String,
    pub after: String,
    pub undo: Option<WriteUndo>,
}

impl Written {
    /// The act changed the file.
    pub fn changed(&self) -> bool {
        self.before != self.after
    }

    /// The act's result and Undo. Its bytes are the writer's, so an act that wrote nothing has
    /// none.
    pub(crate) fn change(
        self,
        campaign: Uuid,
        path: &str,
        word: String,
        kind: super::ChangeKind,
    ) -> Result<super::Change, String> {
        Ok(super::Change {
            campaign,
            path: path.to_owned(),
            undo: self.undo.ok_or("Nothing changed.")?,
            word,
            kind,
            created: Vec::new(),
            link_refusal: None,
        })
    }
}

#[derive(Default)]
struct Names {
    by_note: std::collections::HashMap<Uuid, String>,
    changed: bool,
}

#[derive(Default)]
struct Store {
    draft_editor: splat_content::recovery::Editor,
    checkpoint: splat_content::recovery::Checkpoint<Vec<TextStamp>>,
    texts: Vec<Text>,
    recent: std::collections::VecDeque<Text>,
    /// A pending rename follows the note's identity in both readers.
    names: std::collections::HashMap<Uuid, Names>,
    /// More than one unfinished question can depend on the same note ID.
    answer_sources: std::collections::HashMap<(Uuid, Uuid), usize>,
    /// The draw now going on (`Texts::begin_draw`): the facts "shown" and "has the keyboard"
    /// are of a draw, never of a pass of the frame logic.
    draw: u64,
    /// When the shown drafts last looked at their files.
    checked: Option<Instant>,
    // File actions can outlive the reader that started them. A later confirmed
    // write clears only that file's warning. Open prose drafts have a save row.
    warnings: std::collections::BTreeMap<std::path::PathBuf, String>,
    /// How many times this store wrote a note's file (`Texts::writes`).
    writes: u64,
}

impl Store {
    fn take_recent(&mut self, campaign: Uuid, id: Uuid) -> Option<Text> {
        let at = self
            .recent
            .iter()
            .position(|text| text.campaign == campaign && text.id == id)?;
        self.recent.remove(at)
    }

    fn find(&mut self, campaign: Uuid, id: Uuid) -> Option<&mut Text> {
        self.texts
            .iter_mut()
            .find(|text| text.campaign == campaign && text.id == id)
    }

    /// Two copies can share an ID and a replacement can reuse a path.
    /// Only the live draft of this specific file can take or block its Undo.
    fn for_undo(&mut self, campaign: Uuid, id: Uuid, path: &Path) -> Option<&mut Text> {
        self.find(campaign, id)
            .filter(|text| text.draft.path == path)
    }
}

/// The owner of a file warning. The link holds the path. A save, discard or
/// move ends the warning, and a new fault replaces the reason on the next draw.
pub struct ExternalEdit {
    campaign: Uuid,
    id: Uuid,
}

impl ExternalEdit {
    pub fn owner(&self) -> (Uuid, Uuid) {
        (self.campaign, self.id)
    }

    pub fn can_retry(&self, texts: &Texts) -> bool {
        texts
            .store
            .borrow_mut()
            .find(self.campaign, self.id)
            .is_some_and(|text| text.draft.can_save())
    }

    pub fn words(&self, texts: &Texts, path: &Path) -> Option<String> {
        let store = texts.store.borrow();
        let text = store.texts.iter().find(|text| {
            text.campaign == self.campaign && text.id == self.id && text.draft.path == path
        })?;
        let mut message = match &text.draft.state {
            DraftState::Conflict { .. } => {
                Some("Splat kept your draft because the file changed outside Splat.".into())
            }
            DraftState::Missing { .. } => {
                Some("Splat kept your draft because it could not find the note.".into())
            }
            // Keep the writer’s complete diagnosis, including both file names
            // when a displaced file could not be restored.
            _ if text.draft.has_unwritten_changes() => text
                .draft
                .problem()
                .map(|reason| format!("Splat could not save before opening Obsidian.\n{reason}")),
            _ => None,
        }?;
        if let Some(previous) = text.draft.choice_warning() {
            message.push('\n');
            message.push_str(&previous);
        }
        Some(message)
    }
}

/// One window's World drafts and file renames, kept across campaign changes.
pub struct WorldNotes {
    texts: Texts,
    renames: super::rename_file::Renames,
}

impl Default for WorldNotes {
    fn default() -> Self {
        Self {
            texts: Texts::for_window(),
            renames: Default::default(),
        }
    }
}

impl WorldNotes {
    pub fn texts(&self) -> &Texts {
        &self.texts
    }

    pub fn reader(&self) -> super::Reader {
        super::Reader::new(self.texts.clone(), self.renames.clone())
    }
}

/// A handle to the window's drafts. Clones share the same words and history.
#[derive(Clone)]
pub struct Texts {
    store: Rc<RefCell<Store>>,
}

/// A live or parked answer holds its source ID in both readers. Dropping
/// the last answer for that source releases it, including on campaign switch.
pub struct AnswerSource {
    texts: Texts,
    key: (Uuid, Uuid),
}

impl Drop for AnswerSource {
    fn drop(&mut self) {
        let sources = &mut self.texts.store.borrow_mut().answer_sources;
        let count = sources.get_mut(&self.key).expect("registered answer");
        *count -= 1;
        if *count == 0 {
            sources.remove(&self.key);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static STORES_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(PartialEq)]
struct TextStamp {
    id: Uuid,
    relative: String,
    name: String,
    place: Place,
    revision: crate::note_draft::BackupRevision,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct SavedText {
    relative: String,
    name: String,
    place: Place,
    backup: crate::note_draft::Backup,
}

impl Texts {
    /// A failed save or a conflict can leave authored words in memory indefinitely.
    /// Recover the original baseline so a newer file still needs an explicit choice.
    pub fn recover(&self, drafts: &mut splat_content::recovery::Drafts, campaign: &Campaign) {
        use std::collections::BTreeMap;
        let mut store = self.store.borrow_mut();
        let (renames, saved_names) = drafts.claim::<std::collections::HashMap<Uuid, String>>(
            &store.draft_editor,
            splat_content::recovery::Kind::WORLD_RENAMES,
        );
        let names = store.names.entry(campaign.id).or_default();
        if !names.changed && renames.is_open(drafts) {
            renames.unchanged(drafts);
        } else {
            if let Some(kept) = saved_names {
                names.by_note.extend(kept);
            }
            renames.changes(drafts, !names.by_note.is_empty(), || &names.by_note);
            names.changed = false;
        }
        let (texts, texts_work) = drafts.claim::<BTreeMap<Uuid, SavedText>>(
            &store.draft_editor,
            splat_content::recovery::Kind::WORLD_TEXT,
        );
        if let Some(mut saved) = texts_work {
            store.texts.retain(|text| {
                if text.campaign != campaign.id {
                    return true;
                }
                if text.draft.unsaved() {
                    saved.remove(&text.id);
                }
                !saved.contains_key(&text.id)
            });
            for (id, item) in saved {
                store.take_recent(campaign.id, id);
                let path = campaign.path.join(&item.relative);
                let file = WorldFile {
                    root: campaign.path.clone(),
                    name: item.name,
                };
                if let Ok(draft) = FileDraft::recover(&path, file, Some(id), item.backup) {
                    store.texts.push(Text::with_draft(
                        campaign,
                        id,
                        item.relative,
                        item.place,
                        draft,
                    ));
                }
            }
        }
        let Store {
            texts: open,
            checkpoint,
            ..
        } = &mut *store;
        let dirty = open
            .iter()
            .filter(|text| text.campaign == campaign.id && text.draft.unsaved());
        let key: Vec<_> = dirty
            .clone()
            .map(|text| TextStamp {
                id: text.id,
                relative: text.relative.clone(),
                name: text.draft.file.name.clone(),
                place: text.place,
                revision: text.draft.backup_revision(),
            })
            .collect();
        checkpoint.capture(texts, drafts, (!key.is_empty()).then_some(key), || {
            dirty
                .map(|text| {
                    (
                        text.id,
                        SavedText {
                            relative: text.relative.clone(),
                            name: text.draft.file.name.clone(),
                            place: text.place,
                            backup: text.draft.backup(),
                        },
                    )
                })
                .collect::<BTreeMap<_, _>>()
        });
    }

    #[cfg(test)]
    pub(super) fn new() -> Self {
        Self::for_window()
    }

    fn for_window() -> Self {
        #[cfg(any(test, feature = "test-support"))]
        STORES_MADE.set(STORES_MADE.get() + 1);
        Self {
            store: Rc::default(),
        }
    }

    /// The text of `item` for its editor at `place` in this frame: its draft, made from the file
    /// the first time. The draft follows a move of the note.
    pub fn view(&self, campaign: &Campaign, item: &Item, place: Place) -> Result<TextView, String> {
        let mut store = self.store.borrow_mut();
        let draw = store.draw;
        let text = match store
            .texts
            .iter()
            .position(|text| text.campaign == campaign.id && text.id == item.entry.id)
        {
            Some(at) => &mut store.texts[at],
            None => {
                let previous = store.take_recent(campaign.id, item.entry.id);
                let mut text = Text::open(campaign, item)?;
                // Reopen from disk as usual, even when the index still has the old
                // bytes. The parked draft includes its original header boundary:
                // a title typed into the body must stay in the body for Undo.
                if let Some(saved) = previous
                    && saved.draft.path == text.draft.path
                    && saved.draft.file.name == text.draft.file.name
                    && saved.draft.file_text() == text.draft.file_text()
                {
                    text.draft = saved.draft;
                }
                text.place = place;
                store.texts.push(text);
                store.texts.last_mut().expect("just pushed")
            }
        };
        text.follow_item(campaign, item);
        text.drawn_in = draw;
        // The index sees the note again: a draft whose file went looks at it now.
        text.recheck();
        Ok(text.view())
    }

    /// A read-only view must neither open a draft nor keep an editor alive.
    /// A sync copy can share an ID, and a different note can take over the path.
    pub fn held_view(
        &self,
        campaign: &Campaign,
        file: &crate::lookup::NoteFile,
    ) -> Option<TextView> {
        self.store
            .borrow()
            .texts
            .iter()
            .find(|text| {
                text.campaign == campaign.id
                    && text.id == file.id()
                    && text.draft.path == campaign.path.join(file.path())
                    && text.ahead_of_index()
            })
            .map(Text::view)
    }

    /// A missing tile can still offer the words held for its path. A path
    /// alone cannot choose between two drafts left by a file replacement.
    pub fn waiting_at(
        &self,
        campaign: Uuid,
        path: &str,
    ) -> Option<crate::note_editor::history::Snapshot> {
        let store = self.store.borrow();
        let mut held = store.texts.iter().filter(|text| {
            text.campaign == campaign
                && text.draft.unsaved()
                && (text.relative == path || text.relative.strip_suffix(".md") == Some(path))
        });
        let text = held.next()?;
        held.next().is_none().then(|| text.draft.body.snapshot())
    }

    /// World, Lookup and screen tiles all check the same draft before removing a linked file.
    pub fn check_link(
        &self,
        campaign: Uuid,
        id: Uuid,
        base: crate::note_editor::history::BodyRevision,
    ) -> Result<(), super::UnmakeError> {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .ok_or_else(super::UnmakeError::host_changed)?
            .draft
            .check_link(base)
    }

    /// The DM's edit in an editor at `place`, made against the words at `base`: the draft's
    /// one typing history takes it (`NoteBody::edit`, never refused; an edit from older words
    /// is carried). Every view of the note follows the logged change.
    pub fn edit(
        &self,
        campaign: Uuid,
        id: Uuid,
        place: Place,
        base: crate::note_editor::history::BodyRevision,
        edit: crate::note_editor::history::Edit,
    ) -> Option<crate::note_editor::history::Applied> {
        let mut store = self.store.borrow_mut();
        let text = store.find(campaign, id)?;
        let applied = text.draft.body.edit(base, edit);
        text.draft.edited();
        text.dropped = None;
        text.place = place;
        Some(applied)
    }

    /// Ctrl+Z (`back`) or Ctrl+Y in an editor of the note: a step of the note's one history,
    /// whichever view the DM is in. True when it stepped.
    pub fn step(&self, campaign: Uuid, id: Uuid, place: Place, back: bool) -> bool {
        let mut store = self.store.borrow_mut();
        let Some(text) = store.find(campaign, id) else {
            return false;
        };
        let stepped = if back {
            text.draft.body.undo()
        } else {
            text.draft.body.redo()
        };
        if stepped.is_none() {
            return false;
        }
        text.draft.edited();
        text.dropped = None;
        text.place = place;
        true
    }

    /// The draft's words of the note now, for its editor (`OnEdit`'s and `OnStep`'s answer).
    pub fn snapshot(
        &self,
        campaign: Uuid,
        id: Uuid,
    ) -> Option<crate::note_editor::history::Snapshot> {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .map(|text| text.draft.body.snapshot())
    }

    /// The Sections menu uses the draft's count, cached per revision.
    pub fn word_count(&self, campaign: Uuid, id: Uuid) -> Option<usize> {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .map(|text| text.draft.body.word_count())
    }

    /// The draft's words of the note now, with their headings (`NoteBody::headings`: read
    /// once per change of the words).
    pub fn headings(
        &self,
        campaign: Uuid,
        id: Uuid,
    ) -> Option<(
        crate::note_editor::history::Snapshot,
        crate::note_draft::headings::SharedHeadings,
    )> {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .map(|text| (text.draft.body.snapshot(), text.draft.body.headings()))
    }

    /// The app's own write of the whole words at `place`, the caret after it at `caret` (a
    /// section tile's `Add the heading`): one closed step of the note's one history, which
    /// Ctrl+Z takes back (`NoteBody::own_words`).
    pub fn own(&self, campaign: Uuid, id: Uuid, place: Place, words: String, caret: usize) {
        let mut store = self.store.borrow_mut();
        let Some(text) = store.find(campaign, id) else {
            return;
        };
        if text
            .draft
            .body
            .own_words(words, Some((caret..caret, false)))
        {
            text.draft.edited();
            text.dropped = None;
            text.place = place;
        }
    }

    /// The app's own write of the whole words at `place` (a test's typing): one step of the
    /// note's one history (`NoteBody::own_words`).
    pub fn edited(&self, campaign: Uuid, id: Uuid, place: Place, words: &str) {
        let mut store = self.store.borrow_mut();
        let Some(text) = store.find(campaign, id) else {
            return;
        };
        if text.draft.body.same_words(words) {
            return;
        }
        let _ = text.draft.body.own_words(words.to_owned(), None);
        text.draft.edited();
        text.dropped = None;
        text.place = place;
    }

    /// The editor of the note has the keyboard in the draw going on.
    pub fn writing(&self, campaign: Uuid, id: Uuid) {
        let mut store = self.store.borrow_mut();
        let draw = store.draw;
        if let Some(text) = store.find(campaign, id) {
            text.writing_in = draw;
        }
    }

    /// A draw starts (after the frame logic, before the pages): the drafts it draws are the
    /// shown ones from now on. The frame logic only reads this; running it again between two
    /// draws changes nothing.
    pub fn begin_draw(&self) {
        self.store.borrow_mut().draw += 1;
    }

    /// A file link names a path, not a note. A duplicate can share the ID, and a
    /// different note can take over the path. Only inspect the linked file.
    pub fn prepare_external_edit(&self, path: &Path) -> Option<ExternalEdit> {
        let mut store = self.store.borrow_mut();
        let file = std::cell::LazyCell::new(|| std::fs::read_to_string(path).ok());
        let text = store.texts.iter_mut().find(|text| {
            text.draft.path == path
                && text.draft.unsaved()
                && file
                    .as_deref()
                    .and_then(|words| file_id(&text.relative, words))
                    .is_none_or(|id| id == text.id)
        })?;
        if text.save() {
            store.writes += 1;
            return None;
        }
        text.draft.has_unwritten_changes().then_some(ExternalEdit {
            campaign: text.campaign,
            id: text.id,
        })
    }

    /// Save the note's words now (Ctrl+S, leaving the note).
    pub fn save_now(&self, campaign: Uuid, id: Uuid) {
        let mut store = self.store.borrow_mut();
        if let Some(text) = store.find(campaign, id)
            && text.save()
        {
            store.writes += 1;
        }
    }

    /// Make the saves the timer would make, without waiting for it.
    pub fn save_pending(&self) {
        self.save_each(|text| text.draft.autosaves() && text.save());
    }

    /// Closing also retries failed saves. Each draft gets one turn before the checkpoint.
    pub fn flush_for_close(&self) {
        self.save_each(Text::save);
    }

    fn save_each(&self, save: impl Fn(&mut Text) -> bool) {
        let mut store = self.store.borrow_mut();
        let mut wrote = 0;
        for text in &mut store.texts {
            if save(text) {
                wrote += 1;
            }
        }
        store.writes += wrote;
    }

    /// How many times this store wrote a note's file: a save, an act's write, an overwrite or
    /// an Undo. A change means Splat wrote a note since the last look (a file rename's check,
    /// `world::rename_file`).
    pub fn writes(&self) -> u64 {
        self.store.borrow().writes
    }

    /// Once a frame, before the pages draw: save the drafts the DM stopped typing in
    /// `SAVE_AFTER` ago, let a shown clean draft follow its file every `CHECK_DISK_EVERY`, and
    /// forget a draft that holds nothing and is not shown. Gives the notes the content index
    /// should read, saved since its last read: the DM left them (no editor of one had the
    /// keyboard in the last frame). Each look is one file per open draft, never per note.
    pub fn poll(&self, now: Instant) -> crate::lookup::Changed {
        let mut store = self.store.borrow_mut();
        let check = store
            .checked
            .is_none_or(|at| now.duration_since(at) >= CHECK_DISK_EVERY);
        if check {
            store.checked = Some(now);
        }
        let mut reload = crate::lookup::Changed::Nothing;
        let draw = store.draw;
        let mut wrote = 0;
        for text in &mut store.texts {
            // Facts of the last completed draw, which this pass only reads.
            let (shown, writing) = (text.drawn_in == draw, text.writing_in == draw);
            #[cfg(not(any(test, feature = "test-support")))]
            if text.draft.due_at(now) && text.save() {
                wrote += 1;
            }
            // No editor drew it in the last draw: the DM left the note (another note, another
            // page, Lookup closed, another campaign). Its words are saved now, not later.
            if !shown && text.draft.autosaves() && text.save() {
                wrote += 1;
            }
            if check {
                if shown {
                    text.check_access();
                    text.draft.follow_disk();
                }
                // A draft whose file went looks for it again, at its path.
                text.recheck();
            }
            if text.stale && !writing {
                text.stale = false;
                reload.add(crate::lookup::Changed::note(text.campaign, &text.relative));
            }
        }
        store.writes += wrote;
        let Store { texts, recent, .. } = &mut *store;
        for text in texts.extract_if(.., |text| {
            text.drawn_in != draw
                && text.writing_in != draw
                && !text.draft.unsaved()
                && text.dropped.is_none()
        }) {
            if text.draft.state == DraftState::Saved && text.draft.body.steps() != (0, 0) {
                if recent.len() == RECENT_EDITS {
                    recent.pop_front();
                }
                recent.push_back(text);
            }
        }
        reload
    }

    /// Whether the timer has words to save soon, or a shown text looks at its file (the frame
    /// logic asks for a frame then).
    pub fn timer_busy(&self) -> bool {
        self.store
            .borrow()
            .texts
            .iter()
            .any(|text| text.draft.autosaves() || text.drawn_in == self.store.borrow().draw)
    }

    /// A refused Overwrite can replace the disk version. A reader comparing the old
    /// version needs a fresh pair, without reopening a note that is no longer drawn.
    pub fn comparison(
        &self,
        campaign: Uuid,
        id: Uuid,
    ) -> Option<(u64, crate::note_editor::history::Snapshot, Arc<str>)> {
        let mut store = self.store.borrow_mut();
        let text = store.find(campaign, id)?;
        let DraftState::Conflict { seen_at, words, .. } = &text.draft.state else {
            return None;
        };
        Some((*seen_at, text.draft.body.snapshot(), words.clone()))
    }

    /// A control drawn in either reader can act only on the draft and disk versions it showed.
    pub fn same_conflict(
        &self,
        campaign: Uuid,
        id: Uuid,
        disk: u64,
        draft: crate::note_editor::history::BodyRevision,
    ) -> bool {
        self.comparison(campaign, id)
            .is_some_and(|(seen_at, snapshot, _)| seen_at == disk && snapshot.revision == draft)
    }

    /// `Overwrite with my draft`: the draft's words over the file's, the file's head kept. Its
    /// result's Undo puts the file's bytes back.
    pub fn overwrite(&self, campaign: &Campaign, id: Uuid) -> Result<Change, String> {
        let mut store = self.store.borrow_mut();
        let text = store
            .find(campaign.id, id)
            .ok_or("This text is no longer open.")?;
        let wrote = match text.draft.overwrite() {
            Save::Skipped => return Err("Look at the file’s words first.".into()),
            Save::Refused(_) => {
                return Err(text
                    .draft
                    .problem()
                    .unwrap_or_else(|| CHANGED_AGAIN.to_owned()));
            }
            Save::Published(wrote) => wrote,
        };
        let undo = WriteUndo::of(&wrote).ok_or(CHANGED_AGAIN)?;
        text.stale = true;
        let path = text.relative.clone();
        let word = super::edit::saved(&text.draft.file.name, &path);
        store.writes += 1;
        Ok(Change {
            campaign: campaign.id,
            path,
            undo,
            word,
            kind: super::ChangeKind::Edit,
            created: Vec::new(),
            link_refusal: None,
        })
    }

    /// `Use disk version`: the file's words; the draft's wait for `Undo reload` until the
    /// DM types again.
    pub fn reload(&self, campaign: Uuid, id: Uuid) -> Result<(), String> {
        let mut store = self.store.borrow_mut();
        let text = store
            .find(campaign, id)
            .ok_or("This text is no longer open.")?;
        text.dropped = Some(text.draft.reload_keeping_undo()?);
        Ok(())
    }

    /// Whether `Undo reload` of the note's text is offered.
    pub fn reloaded(&self, campaign: Uuid, id: Uuid) -> bool {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .is_some_and(|text| text.dropped.is_some())
    }

    /// Undo restores the original draft and checks the file again before any save.
    pub fn undo_reload(&self, campaign: Uuid, id: Uuid) {
        let mut store = self.store.borrow_mut();
        let Some(text) = store.find(campaign, id) else {
            return;
        };
        if let Some(undo) = text.dropped.take() {
            text.draft.undo_reload(undo);
        }
    }

    pub fn has_name_draft(&self, campaign: Uuid, note: Uuid) -> bool {
        self.store
            .borrow()
            .names
            .get(&campaign)
            .is_some_and(|names| names.by_note.contains_key(&note))
    }

    pub(super) fn rename_draft(&self, campaign: Uuid, note: Uuid) -> Option<String> {
        self.store
            .borrow()
            .names
            .get(&campaign)?
            .by_note
            .get(&note)
            .cloned()
    }

    pub(super) fn set_rename(&self, campaign: Uuid, note: Uuid, words: Option<String>) {
        let mut store = self.store.borrow_mut();
        let names = store.names.entry(campaign).or_default();
        if let Some(words) = words {
            names.by_note.insert(note, words);
        } else {
            names.by_note.remove(&note);
        }
        names.changed = true;
    }

    pub fn answer_source(&self, campaign: Uuid, note: Uuid) -> AnswerSource {
        let key = (campaign, note);
        *self
            .store
            .borrow_mut()
            .answer_sources
            .entry(key)
            .or_default() += 1;
        AnswerSource {
            texts: self.clone(),
            key,
        }
    }

    pub(super) fn guard_identity(&self, campaign: Uuid, note: Uuid) -> Result<(), String> {
        self.guard_rename(campaign, note)?;
        if self
            .store
            .borrow()
            .answer_sources
            .contains_key(&(campaign, note))
        {
            return Err("Finish or discard this note’s answers in Questions first.".into());
        }
        Ok(())
    }

    /// Every path that can remove the note or give it another identity asks
    /// this store. Otherwise its F2 draft would lose the row that opens it.
    pub(super) fn guard_rename(&self, campaign: Uuid, note: Uuid) -> Result<(), String> {
        if self.has_name_draft(campaign, note) {
            Err(
                "This note has an unsaved name. Press F2 on its World row to finish or discard it."
                    .into(),
            )
        } else {
            Ok(())
        }
    }

    /// A linking note can be dirty even after the DM removed the old link in
    /// its draft. Do not force a disk conflict with the rename or its Undo.
    pub(super) fn writing_files<'a>(
        &self,
        campaign: Uuid,
        mut paths: impl Iterator<Item = &'a str>,
    ) -> bool {
        let store = self.store.borrow();
        let dirty = store
            .texts
            .iter()
            .filter(|text| text.campaign == campaign && text.draft.unsaved())
            .map(|text| text.relative.as_str())
            .collect::<std::collections::HashSet<_>>();
        !dirty.is_empty() && paths.any(|path| dirty.contains(path))
    }

    /// A creation receipt can be newer than the index. Check the identity and
    /// path that the write actually used, in either reader of this campaign.
    pub(super) fn protects_note(&self, campaign: Uuid, id: Uuid, path: &str) -> bool {
        self.store.borrow().texts.iter().any(|text| {
            text.campaign == campaign
                && (text.id == id || text.relative == path)
                && text.draft.unsaved()
        })
    }

    /// Do these shared drafts still need the newly made note?
    pub(super) fn protects(&self, target: &super::creation::Target, campaign: Uuid) -> bool {
        self.protects_note(campaign, target.id, &target.path)
            || self.store.borrow().texts.iter().any(|text| {
                text.campaign == campaign
                    && text.draft.unsaved()
                    && target.linked(&text.relative, text.draft.body.as_str())
            })
    }

    /// The drafts with words the file does not hold, in this campaign: their note, file and
    /// words (the guards count them; the footer names those whose note is not editable now).
    pub fn unsaved(&self, campaign: Uuid) -> Vec<(Uuid, String, String)> {
        self.store
            .borrow()
            .texts
            .iter()
            .filter(|text| text.campaign == campaign && text.draft.unsaved())
            .map(|text| {
                (
                    text.id,
                    text.relative.clone(),
                    text.draft.body.as_str().to_owned(),
                )
            })
            .collect()
    }

    /// The drafts of this campaign that hold words the file does not and whose note `writable`
    /// says no editor shows now (it is gone, it cannot be read, or it is no longer the DM's to
    /// write), last written at `place`: their note, name, and whether the file is gone, for that
    /// reader's footer.
    pub fn waiting(
        &self,
        campaign: Uuid,
        place: Place,
        writable: impl Fn(Uuid) -> bool,
    ) -> Vec<(Uuid, String, bool)> {
        let mut waiting: Vec<_> = self
            .store
            .borrow()
            .texts
            .iter()
            .filter(|text| {
                text.campaign == campaign
                    && text.place == place
                    && text.draft.unsaved()
                    && !writable(text.id)
            })
            .map(|text| {
                (
                    text.id,
                    text.draft.file.name.clone(),
                    text.draft.state.is_missing(),
                )
            })
            .collect();
        waiting.sort_by(|a, b| a.1.cmp(&b.1));
        waiting
    }

    /// The draft's words of the note (`Copy draft text`).
    pub fn words_of(&self, campaign: Uuid, id: Uuid) -> Option<String> {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .map(|text| text.draft.body.as_str().to_owned())
    }

    /// Texts are shared by both readers. Only the one where the DM last
    /// edited each note should offer to take them back to it.
    pub(super) fn any_edit_in(
        &self,
        place: Place,
        mut found: impl FnMut(Uuid, &str) -> bool,
    ) -> bool {
        self.store.borrow().texts.iter().any(|text| {
            text.place == place && text.draft.unsaved() && found(text.id, &text.draft.file.name)
        })
    }

    /// Whether note `id`'s draft in `place` holds words its file does not: over the drafts the
    /// DM opened, never the notes.
    pub fn unsaved_at(&self, id: Uuid, place: Place) -> bool {
        self.store
            .borrow()
            .texts
            .iter()
            .any(|text| text.id == id && text.place == place && text.draft.unsaved())
    }

    /// Whether any draft, in any campaign, holds words the file does not.
    pub fn any_unsaved(&self) -> bool {
        self.store
            .borrow()
            .texts
            .iter()
            .any(|text| text.draft.unsaved())
    }

    /// `Discard draft` of a text whose note is gone or cannot be read: the draft leaves the
    /// store and comes back to the caller, which keeps it for `Undo discard` (`restore`).
    pub fn discard(&self, campaign: Uuid, id: Uuid) -> Option<Discarded> {
        let mut store = self.store.borrow_mut();
        let at = store
            .texts
            .iter()
            .position(|text| text.campaign == campaign && text.id == id)?;
        Some(Discarded(Box::new(store.texts.remove(at))))
    }

    /// Whether `Undo discard` of `discarded` can be made now: refused, with its reason, while
    /// the note has a draft with words of its own (they are never dropped for the old ones).
    pub fn can_restore(&self, discarded: &Discarded) -> Result<(), String> {
        let mut store = self.store.borrow_mut();
        match store.find(discarded.0.campaign, discarded.0.id) {
            Some(text) if text.draft.unsaved() => Err(format!(
                "{} has unsaved words now. Save or discard them first.",
                discarded.0.draft.file.name
            )),
            _ => Ok(()),
        }
    }

    /// `Undo discard`: the draft comes back whole, its words with the bytes they were based on,
    /// in place of a clean draft of the note (it was shown again; its place follows the index).
    /// It then meets the file as a save does (`FileDraft::meet_file`): a file that came back with
    /// other bytes is the ordinary conflict choice. Over a draft with words of its own, nothing
    /// changes and the discard comes back with the reason.
    pub fn restore(&self, discarded: Discarded) -> Result<(), (Discarded, String)> {
        let mut store = self.store.borrow_mut();
        let Discarded(mut text) = discarded;
        store.take_recent(text.campaign, text.id);
        let open = store
            .texts
            .iter()
            .position(|open| open.campaign == text.campaign && open.id == text.id);
        if let Some(at) = open {
            if store.texts[at].draft.unsaved() {
                let reason = format!(
                    "{} has unsaved words now. Save or discard them first.",
                    text.draft.file.name
                );
                return Err((Discarded(text), reason));
            }
            let open = store.texts.remove(at);
            text.relative = open.relative;
            text.draft.path = open.draft.path;
            text.drawn_in = open.drawn_in;
        }
        drop(text.draft.meet_file());
        store.texts.push(*text);
        Ok(())
    }

    pub(super) fn file_written(&self, path: &Path, warning: Option<&str>) {
        let mut store = self.store.borrow_mut();
        store.recent.retain(|text| text.draft.path != path);
        if let Some(words) = warning {
            store
                .warnings
                .insert(path.to_owned(), format!("{} — {words}", path.display()));
        } else {
            store.warnings.remove(path);
        }
    }

    pub fn write_warning(&self) -> Option<String> {
        self.store.borrow().warnings.values().next().cloned()
    }

    pub fn dismiss_write_warning(&self) {
        self.store.borrow_mut().warnings.pop_first();
    }

    /// The one World write to a note's file (see the module). The unsaved words of the note's
    /// draft are saved first (`save_first`); then the file is read, `patch` gets it whole and
    /// returns it whole (or why it refuses), and it is written only while the file still holds
    /// what was read. Nothing is written when `patch` changes nothing.
    ///
    /// `note` is the note the act is for: the write is bound to it, whatever path it is at now.
    /// A file at the path that holds another note is not this note, and nothing is written.
    /// A plain note uses its path ID.
    pub fn write(
        &self,
        campaign: &Campaign,
        relative: &str,
        note: Uuid,
        patch: impl FnOnce(&str) -> Result<String, String>,
    ) -> Result<Written, String> {
        self.save_first(campaign, note)?;
        let before = super::file_fault::read_note(&campaign.path, relative)?;
        if file_id(relative, &before) != Some(note) {
            return Err(format!(
                "{relative} now holds another note. Nothing was written."
            ));
        }
        let after = patch(&before)?;
        let written = self.commit(campaign, relative, before, after)?;
        if written.changed()
            && let Some(text) = self.store.borrow_mut().find(campaign.id, note)
        {
            text.draft.follow_disk();
        }
        Ok(written)
    }

    /// An unreadable header has no reliable ID. Only the repair editor's exact
    /// starting bytes can authorise replacing it. Never take a draft by path.
    pub(super) fn repair(
        &self,
        campaign: &Campaign,
        relative: &str,
        baseline: &str,
        draft: &str,
    ) -> Result<Written, String> {
        let before = super::file_fault::read_note(&campaign.path, relative)?;
        if before != baseline {
            return Err(crate::library::NOTE_CHANGED.as_str().into());
        }
        self.commit(campaign, relative, before, draft.to_owned())
    }

    fn commit(
        &self,
        campaign: &Campaign,
        relative: &str,
        before: String,
        after: String,
    ) -> Result<Written, String> {
        let mut undo = None;
        if after != before {
            #[allow(
                clippy::disallowed_methods,
                reason = "Texts has checked the open draft or the exact baseline for repair"
            )]
            let (_, wrote) =
                crate::file_act::save_entry(&campaign.path, relative, Some(&before), &after)?;
            self.file_written(&campaign.path.join(relative), wrote.unsynced());
            undo = WriteUndo::of(&wrote);
            self.store.borrow_mut().writes += 1;
        }
        Ok(Written {
            before,
            after,
            undo,
        })
    }

    /// The one World Undo of a write (`Change::undo`): with the note's draft through
    /// `FileDraft::undo_write`, else `file_act::Restore::put_back`. Either way only while the file
    /// holds exactly the bytes the write left, and the file gets back exactly the bytes it
    /// replaced. A note whose text is in conflict, or holds unsaved words, refuses.
    pub fn undo_write(
        &self,
        campaign: &Campaign,
        relative: &str,
        undo: &WriteUndo,
    ) -> Result<(), String> {
        let mut store = self.store.borrow_mut();
        let path = campaign.path.join(relative);
        let note = file_id(relative, undo.written());
        let restored = file_id(relative, undo.replaced());
        if note != restored {
            // Undo of assigning an ID restores a different owner. A FileDraft
            // must never write bytes of another identity. Check both owners,
            // then restore the file through the guarded file operation below.
            for id in note.into_iter().chain(restored) {
                if let Some(text) = store.for_undo(campaign.id, id, &path)
                    && text.draft.has_unwritten_changes()
                {
                    return Err(crate::note_draft::UndoRefused::Unsaved.words().to_owned());
                }
            }
        } else if let Some(text) = note.and_then(|note| store.for_undo(campaign.id, note, &path)) {
            if text.draft.state.is_conflict() {
                return Err(CHOOSE_FIRST.to_owned());
            }
            // The Undo is an act's write: the note's typing history ends here, and nothing
            // keeps an Undo of the Undo.
            let (_undone, save) = text
                .draft
                .undo_write(undo)
                .map_err(|refused| refused.words().to_owned())?;
            if save.published().is_none() {
                return Err(text
                    .draft
                    .problem()
                    .unwrap_or_else(|| CHOOSE_FIRST.to_owned()));
            }
            text.stale = true;
            store.warnings.remove(&path);
            store.writes += 1;
            return Ok(());
        }
        drop(store);
        use crate::file_act::Restore;
        Restore::Entry(undo, &campaign.path, relative)
            .put_back(|error| error.note_words(relative))
            .map(|warning| {
                self.file_written(&path, warning.as_deref());
                self.store.borrow_mut().writes += 1;
            })
    }

    /// The note's file at `relative`, whole, for an act that is made from it (a list change, the
    /// edit form's Save): the unsaved words of the note's draft are saved first (`save_first`),
    /// so the file holds them, and the act's own write follows (`write`).
    pub fn whole(&self, campaign: &Campaign, relative: &str, note: Uuid) -> Result<String, String> {
        self.save_first(campaign, note)?;
        super::file_fault::read_note(&campaign.path, relative)
    }

    /// Before an act writes the note `note`: its draft (found by the note, never by a path) has
    /// its unsaved words saved first, as an ordinary save by that draft. The act then
    /// writes over what the save wrote, so Splat makes no conflict with itself, and the act's
    /// Undo puts back bytes that hold the DM's words. A text in conflict, or a save that fails,
    /// stops the act with its reason; a draft whose file went leaves the act to the file's read.
    fn save_first(&self, campaign: &Campaign, note: Uuid) -> Result<(), String> {
        let mut store = self.store.borrow_mut();
        let Some(text) = store.find(campaign.id, note) else {
            return Ok(());
        };
        // While the note's text is in conflict, nothing else writes the note: the DM chooses
        // first, so no act is made from bytes the DM has not seen.
        if text.draft.state.is_conflict() {
            return Err(CHOOSE_FIRST.to_owned());
        }
        if !text.draft.can_save() {
            return Ok(());
        }
        if text.save() {
            store.writes += 1;
        }
        let Some(text) = store.find(campaign.id, note) else {
            return Ok(());
        };
        match &text.draft.state {
            DraftState::Failed(_) | DraftState::Unconfirmed { .. } => {
                Err(text.draft.problem().unwrap_or_default())
            }
            DraftState::Conflict { .. } => Err(CHOOSE_FIRST.to_owned()),
            // The file went: its read says so.
            _ => Ok(()),
        }
    }

    /// Whether the note's draft holds no unsaved words and the file is `text`, the bytes it last
    /// read or wrote.
    pub fn holds(&self, campaign: &Campaign, note: Uuid, text: &str) -> bool {
        self.store
            .borrow_mut()
            .find(campaign.id, note)
            .is_some_and(|draft| !draft.draft.unsaved() && draft.draft.file_text() == Some(text))
    }

    /// A file move Splat made (`FileRename`) of the note `note`: its draft follows it.
    pub fn moved(&self, campaign: &Campaign, note: Option<Uuid>, to: &str) {
        let Some(note) = note else { return };
        let mut store = self.store.borrow_mut();
        store.take_recent(campaign.id, note);
        if let Some(text) = store.find(campaign.id, note) {
            text.relative = to.to_owned();
            text.draft.path = campaign.path.join(to);
            text.check_access();
            if !text.draft.unsaved() {
                text.draft.follow_disk();
            }
        }
    }

    /// Let the next frame make a shown draft's regular disk check immediately.
    #[cfg(any(test, feature = "test-support"))]
    pub fn check_next_poll(&self) {
        self.store.borrow_mut().checked = None;
    }

    /// The file's bytes the note's conflict view compares with (`FileDraft::disk`), for a check.
    #[cfg(any(test, feature = "test-support"))]
    pub fn disk(&self, campaign: Uuid, id: Uuid) -> Option<String> {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .and_then(|text| text.draft.disk().map(str::to_owned))
    }

    /// The draft's words of the note, for a check.
    #[cfg(any(test, feature = "test-support"))]
    pub fn words(&self, campaign: Uuid, id: Uuid) -> Option<String> {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .map(|text| text.draft.body.as_str().to_owned())
    }

    /// Count attempts separately from successful writes, including repeated failures.
    #[cfg(any(test, feature = "test-support"))]
    pub fn save_attempts(&self, campaign: Uuid, id: Uuid) -> usize {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .unwrap()
            .save_attempts
    }

    /// A test's failing disk for the note's draft (`FileDraft::failing_write`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn fail_writes(&self, campaign: Uuid, id: Uuid, code: Option<i32>) {
        if let Some(text) = self.store.borrow_mut().find(campaign, id) {
            text.draft.failing_write = code;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    #[allow(
        clippy::disallowed_methods,
        reason = "a test writes fixtures and outside changes in a temporary folder"
    )]
    fn plain_words_keep_their_file_and_recover_against_its_original_bytes() {
        use std::fs;
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Sample", dir.path());
        let relative = "Notes/Ash Cove.md";
        let path = dir.path().join(relative);
        fs::create_dir(path.parent().unwrap()).unwrap();
        let words = "**Deep** water by [[North Tower|the tower]].\n";
        fs::write(&path, format!("\u{feff}{words}")).unwrap();
        let tower = "Notes/North Tower.md";
        let tower_id = crate::world::note_id(tower);
        let tower_path = dir.path().join(tower);
        fs::write(&tower_path, "The beacon.").unwrap();
        let id = crate::world::note_id(relative);
        let index = crate::lookup::ContentIndex::load(&[], Some(&campaign)).unwrap();
        let item = &index.items[index.position(id).unwrap()];
        let texts = Texts::new();
        let original = fs::metadata(&path).unwrap().permissions();
        let mut locked = original.clone();
        locked.set_readonly(true);
        fs::set_permissions(&path, locked).unwrap();
        let view = texts.view(&campaign, item, Place::World).unwrap();
        fs::set_permissions(&path, original).unwrap();
        assert!(
            view.read_only.is_some() && !view.saved,
            "opening warns before typing"
        );
        assert_eq!(
            &*view.words, words,
            "the editor starts with the raw Markdown"
        );
        let edited = format!("{words}At low tide.");
        texts.edited(campaign.id, id, Place::Lookup, &edited);
        texts.save_pending();
        let file = crate::lookup::NoteFile::new(id, relative);
        assert_eq!(
            texts
                .held_view(&campaign, &file)
                .as_ref()
                .map(|view| &*view.words),
            Some(edited.as_str()),
            "the tile keeps a save until poll asks the index to read it"
        );
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("\u{feff}{edited}")
        );

        texts.edited(campaign.id, id, Place::World, "My draft.");
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
        texts.recover(&mut drafts, &campaign);
        for _ in 0..2 {
            drafts.finish();
            texts.recover(&mut drafts, &campaign);
        }
        assert_eq!(
            drafts.encodings(splat_content::recovery::Kind::WORLD_TEXT),
            1,
            "idle World prose"
        );
        let head = "---\ntags: [coast]\n---\n\n# Ash Cove\n\n";
        let outside = format!("{head}From disk.");
        fs::write(&path, &outside).unwrap();
        drafts.restart();
        let restored = Texts::new();
        restored.recover(&mut drafts, &campaign);
        let view = restored.view(&campaign, item, Place::Lookup).unwrap();
        assert_eq!(&*view.words, "My draft.");
        let TextState::Conflict { disk, seen_at } = view.state else {
            panic!("an outside edit needs a choice");
        };
        assert_eq!(&*disk, "From disk.");
        let first = view.snapshot.revision;
        assert!(restored.same_conflict(campaign.id, id, seen_at, first));
        assert!(!restored.same_conflict(campaign.id, id, seen_at.wrapping_sub(1), first));
        restored.edited(campaign.id, id, Place::World, "My draft. More.");
        assert!(!restored.same_conflict(campaign.id, id, seen_at, first));
        let other = &index.items[index.position(tower_id).unwrap()];
        restored.view(&campaign, other, Place::Lookup).unwrap();
        restored.edited(campaign.id, tower_id, Place::Lookup, "The beacon is out.");
        restored.save_pending();
        assert_eq!(
            fs::read_to_string(&tower_path).unwrap(),
            "The beacon is out."
        );
        restored.recover(&mut drafts, &campaign);
        drafts.restart();
        let restored = Texts::new();
        restored.recover(&mut drafts, &campaign);
        let current = restored.view(&campaign, item, Place::Lookup).unwrap();
        assert!(matches!(current.state, TextState::Conflict { .. }));
        assert_eq!(&*current.words, "My draft. More.");
        assert_eq!(fs::read_to_string(&path).unwrap(), outside);
        let change = restored.overwrite(&campaign, id).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{head}My draft. More.")
        );
        change.undo(&restored, &campaign).unwrap();
        assert_eq!(
            restored.words(campaign.id, id).as_deref(),
            Some("From disk.")
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), outside);

        // A read-only tile observes the draft without postponing the save on leave.
        let observing = Texts::new();
        observing.view(&campaign, item, Place::Lookup).unwrap();
        observing.edited(campaign.id, id, Place::Lookup, "Leaving.");
        observing.begin_draw();
        let other = Campaign::local(Uuid::new_v4(), "Other", dir.path());
        for (owner, note, name, matches) in [
            (&campaign, id, relative, true),
            (&other, id, relative, false),
            (&campaign, Uuid::new_v4(), relative, false),
            (&campaign, id, "Notes/Copy.md", false),
        ] {
            let file = crate::lookup::NoteFile::new(note, name);
            let view = observing.held_view(owner, &file);
            assert_eq!(
                view.as_ref().map(|view| &*view.words),
                matches.then_some("Leaving."),
                "a plain tile requires the same campaign, ID and path: {note} {name}"
            );
        }
        observing.poll(Instant::now());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{head}Leaving."),
            "a read-only tile does not delay the last editor's save"
        );
        assert!(observing.snapshot(campaign.id, id).is_none());
        // The same path and ID under another campaign cannot claim the history.
        observing.view(&other, item, Place::World).unwrap();
        assert!(!observing.step(other.id, id, Place::World, true));
        observing.view(&campaign, item, Place::World).unwrap();
        assert!(observing.step(campaign.id, id, Place::World, true));
        assert_eq!(
            observing.words(campaign.id, id).as_deref(),
            Some("From disk.")
        );
        observing.begin_draw();
        observing.poll(Instant::now());
        observing.view(&campaign, item, Place::Lookup).unwrap();
        assert!(observing.step(campaign.id, id, Place::Lookup, false));
        observing.begin_draw();
        observing.poll(Instant::now());
        // Even a properties-only change ends a parked typing history.
        fs::write(&path, format!("{}Leaving.", head.replace("coast", "town"))).unwrap();
        let view = observing.view(&campaign, item, Place::World).unwrap();
        assert_eq!(&*view.words, "Leaving.");
        assert!(!observing.step(campaign.id, id, Place::World, true));
        fs::write(&path, &outside).unwrap();

        // A missing tile knows only its path. A replacement can leave two drafts there.
        let saved = Texts::new();
        let single = Texts::new();
        let pair = Texts::new();
        for store in [&saved, &single, &pair] {
            store.view(&campaign, item, Place::Lookup).unwrap();
        }
        for store in [&single, &pair] {
            store.edited(campaign.id, id, Place::Lookup, &edited);
        }
        let replacement = Uuid::new_v4();
        fs::write(
            &path,
            format!("---\nsplat_schema: 2\nsplat_id: {replacement}\nsplat_kind: world\nsplat_name: Ash Cove\n---\nNew note."),
        )
        .unwrap();
        let replaced = crate::lookup::ContentIndex::load(&[], Some(&campaign)).unwrap();
        let new_item = &replaced.items[replaced.position(replacement).unwrap()];
        pair.view(&campaign, new_item, Place::World).unwrap();
        pair.edited(campaign.id, replacement, Place::World, "New draft.");
        fs::remove_file(&path).unwrap();
        for (case, store, owner, expected) in [
            ("one draft", &single, campaign.id, Some(edited.as_str())),
            ("two drafts", &pair, campaign.id, None),
            ("saved", &saved, campaign.id, None),
            ("another campaign", &single, other.id, None),
        ] {
            for name in [relative, "Notes/Ash Cove"] {
                let held = store.waiting_at(owner, name);
                assert_eq!(
                    held.as_ref().map(|snapshot| &*snapshot.words),
                    expected,
                    "copy needs one unsaved draft: {case} at {name}"
                );
            }
        }
        fs::write(&path, &outside).unwrap();

        // A warned replacement still reaches the index. A refusal after more
        // typing leaves both the saved copy and its warning alone.
        let pending = Texts::new();
        pending.begin_draw();
        pending.view(&campaign, item, Place::World).unwrap();
        pending.edited(campaign.id, id, Place::World, "Published.");
        splat_campaign::file_batch::fail_folder_sync(true);
        pending.save_pending();
        splat_campaign::file_batch::fail_folder_sync(false);
        let event = || (pending.writes(), pending.poll(Instant::now()));
        let first = event();
        pending.edited(campaign.id, id, Place::Lookup, "Unwritten.");
        pending.fail_writes(campaign.id, id, Some(28));
        let warning = pending.prepare_external_edit(&path).unwrap();
        let reason = warning.words(&pending, &path).unwrap();
        let refused = (event(), fs::read_to_string(&path).unwrap());
        pending.fail_writes(campaign.id, id, None);
        pending.flush_for_close();
        let changed = crate::lookup::Changed::note(campaign.id, relative);
        assert_eq!(
            (
                first,
                refused,
                reason.contains("did not confirm"),
                reason.contains("Disk is full"),
                event(),
                fs::read_to_string(&path).unwrap(),
                warning.words(&pending, &path)
            ),
            (
                (1, changed.clone()),
                (
                    (1, crate::lookup::Changed::Nothing),
                    format!("{head}Published.")
                ),
                true,
                true,
                (2, changed),
                format!("{head}Unwritten."),
                None
            ),
            "only published words reach the index and only a successful retry clears both warnings"
        );

        // The first save already contains the title and blanks the DM typed.
        // A second save must not prepend them again as part of the header.
        fs::write(&path, "Start").unwrap();
        let typed = Texts::new();
        typed.view(&campaign, item, Place::World).unwrap();
        for words in ["# Ash Cove\n\nWords", "# Ash Cove\n\nWords continued"] {
            typed.edited(campaign.id, id, Place::World, words);
            typed.save_pending();
        }
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "# Ash Cove\n\nWords continued",
            "a typed title stays in the same editor through the second save"
        );
        let next = "# Ash Cove\n\nWords after a restart";
        typed.edited(campaign.id, id, Place::World, next);
        let mut checkpoint = splat_content::recovery::Drafts::new(Some(campaign.id));
        typed.recover(&mut checkpoint, &campaign);
        checkpoint.restart();
        let reopened = Texts::new();
        reopened.recover(&mut checkpoint, &campaign);
        reopened.save_pending();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            next,
            "recover the typed title exactly once"
        );

        let file = WorldFile {
            root: dir.path().to_owned(),
            name: "Ash Cove".into(),
        };
        let saved = serde_json::json!({
            "source": "# Ash Cove\n\nOld",
            "displaced": false,
            "words": "Edited"
        });
        let earlier = FileDraft::recover(
            &path,
            file.clone(),
            Some(id),
            serde_json::from_value(saved).unwrap(),
        )
        .unwrap();
        assert_eq!(
            earlier.text(),
            "# Ash Cove\n\nEdited",
            "a draft without a saved boundary still keeps its original header"
        );
        for mark in ["", "\u{feff}"] {
            let prose = "---\nLocation: Coast\n---\nPlan\n";
            let joined = file.join(mark, prose);
            assert_eq!(
                (joined.starts_with(mark), file.split(&joined).unwrap().1),
                (true, prose),
                "plain World notes keep fenced prose with or without a byte order mark"
            );
        }

        // Another kind of note at the same path must never get the draft.
        restored.edited(campaign.id, id, Place::World, "Later.");
        let session = format!("---\n\"session_id\": {}\n---\nSession.", Uuid::new_v4());
        fs::write(&path, &session).unwrap();
        restored.save_pending();
        assert!(restored.overwrite(&campaign, id).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), session);
        assert_eq!(restored.words(campaign.id, id).as_deref(), Some("Later."));
    }

    /// A world entry's head as a DM's or a sync tool's file can end: the front matter, maybe a
    /// title line, blank lines or none, a last line break or none. The flag: it has a title.
    fn head() -> impl Strategy<Value = (String, Uuid, bool)> {
        (
            any::<bool>(),
            0..3_usize,
            any::<bool>(),
            any::<bool>(),
        )
            .prop_map(|(title, blanks, last_break, crlf)| {
                let id = Uuid::new_v4();
                let mut head = format!(
                    "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: Ash Cove\n---"
                );
                if title {
                    head.push_str(&"\n".repeat(blanks + 1));
                    head.push_str("# Ash Cove");
                }
                if last_break {
                    head.push('\n');
                }
                if crlf {
                    head = head.replace('\n', "\r\n");
                }
                (head, id, title)
            })
    }

    /// Words as the DM can type them, with `\n` endings: they may start with blank lines, with a
    /// heading that is the note's name (in any case) or another one, with `---` or a bare `#`.
    fn text() -> impl Strategy<Value = String> {
        (
            prop::sample::select(vec![
                "",
                "\n",
                "\n\n",
                "# Ash Cove\n",
                "# ash cove\n",
                "\n# Ash Cove\n",
                "# Other Name\n",
                "## Ash Cove\n",
                "---\n",
                "#\n",
                "# \n",
            ]),
            "([A-Za-z][A-Za-z .]{0,12}(\n[A-Za-z .-]{0,12}){0,3}\n?)?",
        )
            .prop_map(|(start, words)| format!("{start}{words}"))
    }

    /// What `split` gives back of typed `words` (Y3 ruling: the bytes alone cannot tell a typed
    /// title from one that was there): blank lines at the start are the head's, and so is a
    /// first line that is the note's name when the head has no title line yet.
    fn read_back(words: &str, titled: bool) -> &str {
        let rest = words.trim_start_matches('\n');
        let end = rest.find('\n').map_or(rest.len(), |at| at + 1);
        let name = rest[..end]
            .trim_end()
            .strip_prefix("# ")
            .is_some_and(|title| title.trim().eq_ignore_ascii_case("Ash Cove"));
        if !titled && name {
            rest[end..].trim_start_matches('\n')
        } else {
            rest
        }
    }

    proptest! {
        /// X2: the file kind's one `join` keeps the head's bytes as a whole prefix and the words'
        /// as a whole suffix, `split` of the result gives the words back by the title rule
        /// (`read_back`), and the result still parses as the same entry.
        #[test]
        fn join_keeps_the_head_and_split_gives_the_words_back((head, id, titled) in head(), words in text()) {
            let file = WorldFile { root: Default::default(), name: "Ash Cove".into() };
            let joined = file.join(&head, &words);
            prop_assert!(joined.starts_with(&head), "the head’s bytes: {joined:?}");
            prop_assert!(joined.ends_with(&words), "the words’ bytes: {joined:?}");
            let (_, back) = file.split(&joined).expect("a world entry’s head");
            prop_assert_eq!(back.replace("\r\n", "\n"), read_back(&words, titled), "the words: {:?}", joined);
            let entry = splat::content::Entry::parse("NPCs/Ash Cove.md", &joined)
                .map_err(|error| TestCaseError::fail(format!("{error}: {joined:?}")))?;
            prop_assert_eq!(entry.id, id);
        }
    }
}
