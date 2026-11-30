//! A world entry's text while the DM writes it where it is read: one draft per note, shared by
//! World's reader and Lookup's, and the one path every World write to a note's file takes.
//!
//! - **One owner of the words.** `Texts` holds at most one draft (`Text`) per campaign and note.
//!   Both readers hand the same `Texts` around (`Reader::use_texts_of`), so the note open in
//!   World and in Lookup is one draft with two editors.
//! - **One writer of one file.** `Texts::write` is the only way a World act (a value change, a
//!   Log line, a tick, a rename, the edit form's Save, an Undo) changes a note's file. When the
//!   note's draft holds unsaved words, the act changes the draft's words (`NoteBody::act`, which
//!   ends the text history) together with them, and both reach the file in one write: Splat
//!   never makes its own disk conflict, and the act's Undo keeps the DM's words. A draft with
//!   nothing to lose leaves the file to the plain path (read, patch, write while it holds what
//!   was read) and then takes the file's new words.
//! - **Line endings.** The words hold `\n` endings (`NoteBody`), and a file whose text Splat
//!   saves has `\n` endings throughout (`FileDraft::write`). The byte guard compares the raw
//!   bytes, and a note the DM only reads, or changes only by a value, keeps its bytes.
//! - **Saved work stays saved.** Typed words are saved `SAVE_AFTER` after the DM stops
//!   (`Texts::poll`), at Ctrl+S and on the way to anything that can lose them. The file is
//!   replaced only while it holds the bytes Splat read (`FileDraft::save`); other bytes make a
//!   conflict, and the DM chooses (`overwrite`, `reload` with its Undo).
//! - **The index follows at the end.** An autosave does not reload the content index. The
//!   notes saved since the last reload wait until the DM leaves them (`Texts::poll`).
use super::Change;
use crate::lookup::Item;
use crate::note_draft::{DraftState, FileDraft, NoteFile, Refusal, Refused, WriteUndo};
use crate::persistence::Campaign;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

/// How often a shown draft looks at its file for an edit made elsewhere.
const CHECK_DISK_EVERY: Duration = Duration::from_secs(1);

/// What a write refused for, in the DM's words.
pub const CHOOSE_FIRST: &str =
    "The note changed on disk. Choose between your text and the file first.";

/// The blocks of a world entry's text that Splat manages (`NoteEditor::managed`): the Splat data
/// call-out and a Splat comment, each drawn as one muted line with its name.
pub fn managed_block(block: &str) -> Option<String> {
    if block.trim_start().starts_with("> [!note]- Splat data") {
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

/// A world entry's file: its properties and its title line are the head (`edit::split_text`),
/// and its `splat_id` is its identity.
#[derive(Clone, Debug)]
pub struct WorldFile {
    /// The note's name: a first `# <name>` line is the title, part of the head.
    name: String,
}

impl NoteFile for WorldFile {
    type Record = ();
    /// The title line is the one that names the note in THESE bytes' front matter
    /// (`splat_name`), never a name from the index or an older read: a rename made elsewhere
    /// splits by its own name.
    fn split<'a>(&self, text: &'a str) -> Option<(&'a str, &'a str)> {
        let name = splat::content::Entry::parse("note.md", text)
            .map_or_else(|_| self.name.clone(), |entry| entry.name);
        super::edit::split_text(text, &name)
    }

    fn note_id(&self, _: &Path, text: &str) -> Option<Uuid> {
        splat::content::note_id(text)
    }
}

/// Which reader an editor of the text is in. Each keeps its own text history: a write from the
/// other place ends it (`Text::load`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Place {
    World,
    Lookup,
}

/// Where a text stands, for its editor (one value: the editor, the conflict view or the waiting
/// notice draws from it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextState {
    /// The words are saved, or wait for the timer.
    Writing,
    /// The file changed on disk under unsaved words: the DM chooses. The draft's words and the
    /// file's, for the comparison.
    Conflict { draft: String, disk: String },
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
}

