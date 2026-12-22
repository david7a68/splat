//! A world entry's text while the DM writes it where it is read: one draft per note, shared by
use super::Change;
use crate::file_act::WriteUndo;
use crate::lookup::Item;
use crate::note_draft::{DraftState, FileDraft, NoteFile, ReloadUndo};
use crate::persistence::Campaign;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

const CHECK_DISK_EVERY: Duration = Duration::from_secs(1);

const RECENT_EDITS: usize = 32;

pub const CHOOSE_FIRST: &str =
    "The note changed on disk. Choose between your text and the file first.";

const SAVE_FIRST: &str = "This note has words that are not saved. Save them first, then undo.";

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

pub const CHANGED_AGAIN: &str =
    "The file changed again. Nothing was written. Look at its words below, then choose.";

pub(super) fn file_id(relative: &str, text: &str) -> Option<Uuid> {
    splat::content::file_id(text).whole().or_else(|| {
        let front = crate::session_notes::split_note(text).map(|(front, _)| front);
        (super::role_of(relative, front, None) == Some(super::Role::World))
            .then(|| super::note_id(relative))
    })
}

#[derive(Clone, Debug)]
pub struct WorldFile {
    root: std::path::PathBuf,
    name: String,
}

impl NoteFile for WorldFile {
    fn split<'a>(&self, text: &'a str) -> Option<(&'a str, &'a str)> {
        super::edit::split_text(text, &self.name)
    }

    fn note_id(&self, path: &Path, text: &str) -> Option<Uuid> {
        file_id(&super::indexed_path(&self.root, path), text)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Place {
    World,
    Lookup,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextState {
    Writing,
    Conflict { disk: Arc<str>, seen_at: u64 },
    Missing,
    Failed(String),
}

#[derive(Clone, Debug)]
pub struct TextView {
    pub snapshot: crate::note_editor::history::Snapshot,
    pub words: Arc<str>,
    pub state: TextState,
    pub read_only: Option<&'static str>,
    pub saved: bool,
}

struct Text {
    draft: FileDraft<WorldFile>,
    read_only: Option<crate::library::ReadOnly>,
    #[cfg(any(test, feature = "test-support"))]
    save_attempts: usize,
    campaign: Uuid,
    id: Uuid,
    relative: String,
    dropped: Option<ReloadUndo>,
    drawn_in: u64,
    writing_in: u64,
    stale: bool,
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
        }
    }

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

    fn recheck(&mut self) {
        if self.draft.waits_for_file() {
            self.draft.meet_file();
        }
    }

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

    fn save(&mut self) -> bool {
        if self.draft.can_save() {
            #[cfg(any(test, feature = "test-support"))]
            {
                self.save_attempts += 1;
            }
            if self.draft.save().is_some() {
                self.read_only = None;
                self.stale = true;
                return true;
            }
        }
        false
    }
}

pub struct Discarded(Box<Text>);

impl Discarded {
    pub fn name(&self) -> &str {
        &self.0.draft.file.name
    }

    pub fn campaign(&self) -> Uuid {
        self.0.campaign
    }

    pub fn id(&self) -> Uuid {
        self.0.id
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub before: String,
    pub after: String,
    pub undo: Option<WriteUndo>,
}

impl Written {
    pub fn changed(&self) -> bool {
        self.before != self.after
    }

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
struct Store {
    draft_editor: splat_content::recovery::Editor,
    checkpoint: splat_content::recovery::Checkpoint<Vec<TextStamp>>,
    texts: Vec<Text>,
    recent: std::collections::VecDeque<Text>,
    names: std::collections::HashMap<(Uuid, Uuid), String>,
    answer_sources: std::collections::HashMap<(Uuid, Uuid), usize>,
    draw: u64,
    checked: Option<Instant>,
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

