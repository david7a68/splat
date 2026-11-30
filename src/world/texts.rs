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
//! - **Line endings.** Splat reads `\r\n` as `\n` (`line_feeds`): the head and the text are
//!   split from the read text, and a file whose text Splat saves has `\n` endings throughout.
//!   The byte guard compares the raw bytes, and a note the DM only reads keeps its bytes.
//! - **Saved work stays saved.** Typed words are saved `SAVE_AFTER` after the DM stops
//!   (`Texts::poll`), at Ctrl+S and on the way to anything that can lose them. The file is
//!   replaced only while it holds the bytes Splat read (`FileDraft::save`); other bytes make a
//!   conflict, and the DM chooses (`overwrite`, `reload` with its Undo).
//! - **The index follows at the end.** An autosave does not reload the content index. The
//!   notes saved since the last reload wait until the DM leaves them (`Texts::poll`).
use super::Change;
use crate::lookup::Item;
use crate::note_draft::{DraftState, FileDraft, NoteFile, Refused};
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

/// A world entry's file: its properties and its title line are the head (`edit::split_text`),
/// and its `splat_id` is its identity.
#[derive(Clone, Debug)]
pub struct WorldFile {
    /// The note's name: a first `# <name>` line is the title, part of the head.
    name: String,
}

/// A line ending is not a word: Splat reads `\r\n` and a lone `\r` as `\n`. A note whose text
/// Splat saves has `\n` endings throughout; one it only reads keeps its bytes.
pub fn line_feeds(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains('\r') {
        std::borrow::Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

impl NoteFile for WorldFile {
    /// The head and the text are split from the file with `\n` endings, so they agree.
    fn read<'a>(&self, bytes: &'a str) -> std::borrow::Cow<'a, str> {
        line_feeds(bytes)
    }

    fn split<'a>(&self, text: &'a str) -> Option<(&'a str, &'a str)> {
        super::edit::split_text(text, &self.name)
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

impl Place {
    fn at(self) -> usize {
        match self {
            Place::World => 0,
            Place::Lookup => 1,
        }
    }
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
    pub words: Arc<str>,
    /// The words' load for this place (`NoteEditor::load`).
    pub load: u64,
    pub state: TextState,
}

/// One note's text draft.
struct Text {
    draft: FileDraft<WorldFile>,
    campaign: Uuid,
    id: Uuid,
    /// The file, relative to the campaign's folder. It follows the index (a move in Obsidian).
    relative: String,
    /// The words, shared with the editors; made again only when the words change.
    words: Arc<str>,
    /// Each place's load (`Place`), and the body's generation they were set from.
    loads: [u64; 2],
    generation: u64,
    /// The words `Reload and lose my draft` dropped, and the file's text then, for `Undo reload`
    /// until the next edit.
    dropped: Option<(String, Option<String>)>,
    /// An editor drew it since the last poll.
    shown: bool,
    /// Its editor had the keyboard in the last frame drawn.
    writing: bool,
    /// Saved since the content index last read it.
    stale: bool,
    /// The place whose editor last wrote it (or first drew it): a notice about it shows in
    /// that reader's footer only, so one cause is said once.
    place: Place,
    /// The file's words while the draft is in conflict, read once when the conflict began.
    disk: Option<String>,
}

impl Text {
    fn open(campaign: &Campaign, item: &Item) -> Result<Self, String> {
        let text = super::file_fault::read_note(&campaign.path, &item.entry.path)?;
        let file = WorldFile {
            name: item.entry.name.clone(),
        };
        let draft = FileDraft::of_text(&campaign.path.join(&item.entry.path), file, text);
        let generation = draft.body.generation();
        Ok(Self {
            words: Arc::from(draft.body.as_str()),
            draft,
            campaign: campaign.id,
            id: item.entry.id,
            relative: item.entry.path.clone(),
            loads: [generation; 2],
            generation,
            dropped: None,
            shown: false,
            writing: false,
            stale: false,
            disk: None,
            place: Place::World,
        })
    }

    /// After any write to the words: the shared words follow, and a new generation (an act, a
    /// load) is every place's new load.
    fn changed(&mut self) {
        if self.words.as_ref() != self.draft.body.as_str() {
            self.words = Arc::from(self.draft.body.as_str());
        }
        let generation = self.draft.body.generation();
        if generation != self.generation {
            self.generation = generation;
            self.loads = [generation; 2];
        }
        self.note_conflict();
    }

    /// The file's words are read once when a conflict begins, never on each frame.
    fn note_conflict(&mut self) {
        if self.draft.state != DraftState::Conflict {
            self.disk = None;
        } else if self.disk.is_none() {
            self.disk = Some(
                std::fs::read_to_string(&self.draft.path)
                    .ok()
                    .map(|bytes| {
                        // The comparison is of what Splat reads: a `\r\n` file does not show
                        // every line as different.
                        let text = line_feeds(&bytes);
                        self.draft
                            .file
                            .split(&text)
                            .map_or(text.as_ref(), |(_, words)| words)
                            .to_owned()
                    })
                    .unwrap_or_default(),
            );
        }
    }

    fn state(&self) -> TextState {
        match &self.draft.state {
            DraftState::Conflict => TextState::Conflict {
                draft: self.draft.body.as_str().to_owned(),
                disk: self.disk.clone().unwrap_or_default(),
            },
            DraftState::Missing => TextState::Missing,
            DraftState::Failed(words) => TextState::Failed(words.clone()),
            _ => TextState::Writing,
        }
    }

    /// The index moved the note (a rename or a move in Obsidian keeps its identity): the draft
    /// follows its file and its name.
    fn follow_item(&mut self, campaign: &Campaign, item: &Item) {
        if self.relative != item.entry.path {
            self.relative.clone_from(&item.entry.path);
            self.draft.path = campaign.path.join(&item.entry.path);
            // A move kept the bytes: a missing file is found again.
            if self.draft.state == DraftState::Missing
                && std::fs::read_to_string(&self.draft.path).ok() == self.draft.baseline
            {
                self.draft.state = DraftState::Unsaved;
            }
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
            self.note_conflict();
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
        self.changed();
        let before_head = self.draft.prefix.clone();
        let whole = self.draft.text();
        let after = patch(&whole)?;
        if after == whole {
            return Ok(Written {
                before: whole.clone(),
                after: whole,
            });
        }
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
            self.changed();
            return Ok(Written {
                before: format!("{before_head}{}", act.before()),
                after: format!("{}{}", self.draft.prefix, act.after()),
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
        self.changed();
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
}

/// What a write did: the whole file before and after (equal when the act changed nothing). An
/// act's result and its Undo are built from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub before: String,
    pub after: String,
}

impl Written {
    /// The act changed the file.
    pub fn changed(&self) -> bool {
        self.before != self.after
    }
}

#[derive(Default)]
struct Store {
    texts: Vec<Text>,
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

    /// The note's draft while it holds words its file does not: a write goes through it then,
    /// and only then. A draft with nothing to lose leaves the file's bytes to the plain path,
    /// so a note the DM only reads keeps its bytes (its `\r\n` endings too).
    fn writing_at(&mut self, campaign: Uuid, relative: &str) -> Option<&mut Text> {
        self.at_path(campaign, relative)
            .filter(|text| text.draft.unsaved())
    }
}

/// The world entries' text drafts, shared by World's reader and Lookup's (see the module). A
/// handle: clones are the same store.
#[derive(Clone, Default)]
pub struct Texts(Rc<RefCell<Store>>);

impl Texts {
    /// The same store.
    pub fn same(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// The text of `item` for its editor at `place` in this frame: its draft, made from the file
    /// the first time. The draft follows a move of the note.
    pub fn view(&self, campaign: &Campaign, item: &Item, place: Place) -> Result<TextView, String> {
        let mut store = self.0.borrow_mut();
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
        text.shown = true;
        text.changed();
        Ok(TextView {
            words: text.words.clone(),
            load: text.loads[place.at()],
            state: text.state(),
        })
    }

    /// The DM's typing at `place`: the words' own write (Ctrl+Z takes it back). The other place's
    /// editor takes it as a new load, so its own history ends.
    pub fn edited(&self, campaign: Uuid, id: Uuid, place: Place, words: &str) {
        let mut store = self.0.borrow_mut();
        let Some(text) = store.find(campaign, id) else {
            return;
        };
        if text.draft.body.same_words(words) {
            return;
        }
        let _ = text.draft.body.own(|body| body.replace(words.to_owned()));
        text.draft.edited();
        text.dropped = None;
        text.place = place;
        text.changed();
        let other = 1 - place.at();
        text.loads[other] = crate::note_draft::body::fresh_generation();
    }

    /// The editor of the note had the keyboard in the frame just drawn.
    pub fn writing(&self, campaign: Uuid, id: Uuid) {
        if let Some(text) = self.0.borrow_mut().find(campaign, id) {
            text.writing = true;
        }
    }

    /// Save the note's words now (Ctrl+S, `Edit in Obsidian`, leaving the note).
    pub fn save_now(&self, campaign: Uuid, id: Uuid) {
        if let Some(text) = self.0.borrow_mut().find(campaign, id) {
            text.save();
        }
    }

    /// Save every draft's words that wait for the timer, now (a page change, a campaign
    /// change, the app's close; a test's view of what the timer would do).
    pub fn save_pending(&self) {
        for text in &mut self.0.borrow_mut().texts {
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
        let mut store = self.0.borrow_mut();
        let check = store
            .checked
            .is_none_or(|at| now.duration_since(at) >= CHECK_DISK_EVERY);
        if check {
            store.checked = Some(now);
        }
        let mut reload = false;
        for text in &mut store.texts {
            #[cfg(not(any(test, feature = "test-support")))]
            if text.draft.due_at(now) {
                text.save();
            }
            // No editor drew it in the last frame: the DM left the note (another note, another
            // page, Lookup closed, another campaign). Its words are saved now, not later.
            if !text.shown && text.draft.autosaves() {
                text.save();
            }
            if check && text.shown {
                text.draft.follow_disk();
                text.changed();
            }
            if text.stale && !text.writing {
                text.stale = false;
                reload = true;
            }
        }
        store.texts.retain(|text| {
            text.shown || text.writing || text.draft.unsaved() || text.dropped.is_some()
        });
        for text in &mut store.texts {
            text.shown = false;
            text.writing = false;
        }
        reload
    }

    /// Whether the timer has words to save soon, or a shown text looks at its file (the frame
    /// logic asks for a frame then).
    pub fn timer_busy(&self) -> bool {
        self.0
            .borrow()
            .texts
            .iter()
            .any(|text| text.draft.autosaves() || text.shown)
    }

    /// `Overwrite with my draft`: the draft's words over the file's, the file's head kept. Its
    /// result's Undo puts the file's bytes back.
    pub fn overwrite(&self, campaign: &Campaign, id: Uuid) -> Result<Change, String> {
        let mut store = self.0.borrow_mut();
        let text = store
            .find(campaign.id, id)
            .ok_or("This text is no longer open.")?;
        let before = super::file_fault::read_note(&campaign.path, &text.relative)?;
        text.draft.overwrite();
        match &text.draft.state {
            DraftState::Saved => {
                text.stale = true;
                let after = text.draft.text();
                Ok(Change {
                    campaign: campaign.id,
                    path: text.relative.clone(),
                    before,
                    after,
                    word: super::edit::SAVED.into(),
                    kind: super::ChangeKind::Edit,
                })
            }
            DraftState::Failed(words) => Err(words.clone()),
            _ => Err(CHOOSE_FIRST.to_owned()),
        }
    }

    /// `Reload and lose my draft`: the file's words; the draft's wait for `Undo reload` until the
    /// DM types again.
    pub fn reload(&self, campaign: Uuid, id: Uuid) -> Result<(), String> {
        let mut store = self.0.borrow_mut();
        let text = store
            .find(campaign, id)
            .ok_or("This text is no longer open.")?;
        let words = text.draft.body.as_str().to_owned();
        text.draft.reload()?;
        text.dropped = Some((words, text.draft.baseline.clone()));
        text.changed();
        Ok(())
    }

    /// Whether `Undo reload` of the note's text is offered.
    pub fn reloaded(&self, campaign: Uuid, id: Uuid) -> bool {
        self.0
            .borrow_mut()
            .find(campaign, id)
            .is_some_and(|text| text.dropped.is_some())
    }

    /// `Undo reload`: the dropped words come back as unsaved words. A file that changed again
    /// since meets the conflict choice.
    pub fn undo_reload(&self, campaign: Uuid, id: Uuid) {
        let mut store = self.0.borrow_mut();
        let Some(text) = store.find(campaign, id) else {
            return;
        };
        if let Some((words, baseline)) = text.dropped.take() {
            let _ = text.draft.body.loaded(|body| body.replace(words));
            text.draft.edited();
            if text.draft.baseline != baseline || !text.draft.file_unchanged() {
                text.draft.state = DraftState::Conflict;
                text.disk = None;
            }
            text.changed();
        }
    }

    /// The drafts with words the file does not hold, in this campaign: their note, file and
    /// words (the guards count them; the footer names those whose note is not editable now).
    pub fn unsaved(&self, campaign: Uuid) -> Vec<(Uuid, String, String)> {
        self.0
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
            .0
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
        self.0
            .borrow_mut()
            .find(campaign, id)
            .map(|text| text.draft.body.as_str().to_owned())
    }

    /// The names of this campaign's notes whose text holds unsaved words, last written at
    /// `place` (the guards name each once, in the reader where the DM wrote it).
    pub fn unsaved_names(&self, campaign: Uuid, place: Place) -> Vec<(Uuid, String)> {
        self.0
            .borrow()
            .texts
            .iter()
            .filter(|text| text.campaign == campaign && text.place == place && text.draft.unsaved())
            .map(|text| (text.id, text.draft.file.name.clone()))
            .collect()
    }

    /// The campaigns whose notes have text drafts.
    pub fn campaigns(&self) -> Vec<Uuid> {
        self.0
            .borrow()
            .texts
            .iter()
            .map(|text| text.campaign)
            .collect()
    }

    /// Whether any draft, in any campaign, holds words the file does not.
    pub fn any_unsaved(&self) -> bool {
        self.0
            .borrow()
            .texts
            .iter()
            .any(|text| text.draft.unsaved())
    }

    /// `Discard draft` of a text whose note is gone or cannot be read: the draft leaves the
    /// store and comes back to the caller, which keeps it for `Undo discard` (`restore`).
    pub fn discard(&self, campaign: Uuid, id: Uuid) -> Option<Discarded> {
        let mut store = self.0.borrow_mut();
        let at = store
            .texts
            .iter()
            .position(|text| text.campaign == campaign && text.id == id)?;
        Some(Discarded(Box::new(store.texts.remove(at))))
    }

    /// `Undo discard`: the draft comes back as it was, unless the note has a draft again.
    pub fn restore(&self, discarded: Discarded) {
        let mut store = self.0.borrow_mut();
        let Discarded(text) = discarded;
        if store.find(text.campaign, text.id).is_none() {
            store.texts.push(*text);
        }
    }

    /// The one World write to a note's file (see the module). `patch` gets the whole text Splat
    /// holds for the note (the file, with any unsaved words of its draft) and returns it whole,
    /// or why it refuses. With a draft, the change and the unsaved words reach the file in one
    /// write; else the file is read, patched and written only while it still holds what was
    /// read. Nothing is written when `patch` changes nothing.
    pub fn write(
        &self,
        campaign: &Campaign,
        relative: &str,
        patch: impl FnOnce(&str) -> Result<String, String>,
    ) -> Result<Written, String> {
        let mut store = self.0.borrow_mut();
        if let Some(text) = store.writing_at(campaign.id, relative) {
            return text.act(patch);
        }
        drop(store);
        let before = super::file_fault::read_note(&campaign.path, relative)?;
        let after = patch(&before)?;
        if after != before {
            crate::library::write_note(&campaign.path, relative, Some(&before), &after)?;
            // A draft with no unsaved words takes the file's new words (`NoteBody::loaded`).
            if let Some(text) = self.0.borrow_mut().at_path(campaign.id, relative) {
                text.draft.follow_disk();
                text.changed();
            }
        }
        Ok(Written { before, after })
    }

    /// The whole text Splat holds for the note at `relative`: its draft's (the file's head and
    /// any unsaved words) or the file's.
    pub fn whole(&self, campaign: &Campaign, relative: &str) -> Result<String, String> {
        if let Some(text) = self.0.borrow_mut().writing_at(campaign.id, relative) {
            return Ok(text.draft.text());
        }
        super::file_fault::read_note(&campaign.path, relative)
    }

    /// Whether the note's draft holds no unsaved words and the file is `text`, the bytes it last
    /// read or wrote.
    pub fn holds(&self, campaign: &Campaign, relative: &str, text: &str) -> bool {
        self.0
            .borrow_mut()
            .at_path(campaign.id, relative)
            .is_some_and(|draft| {
                !draft.draft.unsaved() && draft.draft.baseline.as_deref() == Some(text)
            })
    }

    /// A file move Splat made (`FileRename`): the draft follows it.
    pub fn moved(&self, campaign: &Campaign, from: &str, to: &str) {
        if let Some(text) = self.0.borrow_mut().at_path(campaign.id, from) {
            text.relative = to.to_owned();
            text.draft.path = campaign.path.join(to);
        }
    }

    /// Save the note's words before a move Splat makes, so the move carries them.
    pub fn save_at(&self, campaign: &Campaign, relative: &str) {
        if let Some(text) = self.0.borrow_mut().at_path(campaign.id, relative) {
            text.save();
        }
    }

    /// The draft's words of the note, for a check.
    #[cfg(any(test, feature = "test-support"))]
    pub fn words(&self, campaign: Uuid, id: Uuid) -> Option<String> {
        self.0
            .borrow_mut()
            .find(campaign, id)
            .map(|text| text.draft.body.as_str().to_owned())
    }

    /// A test's failing disk for the note's draft (`FileDraft::failing_write`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn fail_writes(&self, campaign: Uuid, id: Uuid, code: Option<i32>) {
        if let Some(text) = self.0.borrow_mut().find(campaign, id) {
            text.draft.failing_write = code;
        }
    }
}