/// One note's text draft.
struct Text {
    draft: FileDraft<WorldFile>,
    campaign: Uuid,
    id: Uuid,
    /// The file, relative to the campaign's folder. It follows the index (a move in Obsidian).
    relative: String,
    /// The words `Reload and lose my draft` dropped, and the file's text then, for `Undo reload`
    /// until the next edit.
    dropped: Option<(String, Option<String>)>,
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
        let file = WorldFile {
            name: item.entry.name.clone(),
        };
        let mut draft = FileDraft::of_text(&campaign.path.join(&item.entry.path), file, text);
        // The campaign folder's read-only state refuses a save, as `write_note`'s does.
        draft.root = Some(campaign.path.clone());
        Ok(Self {
            draft,
            campaign: campaign.id,
            id: item.entry.id,
            relative: item.entry.path.clone(),
            dropped: None,
            drawn_in: 0,
            writing_in: 0,
            stale: false,
            place: Place::World,
        })
    }

    fn state(&self) -> TextState {
        match &self.draft.state {
            // The bytes the save met (`FileDraft::disk`), as Splat reads them: a `\r\n` file
            // does not show every line as different.
            DraftState::Conflict => TextState::Conflict {
                draft: self.draft.body.as_str().to_owned(),
                disk: self
                    .draft
                    .disk
                    .as_deref()
                    .map_or_else(String::new, |bytes| {
                        let text = crate::note_editor::normalise_line_endings(bytes);
                        self.draft
                            .file
                            .split(&text)
                            .map_or(text.as_ref(), |(_, words)| words)
                            .to_owned()
                    }),
            },
            DraftState::Missing => TextState::Missing,
            DraftState::Failed(words) => TextState::Failed(words.clone()),
            _ => TextState::Writing,
        }
    }

    /// A draft whose file went: when its note is at its path again (the same path or a new
    /// one), its words can be saved over the bytes it read, or meet other bytes as a conflict.
    fn recheck(&mut self) {
        if self.draft.state != DraftState::Missing {
            return;
        }
        // Only this note's bytes: another note at the path is not this note come back.
        match self.draft.read_own() {
            None => {}
            Some(bytes) if Some(&bytes) == self.draft.baseline.as_ref() => {
                self.draft.state = DraftState::Unsaved;
            }
            Some(bytes) => {
                self.draft.disk = Some(bytes);
                self.draft.state = DraftState::Conflict;
            }
        }
    }

    /// The index moved the note (a rename or a move in Obsidian keeps its identity): the draft
    /// follows its file and its name.
    fn follow_item(&mut self, campaign: &Campaign, item: &Item) {
        if self.relative != item.entry.path {
            self.relative.clone_from(&item.entry.path);
            self.draft.path = campaign.path.join(&item.entry.path);
        }
        if self.draft.file.name != item.entry.name && !self.draft.unsaved() {
            self.draft.file.name.clone_from(&item.entry.name);
        }
    }

    /// Save now, when there is something to save. A save that wrote marks the note for the
    /// index.
    fn save(&mut self) {
        if self.draft.autosaves() || matches!(self.draft.state, DraftState::Failed(_)) {
            self.draft.save();
            if self.draft.state == DraftState::Saved {
                self.stale = true;
            }
        }
    }

    /// An act's write through the draft (`Texts::write`): it checks the file, changes the head
    /// and the words with the DM's unsaved words in them, and saves both at once. On any
    /// failure nothing stays changed.
    fn act(
        &mut self,
        patch: impl FnOnce(&str) -> Result<String, String>,
    ) -> Result<Written, String> {
        self.draft
            .check_for_act(self.id)
            .map_err(|refused| match refused {
                Refused::Changed => CHOOSE_FIRST.to_owned(),
                Refused::Missing => format!("{} is gone from its folder.", self.relative),
                Refused::OtherNote => format!("{} now holds another note.", self.relative),
            })?;
        let before_head = self.draft.prefix.clone();
        let whole = self.draft.text();
        let after = patch(&whole)?;
        if after == whole {
            return Ok(Written {
                before: whole.clone(),
                after: whole,
                undo: None,
            });
        }
        // Unsaved words the act carries come back as unsaved words after its Undo.
        let typed = self
            .draft
            .unsaved()
            .then(|| self.draft.body.as_str().to_owned());
        // A rename changes the title line: the head ends where the new name says.
        let name = splat::content::Entry::parse(&self.relative, &after)
            .map_or_else(|_| self.draft.file.name.clone(), |entry| entry.name);
        let old_name = std::mem::replace(&mut self.draft.file.name, name);
        let (head, words) = self
            .draft
            .file
            .split(&after)
            .map_or((String::new(), after.clone()), |(head, words)| {
                (head.to_owned(), words.to_owned())
            });
        let (state, last_edit) = (self.draft.state.clone(), self.draft.last_edit);
        self.draft.prefix = head;
        let act = self.draft.body.act(|body| {
            let _ = body.replace(words);
        });
        self.draft.edited();
        self.draft.save();
        if self.draft.state == DraftState::Saved {
            self.dropped = None;
            let wrote = self.draft.last_write().ok_or(CHOOSE_FIRST)?;
            return Ok(Written {
                before: self.draft.file.join(&before_head, act.before()),
                after: wrote.written().to_owned(),
                undo: WriteUndo::of(wrote, typed),
            });
        }
        let failed = match &self.draft.state {
            DraftState::Failed(words) => words.clone(),
            _ => CHOOSE_FIRST.to_owned(),
        };
        // Nothing stays changed: the words, the head and the state as they were.
        self.draft.body.undo_act(&act);
        self.draft.prefix = before_head;
        self.draft.file.name = old_name;
        self.draft.state = state;
        self.draft.last_edit = last_edit;
        Err(failed)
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
        })
    }
}