    fn for_undo(&mut self, campaign: Uuid, id: Uuid, path: &Path) -> Option<&mut Text> {
        self.find(campaign, id)
            .filter(|text| text.draft.path == path)
    }
}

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
        match &text.draft.state {
            DraftState::Conflict { .. } => {
                Some("Splat kept your draft because the file changed outside Splat.".into())
            }
            DraftState::Missing { .. } => {
                Some("Splat kept your draft because it could not find the note.".into())
            }
            _ if text.draft.unsaved() => text
                .draft
                .problem()
                .map(|reason| format!("Splat could not save before opening Obsidian.\n{reason}")),
            _ => None,
        }
    }
}

pub struct WorldNotes {
    texts: Texts,
    renames: super::rename_file::Renames,
    pending: super::Pending,
}

impl Default for WorldNotes {
    fn default() -> Self {
        Self {
            texts: Texts::for_window(),
            renames: Default::default(),
            pending: Default::default(),
        }
    }
}

impl WorldNotes {
    pub fn texts(&self) -> &Texts {
        &self.texts
    }

    pub fn reader(&self) -> super::Reader {
        super::Reader::new(
            self.texts.clone(),
            self.renames.clone(),
            self.pending.clone(),
        )
    }
}

#[derive(Clone)]
pub struct Texts {
    store: Rc<RefCell<Store>>,
}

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
    pub fn recover(&self, drafts: &mut splat_content::recovery::Drafts, campaign: &Campaign) {
        use std::collections::BTreeMap;
        let mut store = self.store.borrow_mut();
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
                let draft = FileDraft::recover(&path, file, Some(id), item.backup);
                let text = Text::with_draft(campaign, id, item.relative, item.place, draft);
                store.texts.push(text);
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
        text.recheck();
        Ok(text.view())
    }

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

    pub fn step(&self, campaign: Uuid, id: Uuid, place: Place, back: bool) -> bool {
        let mut store = self.store.borrow_mut();
        let Some(text) = store.find(campaign, id) else {
            return false;
        };
        if !text.draft.body.step(back) {
            return false;
        }
        text.draft.edited();
        text.dropped = None;
        text.place = place;
        true
    }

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

    pub fn word_count(&self, campaign: Uuid, id: Uuid) -> Option<usize> {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .map(|text| text.draft.body.word_count())
    }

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

    pub fn writing(&self, campaign: Uuid, id: Uuid) {
        let mut store = self.store.borrow_mut();
        let draw = store.draw;
        if let Some(text) = store.find(campaign, id) {
            text.writing_in = draw;
        }
    }

    pub fn begin_draw(&self) {
        self.store.borrow_mut().draw += 1;
    }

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
        text.draft.unsaved().then_some(ExternalEdit {
            campaign: text.campaign,
            id: text.id,
        })
    }

    pub fn save_now(&self, campaign: Uuid, id: Uuid) {
        let mut store = self.store.borrow_mut();
        if let Some(text) = store.find(campaign, id)
            && text.save()
        {
            store.writes += 1;
        }
    }

    pub fn save_pending(&self) {
        self.save_each(|text| text.draft.autosaves() && text.save());
    }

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

    pub fn writes(&self) -> u64 {
        self.store.borrow().writes
    }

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
            let (shown, writing) = (text.drawn_in == draw, text.writing_in == draw);
            #[cfg(not(any(test, feature = "test-support")))]
            if text.draft.due_at(now) && text.save() {
                wrote += 1;
            }
            if !shown && text.draft.autosaves() && text.save() {
                wrote += 1;
            }
            if check {
                if shown {
                    text.check_access();
                    text.draft.follow_disk();
                }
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

    pub fn timer_busy(&self) -> bool {
        self.store
            .borrow()
            .texts
            .iter()
            .any(|text| text.draft.autosaves() || text.drawn_in == self.store.borrow().draw)
    }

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

    pub fn overwrite(&self, campaign: &Campaign, id: Uuid) -> Result<Change, String> {
        let mut store = self.store.borrow_mut();
        let text = store
            .find(campaign.id, id)
            .ok_or("This text is no longer open.")?;
        if !text.draft.state.is_conflict() {
            return Err("Look at the file’s words first.".into());
        }
        let Some(undo) = text.draft.overwrite() else {
            return Err(text.draft.problem().unwrap_or(CHANGED_AGAIN.into()));
        };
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

    pub fn reload(&self, campaign: Uuid, id: Uuid) -> Result<(), String> {
        let mut store = self.store.borrow_mut();
        let text = store
            .find(campaign, id)
            .ok_or("This text is no longer open.")?;
        text.dropped = Some(text.draft.reload_keeping_undo()?);
        Ok(())
    }

    pub fn reloaded(&self, campaign: Uuid, id: Uuid) -> bool {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .is_some_and(|text| text.dropped.is_some())
    }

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
        self.store.borrow().names.contains_key(&(campaign, note))
    }

    pub(super) fn rename_draft(&self, campaign: Uuid, note: Uuid) -> Option<String> {
        self.store.borrow().names.get(&(campaign, note)).cloned()
    }

    pub(super) fn set_rename(&self, campaign: Uuid, note: Uuid, words: Option<String>) {
        let mut store = self.store.borrow_mut();
        if let Some(words) = words {
            store.names.insert((campaign, note), words);
        } else {
            store.names.remove(&(campaign, note));
        }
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

    pub(super) fn protects_note(&self, campaign: Uuid, id: Uuid, path: &str) -> bool {
        self.store.borrow().texts.iter().any(|text| {
            text.campaign == campaign
                && (text.id == id || text.relative == path)
                && text.draft.unsaved()
        })
    }

    pub(super) fn protects(&self, target: &super::creation::Target, campaign: Uuid) -> bool {
        self.protects_note(campaign, target.id, &target.path)
            || self.store.borrow().texts.iter().any(|text| {
                text.campaign == campaign
                    && text.draft.unsaved()
                    && target.linked(&text.relative, text.draft.body.as_str())
            })
    }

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

    pub fn words_of(&self, campaign: Uuid, id: Uuid) -> Option<String> {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .map(|text| text.draft.body.as_str().to_owned())
    }

    pub(super) fn any_edit_in(
        &self,
        place: Place,
        mut found: impl FnMut(Uuid, &str) -> bool,
    ) -> bool {
        self.store.borrow().texts.iter().any(|text| {
            text.place == place && text.draft.unsaved() && found(text.id, &text.draft.file.name)
        })
    }

    pub fn unsaved_at(&self, id: Uuid, place: Place) -> bool {
        self.store
            .borrow()
            .texts
            .iter()
            .any(|text| text.id == id && text.place == place && text.draft.unsaved())
    }

    pub fn any_unsaved(&self) -> bool {
        self.store
            .borrow()
            .texts
            .iter()
            .any(|text| text.draft.unsaved())
    }

    pub fn discard(&self, campaign: Uuid, id: Uuid) -> Option<Discarded> {
        let mut store = self.store.borrow_mut();
        let at = store
            .texts
            .iter()
            .position(|text| text.campaign == campaign && text.id == id)?;
        Some(Discarded(Box::new(store.texts.remove(at))))
    }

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
        text.draft.meet_file();
        store.texts.push(*text);
        Ok(())
    }

    pub(super) fn file_written(&self, path: &Path) {
        self.store
            .borrow_mut()
            .recent
            .retain(|text| text.draft.path != path);
    }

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
            self.file_written(&campaign.path.join(relative));
            undo = WriteUndo::of(&wrote);
            self.store.borrow_mut().writes += 1;
        }
        Ok(Written {
            before,
            after,
            undo,
        })
    }

    pub fn undo_write(
        &self,
        campaign: &Campaign,
        relative: &str,
        undo: &WriteUndo,
    ) -> Result<(), String> {
        let mut store = self.store.borrow_mut();
        let path = campaign.path.join(relative);
        let owners = [undo.written(), undo.replaced()].map(|text| file_id(relative, text));
        for id in owners.into_iter().flatten() {
            if let Some(text) = store.for_undo(campaign.id, id, &path) {
                if text.draft.state.is_conflict() {
                    return Err(CHOOSE_FIRST.to_owned());
                } else if text.draft.unsaved() {
                    return Err(SAVE_FIRST.to_owned());
                }
            }
        }
        crate::file_act::restore_entry(undo, &campaign.path, relative)?;
        store.writes += 1;
        if let Some(id) = owners[1]
            && let Some(text) = store.for_undo(campaign.id, id, &path)
        {
            text.draft.follow_disk();
            text.stale = true;
        } else {
            drop(store);
            self.file_written(&path);
        }
        Ok(())
    }

    pub fn whole(&self, campaign: &Campaign, relative: &str, note: Uuid) -> Result<String, String> {
        self.save_first(campaign, note)?;
        super::file_fault::read_note(&campaign.path, relative)
    }

    fn save_first(&self, campaign: &Campaign, note: Uuid) -> Result<(), String> {
        let mut store = self.store.borrow_mut();
        let Some(text) = store.find(campaign.id, note) else {
            return Ok(());
        };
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
            DraftState::Failed(_) => Err(text.draft.problem().unwrap_or_default()),
            DraftState::Conflict { .. } => Err(CHOOSE_FIRST.to_owned()),
            _ => Ok(()),
        }
    }

    pub fn holds(&self, campaign: &Campaign, note: Uuid, text: &str) -> bool {
        self.store
            .borrow_mut()
            .find(campaign.id, note)
            .is_some_and(|draft| !draft.draft.unsaved() && draft.draft.file_text() == Some(text))
    }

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

    #[cfg(any(test, feature = "test-support"))]
    pub fn check_next_poll(&self) {
        self.store.borrow_mut().checked = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn disk(&self, campaign: Uuid, id: Uuid) -> Option<String> {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .and_then(|text| text.draft.disk().map(str::to_owned))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn words(&self, campaign: Uuid, id: Uuid) -> Option<String> {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .map(|text| text.draft.body.as_str().to_owned())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn save_attempts(&self, campaign: Uuid, id: Uuid) -> usize {
        self.store
            .borrow_mut()
            .find(campaign, id)
            .unwrap()
            .save_attempts
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fail_writes(&self, _campaign: Uuid, _id: Uuid, code: Option<i32>) {
        crate::note_draft::FAILING_WRITES.set(code);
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
        fs::write(&path, format!("{}Leaving.", head.replace("coast", "town"))).unwrap();
        let view = observing.view(&campaign, item, Place::World).unwrap();
        assert_eq!(&*view.words, "Leaving.");
        assert!(!observing.step(campaign.id, id, Place::World, true));
        fs::write(&path, &outside).unwrap();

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

        let pending = Texts::new();
        pending.begin_draw();
        pending.view(&campaign, item, Place::World).unwrap();
        pending.edited(campaign.id, id, Place::World, "Published.");
        pending.save_pending();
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
                (2, changed),
                format!("{head}Unwritten."),
                None
            ),
            "only published words reach the index and only a successful retry clears the error"
        );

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
        for mark in ["", "\u{feff}"] {
            let prose = "---\nLocation: Coast\n---\nPlan\n";
            let joined = file.join(mark, prose);
            assert_eq!(
                (joined.starts_with(mark), file.split(&joined).unwrap().1),
                (true, prose),
                "plain World notes keep fenced prose with or without a byte order mark"
            );
        }

        restored.edited(campaign.id, id, Place::World, "Later.");
        let session = format!("---\n\"session_id\": {}\n---\nSession.", Uuid::new_v4());
        fs::write(&path, &session).unwrap();
        restored.save_pending();
        assert!(restored.overwrite(&campaign, id).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), session);
        assert_eq!(restored.words(campaign.id, id).as_deref(), Some("Later."));
    }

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