#[derive(Default)]
struct Store {
    texts: Vec<Text>,
    /// The draw now going on (`Texts::begin_draw`): the facts "shown" and "has the keyboard"
    /// are of a draw, never of a pass of the frame logic.
    draw: u64,
    /// When the shown drafts last looked at their files.
    checked: Option<Instant>,
}

impl Store {
    fn find(&mut self, campaign: Uuid, id: Uuid) -> Option<&mut Text> {
        self.texts
            .iter_mut()
            .find(|text| text.campaign == campaign && text.id == id)
    }

    fn at_path(&mut self, campaign: Uuid, relative: &str) -> Option<&mut Text> {
        self.texts
            .iter_mut()
            .find(|text| text.campaign == campaign && text.relative == relative)
    }

    /// The note's draft while it holds words to save over the bytes it read (unsaved, or a
    /// save that failed): a write goes through it then, and only then. A draft with nothing to
    /// lose leaves the file to the plain path, so a note the DM only reads keeps its bytes (its
    /// `\r\n` endings too); so does a draft whose file changed or went, which keeps its words
    /// and meets the new bytes in its conflict view.
    fn writing_at(&mut self, campaign: Uuid, relative: &str) -> Option<&mut Text> {
        self.at_path(campaign, relative).filter(|text| {
            matches!(
                text.draft.state,
                DraftState::Unsaved | DraftState::Failed(_)
            )
        })
    }
}

/// The world entries' text drafts, shared by World's reader and Lookup's (see the module). A
/// handle: clones are the same store. Only the World module makes one (`new`): the app owns
/// the one store, in its readers, and hands it to every other page that writes a world note.
#[derive(Clone)]
pub struct Texts {
    store: Rc<RefCell<Store>>,
    /// Which store this is: one number per store made (`new`), for `same`.
    number: u64,
}

impl Texts {
    /// A new, empty store: the readers' own (`Held`), never a page's.
    pub(crate) fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            store: Rc::default(),
            number: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        }
    }

    /// The same store.
    pub fn same(&self, other: &Self) -> bool {
        self.number == other.number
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
                let mut text = Text::open(campaign, item)?;
                text.place = place;
                store.texts.push(text);
                store.texts.last_mut().expect("just pushed")
            }
        };
        text.follow_item(campaign, item);
        text.drawn_in = draw;
        // The index sees the note again: a draft whose file went looks at it now.
        text.recheck();
        let snapshot = text.draft.body.snapshot();
        Ok(TextView {
            words: snapshot.words.clone(),
            snapshot,
            state: text.state(),
        })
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

    /// Save the note's words now (Ctrl+S, `Edit in Obsidian`, leaving the note).
    pub fn save_now(&self, campaign: Uuid, id: Uuid) {
        if let Some(text) = self.store.borrow_mut().find(campaign, id) {
            text.save();
        }
    }

    /// Save every draft's words that wait for the timer, now (a page change, a campaign
    /// change, the app's close; a test's view of what the timer would do).
    pub fn save_pending(&self) {
        for text in &mut self.store.borrow_mut().texts {
            if text.draft.autosaves() {
                text.save();
            }
        }
    }

    /// Once a frame, before the pages draw: save the drafts the DM stopped typing in
    /// `SAVE_AFTER` ago, let a shown clean draft follow its file every `CHECK_DISK_EVERY`, and
    /// forget a draft that holds nothing and is not shown. True when the content index should
    /// read the notes saved since its last load: the DM left them (no editor of one had the
    /// keyboard in the last frame). Each look is one file per open draft, never per note.
    pub fn poll(&self, now: Instant) -> bool {
        let mut store = self.store.borrow_mut();
        let check = store
            .checked
            .is_none_or(|at| now.duration_since(at) >= CHECK_DISK_EVERY);
        if check {
            store.checked = Some(now);
        }
        let mut reload = false;
        let draw = store.draw;
        for text in &mut store.texts {
            // Facts of the last completed draw, which this pass only reads.
            let (shown, writing) = (text.drawn_in == draw, text.writing_in == draw);
            #[cfg(not(any(test, feature = "test-support")))]
            if text.draft.due_at(now) {
                text.save();
            }
            // No editor drew it in the last draw: the DM left the note (another note, another
            // page, Lookup closed, another campaign). Its words are saved now, not later.
            if !shown && text.draft.autosaves() {
                text.save();
            }
            if check {
                if shown {
                    text.draft.follow_disk();
                }
                // A draft whose file went looks for it again, at its path.
                text.recheck();
            }
            if text.stale && !writing {
                text.stale = false;
                reload = true;
            }
        }
        // A draft shown in the last draw, or with words to keep, stays.
        store.texts.retain(|text| {
            text.drawn_in == draw
                || text.writing_in == draw
                || text.draft.unsaved()
                || text.dropped.is_some()
        });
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

    /// `Overwrite with my draft`: the draft's words over the file's, the file's head kept. Its
    /// result's Undo puts the file's bytes back.
    pub fn overwrite(&self, campaign: &Campaign, id: Uuid) -> Result<Change, String> {
        let mut store = self.store.borrow_mut();
        let text = store
            .find(campaign.id, id)
            .ok_or("This text is no longer open.")?;
        // The bytes the conflict view showed: Overwrite replaces only them, and its Undo puts
        // them back.
        let before = text
            .draft
            .disk
            .clone()
            .ok_or("Look at the file’s words first.")?;
        text.draft.overwrite();
        match &text.draft.state {
            DraftState::Saved => {
                text.stale = true;
                // The Undo is what the writer did: the shown bytes it replaced, the bytes it wrote.
                let undo = text
                    .draft
                    .last_write()
                    .filter(|wrote| wrote.replaced() == Some(before.as_str()))
                    .and_then(|wrote| WriteUndo::of(wrote, None))
                    .ok_or(CHANGED_AGAIN)?;
                Ok(Change {
                    campaign: campaign.id,
                    path: text.relative.clone(),
                    undo,
                    word: super::edit::SAVED.into(),
                    kind: super::ChangeKind::Edit,
                })
            }
            DraftState::Failed(words) => Err(words.clone()),
            // The file changed again after the view was drawn: nothing was written, and the
            // view now shows the new bytes.
            _ => Err(CHANGED_AGAIN.to_owned()),
        }
    }

    /// `Reload and lose my draft`: the file's words; the draft's wait for `Undo reload` until the
    /// DM types again.
    pub fn reload(&self, campaign: Uuid, id: Uuid) -> Result<(), String> {
        let mut store = self.store.borrow_mut();
        let text = store
            .find(campaign, id)
            .ok_or("This text is no longer open.")?;
        let words = text.draft.body.as_str().to_owned();
        text.draft.reload()?;
        text.dropped = Some((words, text.draft.baseline.clone()));
        Ok(())
    }

    /// Whether `Undo reload` of the note's text is offered.
    pub fn reloaded(&self, campaign: Uuid, id: Uuid) -> bool {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .is_some_and(|text| text.dropped.is_some())
    }

    /// `Undo reload`: the dropped words come back as unsaved words. A file that changed again
    /// since meets the conflict choice.
    pub fn undo_reload(&self, campaign: Uuid, id: Uuid) {
        let mut store = self.store.borrow_mut();
        let Some(text) = store.find(campaign, id) else {
            return;
        };
        if let Some((words, baseline)) = text.dropped.take() {
            let _ = text.draft.body.loaded(|body| body.replace(words));
            text.draft.edited();
            if text.draft.baseline != baseline || !text.draft.file_unchanged() {
                text.draft.state = DraftState::Conflict;
                text.draft.disk = std::fs::read_to_string(&text.draft.path).ok();
            }
        }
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
                    text.draft.state == DraftState::Missing,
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

    /// The names of this campaign's notes whose text holds unsaved words, last written at
    /// `place` (the guards name each once, in the reader where the DM wrote it).
    pub fn unsaved_names(&self, campaign: Uuid, place: Place) -> Vec<(Uuid, String)> {
        self.store
            .borrow()
            .texts
            .iter()
            .filter(|text| text.campaign == campaign && text.place == place && text.draft.unsaved())
            .map(|text| (text.id, text.draft.file.name.clone()))
            .collect()
    }

    /// The campaigns whose notes have text drafts.
    pub fn campaigns(&self) -> Vec<Uuid> {
        self.store
            .borrow()
            .texts
            .iter()
            .map(|text| text.campaign)
            .collect()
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

    /// `Undo discard`: the draft comes back. Over a clean draft of the note (it was shown
    /// again), the discarded words come in as unsaved words; over a draft with words of its own,
    /// nothing changes and the discard comes back with the reason.
    pub fn restore(&self, discarded: Discarded) -> Result<(), (Discarded, String)> {
        let mut store = self.store.borrow_mut();
        let Discarded(text) = discarded;
        match store.find(text.campaign, text.id) {
            None => {
                store.texts.push(*text);
                Ok(())
            }
            Some(open) if !open.draft.unsaved() => {
                let words = text.draft.body.as_str().to_owned();
                let _ = open.draft.body.own_words(words, None);
                open.draft.edited();
                Ok(())
            }
            Some(_) => {
                let reason = format!(
                    "{} has unsaved words now. Save or discard them first.",
                    text.draft.file.name
                );
                Err((Discarded(text), reason))
            }
        }
    }

    /// The one World write to a note's file (see the module). `patch` gets the whole text Splat
    /// holds for the note (the file, with any unsaved words of its draft) and returns it whole,
    /// or why it refuses. With a draft, the change and the unsaved words reach the file in one
    /// write; else the file is read, patched and written only while it still holds what was
    /// read. Nothing is written when `patch` changes nothing.
    ///
    /// `note` is the note the act is for: the write is bound to it, whatever path it is at now.
    /// A file at the path that holds another note is not this note, and nothing is written.
    /// `None` only for an act that gives the file its first identity or repairs a file that
    /// cannot be read.
    #[allow(
        clippy::disallowed_methods,
        reason = "the one World write: a note with no draft of unsaved words"
    )]
    pub fn write(
        &self,
        campaign: &Campaign,
        relative: &str,
        note: Option<Uuid>,
        patch: impl FnOnce(&str) -> Result<String, String>,
    ) -> Result<Written, String> {
        let other = || format!("{relative} now holds another note. Nothing was written.");
        let mut store = self.store.borrow_mut();
        // While the note's text is in conflict, nothing else writes the note: the DM chooses
        // first, so no act is made from bytes the DM has not seen.
        if store
            .at_path(campaign.id, relative)
            .is_some_and(|text| text.draft.state == DraftState::Conflict)
        {
            return Err(CHOOSE_FIRST.to_owned());
        }
        if let Some(text) = store.writing_at(campaign.id, relative) {
            if note.is_some_and(|note| note != text.id) {
                return Err(other());
            }
            return text.act(patch);
        }
        drop(store);
        let before = super::file_fault::read_note(&campaign.path, relative)?;
        if let Some(note) = note
            && splat::content::note_id(&before) != Some(note)
        {
            return Err(other());
        }
        let after = patch(&before)?;
        let mut undo = None;
        if after != before {
            let (_, wrote) =
                crate::library::write_note_bytes(&campaign.path, relative, Some(&before), &after)?;
            undo = WriteUndo::of(&wrote, None);
            // A draft with no unsaved words takes the file's new words (`NoteBody::loaded`); one
            // in conflict shows the new bytes.
            if let Some(text) = self.store.borrow_mut().at_path(campaign.id, relative) {
                text.draft.follow_disk();
                if text.draft.state == DraftState::Conflict {
                    text.draft.disk = Some(after.clone());
                }
            }
        }
        Ok(Written {
            before,
            after,
            undo,
        })
    }

    /// The one World Undo of a write (`Change::undo`): with the note's draft through
    /// `FileDraft::undo_write`, else `WriteUndo::write_back`. Either way only while the file
    /// holds exactly the bytes the write left, and the file gets back exactly the bytes it
    /// replaced. A note whose text is in conflict, or holds unsaved words, refuses.
    #[allow(
        clippy::disallowed_methods,
        reason = "the one World Undo: a note with no draft"
    )]
    pub fn undo_write(
        &self,
        campaign: &Campaign,
        relative: &str,
        undo: &WriteUndo,
    ) -> Result<(), String> {
        let mut store = self.store.borrow_mut();
        if let Some(text) = store.at_path(campaign.id, relative) {
            if text.draft.state == DraftState::Conflict {
                return Err(CHOOSE_FIRST.to_owned());
            }
            // The Undo is an act's write: the note's typing history ends here, and nothing
            // keeps an Undo of the Undo.
            let _undone = text
                .draft
                .undo_write(undo)
                .map_err(|refused| refused.words().to_owned())?;
            text.stale = true;
            return match &text.draft.state {
                DraftState::Failed(words) => Err(words.clone()),
                _ => Ok(()),
            };
        }
        drop(store);
        let path = crate::library::note_path(&campaign.path, relative)?;
        undo.write_back(Some(&campaign.path), &path)
            .map(|_| ())
            .map_err(|refusal| match refusal {
                Refusal::ReadOnly(reason) => reason.to_owned(),
                Refusal::Changed | Refusal::Exists => {
                    crate::library::NOTE_CHANGED.as_str().to_owned()
                }
                Refusal::Unreadable(error) => {
                    super::file_fault::FileFault::read(relative, &error).message()
                }
                Refusal::Io(error) => super::file_fault::write_error(relative)(error),
            })
    }

    /// The whole text Splat holds for the note at `relative`: its draft's (the file's head and
    /// any unsaved words) or the file's.
    pub fn whole(&self, campaign: &Campaign, relative: &str) -> Result<String, String> {
        if let Some(text) = self.store.borrow_mut().writing_at(campaign.id, relative) {
            return Ok(text.draft.text());
        }
        super::file_fault::read_note(&campaign.path, relative)
    }

    /// Whether the note's draft holds no unsaved words and the file is `text`, the bytes it last
    /// read or wrote.
    pub fn holds(&self, campaign: &Campaign, relative: &str, text: &str) -> bool {
        self.store
            .borrow_mut()
            .at_path(campaign.id, relative)
            .is_some_and(|draft| {
                !draft.draft.unsaved() && draft.draft.baseline.as_deref() == Some(text)
            })
    }

    /// A file move Splat made (`FileRename`): the draft follows it.
    pub fn moved(&self, campaign: &Campaign, from: &str, to: &str) {
        if let Some(text) = self.store.borrow_mut().at_path(campaign.id, from) {
            text.relative = to.to_owned();
            text.draft.path = campaign.path.join(to);
        }
    }

    /// Save the note's words before a move Splat makes, so the move carries them.
    pub fn save_at(&self, campaign: &Campaign, relative: &str) {
        if let Some(text) = self.store.borrow_mut().at_path(campaign.id, relative) {
            text.save();
        }
    }

    /// The file's bytes the note's conflict view compares with (`FileDraft::disk`), for a check.
    #[cfg(any(test, feature = "test-support"))]
    pub fn disk(&self, campaign: Uuid, id: Uuid) -> Option<String> {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .and_then(|text| text.draft.disk.clone())
    }

    /// The draft's words of the note, for a check.
    #[cfg(any(test, feature = "test-support"))]
    pub fn words(&self, campaign: Uuid, id: Uuid) -> Option<String> {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .map(|text| text.draft.body.as_str().to_owned())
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
            let file = WorldFile { name: "Ash Cove".into() };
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
