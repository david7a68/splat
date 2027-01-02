//! A world note's text while the DM writes it where it is read: one draft per note, shared by
//! every place that shows the note.
use super::Change;
use crate::file_act::WriteUndo;
use crate::library::ReadOnly;
use crate::lookup::{Changed, ContentIndex, Item, NoteFile as IndexedFile};
use crate::note_draft::{DraftState, FileDraft, NoteFile, ReloadUndo};
use crate::note_editor::history::{Applied, BodyRevision, Edit, InsertedLink, Snapshot};
use crate::persistence::Campaign;
use splat::content::{campaign_note_written, check_campaign_note};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

const CHECK_DISK_EVERY: Duration = Duration::from_secs(1);
const RECENT_EDITS: usize = 32;
pub const CHOOSE_FIRST: &str =
    "The note changed on disk. Choose between your text and the file first.";
const SAVE_FIRST: &str = "This note has words that are not saved. Save them first, then undo.";
pub use crate::note_draft::CHANGED_AGAIN;
const NOT_OPEN: &str = "This text is no longer open.";

pub fn managed_block(block: &str) -> Option<String> {
    use crate::note_editor::callout;
    let block = block.trim_start();
    if let Some(found) = callout::callout(block)
        && found.fold == callout::Fold::Folded
        && block[found.kind.clone()].eq_ignore_ascii_case("note")
        && found.title_words(block).starts_with("Splat data")
    {
        return Some("Splat data".to_owned());
    }
    let tag = block.strip_prefix("<!-- splat:")?;
    let named = |letter: char| letter.is_alphanumeric() || letter == '_' || letter == '-';
    let tag = &tag[..tag.find(|letter| !named(letter)).unwrap_or(tag.len())];
    Some(if tag.is_empty() {
        "Splat data".to_owned()
    } else {
        format!("Splat {}", tag.replace(['_', '-'], " "))
    })
}

pub(super) fn file_id(relative: &str, text: &str) -> Option<Uuid> {
    splat::content::file_id(text).whole().or_else(|| {
        let front = crate::session_notes::split_note(text).map(|(front, _)| front);
        (super::role_of(relative, front, None) == Some(super::Role::World))
            .then(|| super::note_id(relative))
    })
}

pub(super) fn check_owner(relative: &str, text: &str, note: Uuid) -> Result<(), String> {
    if file_id(relative, text) != Some(note) {
        return Err(format!(
            "{relative} now holds another note. Nothing was written."
        ));
    }
    Ok(())
}

/// A plain note keeps its properties through a change to its body.
fn plain_body_change(before: &str, after: &str) -> bool {
    use super::properties::Properties;

    let [old, new] = [before, after].map(|text| {
        let front = crate::session_notes::split_note(text).map_or("", |(front, _)| front);
        splat_content::normalise_line_endings(front)
    });
    if old != new {
        return false;
    }
    // Plain notes also accept an empty properties block. An unclosed
    // block has no matching fences and must still fail validation.
    let no_id = |text| splat::content::file_id(text) == splat::content::FileId::NoId;
    (no_id(before) && no_id(after))
        || (!old.is_empty() && Properties::read(Some(&old)) == Properties::None)
}

#[derive(Clone, Debug)]
pub struct WorldFile {
    root: PathBuf,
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
    pub snapshot: Snapshot,
    pub words: Arc<str>,
    pub state: TextState,
    pub read_only: Option<ReadOnly>,
    pub saved: bool,
    /// The text saves itself in a moment.
    pub edited: bool,
}

/// Unsaved words outside the shared texts: the note that they belong to, and its file.
pub struct DraftUse {
    pub note: Option<Uuid>,
    pub path: String,
    pub words: String,
    pub part: DraftPart,
}

#[derive(Clone)]
pub enum DraftPart {
    Words,
    /// A proposed link needs a note's identity, without edits to the file.
    Identity,
    Field(super::InlineField),
    Log(Place),
    Scene {
        id: Uuid,
        label: String,
    },
    /// The label of an arrow. It is no link, also when it is the name of a note.
    Label(String),
}

/// The file an act must leave alone. Each reader has its own unfinished Log line.
pub(super) struct Unsaved {
    pub path: String,
    pub part: DraftPart,
}

/// What an act takes away or renames, asked of each unsaved text.
pub(super) trait Named {
    fn in_draft(&self, draft: &DraftUse) -> bool;
    fn in_text(&self, id: Uuid, path: &str, words: &str) -> bool;
}

impl DraftUse {
    /// Clearing a file or field is an edit.
    fn edits_file(&self) -> bool {
        !matches!(self.part, DraftPart::Identity)
    }

    pub fn of(index: Option<&ContentIndex>, note: Option<Uuid>, words: &str) -> Self {
        let path = index.and_then(|index| Some(&index.items[index.position(note?)?].entry.path));
        let part = match (note, words) {
            (Some(_), "") => DraftPart::Identity,
            _ => DraftPart::Words,
        };
        Self {
            note,
            part,
            ..Self::in_file(path.cloned().unwrap_or_default(), words.to_owned())
        }
    }

    pub fn in_file(path: String, words: String) -> Self {
        Self {
            note: None,
            path,
            words,
            part: DraftPart::Words,
        }
    }
}

struct Text {
    draft: FileDraft<WorldFile>,
    read_only: Option<ReadOnly>,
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
    fn open(
        campaign: &Campaign,
        item: &Item,
        place: Place,
        created: Option<&super::MadeNote>,
    ) -> Result<Self, String> {
        let entry = &item.entry;
        let path = campaign.path.join(&entry.path);
        let text = if let Some(made) = created
            && made.id == entry.id
            && made.relative == entry.path
            && made.act.files()[0].path == path
        {
            made.text().to_owned()
        } else {
            super::file_fault::read_campaign_note(campaign, &entry.path)?
        };
        let file = WorldFile {
            root: campaign.path.clone(),
            name: entry.name.clone(),
        };
        let mut draft = FileDraft::of_text(&path, file, Some(entry.id), text)?;
        draft.campaign = Some(campaign.files());
        Ok(Self::with_draft(
            campaign,
            entry.id,
            entry.path.clone(),
            place,
            draft,
        ))
    }

    fn with_draft(
        campaign: &Campaign,
        id: Uuid,
        relative: String,
        place: Place,
        draft: FileDraft<WorldFile>,
    ) -> Self {
        Self {
            read_only: ReadOnly::of(&campaign.path, &draft.path),
            draft,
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
            state: match &self.draft.state {
                DraftState::Conflict { words, seen_at, .. } => TextState::Conflict {
                    disk: words.clone(),
                    seen_at: *seen_at,
                },
                DraftState::Missing { .. } => TextState::Missing,
                _ => match self.draft.problem() {
                    Some(why) => TextState::Failed(why),
                    None => TextState::Writing,
                },
            },
            read_only: self.read_only,
            saved: self.draft.state == DraftState::Saved,
            edited: self.draft.autosaves(),
        }
    }

    fn changed(&mut self, place: Place) {
        self.draft.edited();
        self.dropped = None;
        self.place = place;
    }

    fn check_access(&mut self) {
        self.read_only = ReadOnly::of(&self.draft.file.root, &self.draft.path);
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
        let saved = self.draft.save().is_some();
        if saved {
            self.read_only = None;
            self.stale = true;
        }
        saved
    }
}

pub struct Discarded(Box<Text>);

impl Discarded {
    pub fn name(&self) -> &str {
        &self.0.draft.file.name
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
        label: String,
    ) -> Result<Change, String> {
        Ok(Change {
            campaign,
            path: path.to_owned(),
            undo: self.undo.ok_or("Nothing changed.")?,
            word,
            label,
            created: None,
        })
    }
}

#[derive(Default)]
struct Store {
    draft_editor: splat_content::recovery::Editor,
    checkpoint: splat_content::recovery::Checkpoint<Vec<TextStamp>>,
    texts: Vec<Text>,
    recent: VecDeque<Text>,
    drafts: Vec<DraftUse>,
    rosters: HashMap<Uuid, Rc<str>>,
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

    fn position(&self, campaign: Uuid, id: Uuid) -> Option<usize> {
        self.texts
            .iter()
            .position(|text| text.campaign == campaign && text.id == id)
    }

    fn find(&mut self, campaign: Uuid, id: Uuid) -> Option<&mut Text> {
        self.position(campaign, id).map(|at| &mut self.texts[at])
    }

    fn with_history(&mut self, campaign: Uuid, id: Uuid) -> Option<&mut Text> {
        self.texts
            .iter_mut()
            .chain(&mut self.recent)
            .find(|text| text.campaign == campaign && text.id == id)
    }

    fn unsaved(&self, campaign: Uuid) -> impl Iterator<Item = &Text> {
        let texts = self.texts.iter();
        texts.filter(move |text| text.campaign == campaign && text.draft.unsaved())
    }

    fn at_path(&mut self, campaign: Uuid, id: Uuid, path: &Path) -> Option<&mut Text> {
        self.find(campaign, id)
            .filter(|text| text.draft.path == path)
    }

    fn save_each(&mut self, save: impl Fn(&mut Text) -> bool) {
        let wrote = self
            .texts
            .iter_mut()
            .filter_map(|text| save(text).then_some(()));
        self.writes += wrote.count() as u64;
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
            .with(self.campaign, self.id, |text| text.draft.can_save())
            .unwrap_or_default()
    }

    pub fn words(&self, texts: &Texts, path: &Path) -> Option<String> {
        let mut store = texts.store.borrow_mut();
        let text = store.at_path(self.campaign, self.id, path)?;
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

impl Texts {
    pub fn reader(&self) -> super::Reader {
        super::Reader::new(self.clone())
    }

    pub fn link_uses(&self, campaign: Uuid) -> Vec<DraftUse> {
        let mut uses = Vec::new();
        for (&(owner, source), draft) in self.links.borrow().iter() {
            if owner == campaign {
                uses.push(DraftUse::of(None, Some(source), ""));
                if let Some(place) = draft.creation.place {
                    uses.push(DraftUse::of(None, Some(place), ""));
                }
            }
        }
        uses
    }
}

#[derive(Clone, Default)]
pub struct Texts {
    store: Rc<RefCell<Store>>,
    /// One proposed link per campaign and source note, shared by World and Lookup.
    pub(super) links: Rc<RefCell<LinkDrafts>>,
}

type LinkDrafts = BTreeMap<(Uuid, Uuid), super::LinkDraft>;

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

/// The open drafts.
impl Texts {
    pub fn recover(&self, drafts: &mut splat_content::recovery::Drafts, campaign: &Campaign) {
        let mut store = self.store.borrow_mut();
        let (claim, saved) = drafts.claim::<BTreeMap<Uuid, SavedText>>(
            &store.draft_editor,
            splat_content::recovery::Kind::WORLD_TEXT,
        );
        for (id, item) in saved.into_iter().flatten() {
            if let Some(at) = store.position(campaign.id, id) {
                if store.texts[at].draft.unsaved() {
                    continue;
                }
                store.texts.remove(at);
            }
            store.take_recent(campaign.id, id);
            let path = campaign.path.join(&item.relative);
            let file = WorldFile {
                root: campaign.path.clone(),
                name: item.name,
            };
            let draft =
                FileDraft::recover(Some(campaign.files()), &path, file, Some(id), item.backup);
            let text = Text::with_draft(campaign, id, item.relative, item.place, draft);
            store.texts.push(text);
        }
        let Store {
            texts, checkpoint, ..
        } = &mut *store;
        let dirty = texts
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
        checkpoint.capture(claim, drafts, (!key.is_empty()).then_some(key), || {
            let saved = dirty.map(|text| {
                let saved = SavedText {
                    relative: text.relative.clone(),
                    name: text.draft.file.name.clone(),
                    place: text.place,
                    backup: text.draft.backup(),
                };
                (text.id, saved)
            });
            saved.collect::<BTreeMap<_, _>>()
        });
    }

    fn with<T>(&self, campaign: Uuid, id: Uuid, act: impl FnOnce(&mut Text) -> T) -> Option<T> {
        self.store.borrow_mut().find(campaign, id).map(act)
    }

    pub fn view(&self, campaign: &Campaign, item: &Item, place: Place) -> Result<TextView, String> {
        self.view_with_creation(campaign, item, place, None)
    }

    /// After a failed read the first view of an explicitly created note can use
    /// the words just written. Every read and save still checks the campaign.
    pub fn view_with_creation(
        &self,
        campaign: &Campaign,
        item: &Item,
        place: Place,
        created: Option<&super::MadeNote>,
    ) -> Result<TextView, String> {
        let mut store = self.store.borrow_mut();
        let draw = store.draw;
        let at = match store.position(campaign.id, item.entry.id) {
            Some(at) => at,
            None => {
                let previous = store.take_recent(campaign.id, item.entry.id);
                let mut text = Text::open(campaign, item, place, created)?;
                if let Some(saved) = previous
                    && saved.draft.path == text.draft.path
                    && saved.draft.file.name == text.draft.file.name
                    && saved.draft.file_text() == text.draft.file_text()
                {
                    text.draft = saved.draft;
                }
                store.texts.push(text);
                store.texts.len() - 1
            }
        };
        let text = &mut store.texts[at];
        text.follow_item(campaign, item);
        text.drawn_in = draw;
        text.recheck();
        Ok(text.view())
    }

    /// The draft of a file that is ahead of the index.
    pub fn held_view(&self, campaign: &Campaign, file: &IndexedFile) -> Option<TextView> {
        let mut store = self.store.borrow_mut();
        let path = campaign.path.join(file.path());
        let text = store.at_path(campaign.id, file.id(), &path)?;
        let saved = text.stale && text.draft.state == DraftState::Saved;
        (saved || text.draft.unsaved()).then(|| text.view())
    }

    pub fn waiting_at(&self, campaign: Uuid, path: &str) -> Option<Snapshot> {
        let store = self.store.borrow();
        let mut held = store.unsaved(campaign).filter(|text| {
            text.relative == path || text.relative.strip_suffix(".md") == Some(path)
        });
        let text = held.next()?;
        held.next().is_none().then(|| text.draft.body.snapshot())
    }

    pub fn check_link(
        &self,
        campaign: Uuid,
        id: Uuid,
        base: BodyRevision,
    ) -> Result<(), super::UnmakeError> {
        self.with(campaign, id, |text| text.draft.check_link(base))
            .ok_or_else(super::UnmakeError::host_changed)?
    }

    pub fn edit(
        &self,
        campaign: Uuid,
        id: Uuid,
        place: Place,
        base: BodyRevision,
        edit: Edit,
    ) -> Option<Applied> {
        self.with(campaign, id, |text| {
            let applied = text.draft.body.edit(base, edit);
            text.changed(place);
            applied
        })
    }

    pub fn step(&self, campaign: Uuid, id: Uuid, place: Place, back: bool) -> bool {
        self.with(campaign, id, |text| {
            let stepped = text.draft.body.step(back);
            if stepped {
                text.changed(place);
            }
            stepped
        })
        .unwrap_or_default()
    }

    pub fn snapshot(&self, campaign: Uuid, id: Uuid) -> Option<Snapshot> {
        self.with(campaign, id, |text| text.draft.body.snapshot())
    }

    /// World can undo a creation after leaving the editor. Only the draft
    /// that saved this file can say where it put the link.
    pub fn saved_body(
        &self,
        campaign: Uuid,
        id: Uuid,
        relative: &str,
        file: &str,
    ) -> Option<Snapshot> {
        let mut store = self.store.borrow_mut();
        let text = store.with_history(campaign, id)?;
        let draft = &text.draft;
        (text.relative == relative && !draft.unsaved() && draft.file_text() == Some(file))
            .then(|| draft.body.snapshot())
    }

    pub fn end_link_redo(&self, campaign: Uuid, id: Uuid, link: &InsertedLink) {
        let mut store = self.store.borrow_mut();
        if let Some(text) = store.with_history(campaign, id) {
            text.draft.body.edit(link.base(), link.end_redo());
        }
    }

    pub fn word_count(&self, campaign: Uuid, id: Uuid) -> Option<usize> {
        self.with(campaign, id, |text| text.draft.body.word_count())
    }

    pub fn own(&self, campaign: Uuid, id: Uuid, place: Place, words: String, caret: usize) {
        self.with(campaign, id, |text| {
            let caret = Some((caret..caret, false));
            if text.draft.body.own_words(words, caret) {
                text.changed(place);
            }
        });
    }

    pub fn writing(&self, campaign: Uuid, id: Uuid) {
        let draw = self.store.borrow().draw;
        self.with(campaign, id, |text| text.writing_in = draw);
    }

    pub fn begin_draw(&self) {
        self.store.borrow_mut().draw += 1;
    }

    /// Saves the draft of a file that another program will edit; a draft that stays is returned.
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
        let (campaign, id) = (text.campaign, text.id);
        if text.save() {
            store.writes += 1;
            return None;
        }
        Some(ExternalEdit { campaign, id })
    }

    pub fn save_now(&self, campaign: Uuid, id: Uuid) {
        let mut store = self.store.borrow_mut();
        store.save_each(|text| text.campaign == campaign && text.id == id && text.save());
    }

    pub fn save_pending(&self) {
        let mut store = self.store.borrow_mut();
        store.save_each(|text| text.draft.autosaves() && text.save());
    }

    pub fn flush_for_close(&self) {
        self.store.borrow_mut().save_each(Text::save);
    }

    pub fn writes(&self) -> u64 {
        self.store.borrow().writes
    }

    /// Once a frame: the saves that are due, the files that changed, and the drafts that no
    /// place shows.
    pub fn poll(&self, now: Instant) -> Changed {
        let mut store = self.store.borrow_mut();
        let store = &mut *store;
        let check = store
            .checked
            .is_none_or(|at| now.duration_since(at) >= CHECK_DISK_EVERY);
        if check {
            store.checked = Some(now);
        }
        let draw = store.draw;
        store.save_each(|text| {
            let due = !cfg!(any(test, feature = "test-support")) && text.draft.due_at(now);
            (due || (text.drawn_in != draw && text.draft.autosaves())) && text.save()
        });
        let mut reload = Changed::Nothing;
        for text in &mut store.texts {
            if check {
                if text.drawn_in == draw {
                    text.check_access();
                    text.draft.follow_disk();
                }
                text.recheck();
            }
            if text.stale && text.writing_in != draw {
                text.stale = false;
                reload.add(Changed::note(text.campaign, &text.relative));
            }
        }
        for text in store.texts.extract_if(.., |text| {
            text.drawn_in != draw
                && text.writing_in != draw
                && !text.draft.unsaved()
                && text.dropped.is_none()
        }) {
            // Undo of a file can end typing history while earlier links still use the log.
            if text.draft.state == DraftState::Saved {
                if store.recent.len() == RECENT_EDITS {
                    store.recent.pop_front();
                }
                store.recent.push_back(text);
            }
        }
        reload
    }

    pub fn timer_busy(&self) -> bool {
        let store = self.store.borrow();
        let mut texts = store.texts.iter();
        texts.any(|text| text.draft.autosaves() || text.drawn_in == store.draw)
    }
}

/// A draft and a file that differ.
impl Texts {
    pub fn comparison(&self, campaign: Uuid, id: Uuid) -> Option<(u64, Snapshot, Arc<str>)> {
        self.with(campaign, id, |text| match &text.draft.state {
            DraftState::Conflict { seen_at, words, .. } => {
                Some((*seen_at, text.draft.body.snapshot(), words.clone()))
            }
            _ => None,
        })?
    }

    pub fn same_conflict(&self, campaign: Uuid, id: Uuid, disk: u64, draft: BodyRevision) -> bool {
        self.comparison(campaign, id)
            .is_some_and(|(seen_at, snapshot, _)| seen_at == disk && snapshot.revision == draft)
    }

    pub fn overwrite(&self, campaign: &Campaign, id: Uuid) -> Result<Change, String> {
        let mut store = self.store.borrow_mut();
        let text = store.find(campaign.id, id).ok_or(NOT_OPEN)?;
        let undo = text.draft.overwrite()?;
        text.stale = true;
        let (name, path) = (text.draft.file.name.clone(), text.relative.clone());
        store.writes += 1;
        Ok(Change {
            campaign: campaign.id,
            undo,
            word: super::edit::saved(&name, &path),
            label: format!("Undo change to {name}"),
            path,
            created: None,
        })
    }

    pub fn reload(&self, campaign: Uuid, id: Uuid) -> Result<(), String> {
        self.with(campaign, id, |text| {
            text.dropped = Some(text.draft.reload_keeping_undo()?);
            Ok(())
        })
        .ok_or(NOT_OPEN)?
    }

    pub fn undo_reload(&self, campaign: Uuid, id: Uuid) -> Result<(), String> {
        self.with(campaign, id, |text| {
            let undo = text.dropped.take()?;
            text.draft.undo_reload(undo);
            Some(())
        })
        .flatten()
        .ok_or_else(|| "The earlier draft is no longer available.".into())
    }

    pub fn discard(&self, campaign: Uuid, id: Uuid) -> Option<Discarded> {
        let mut store = self.store.borrow_mut();
        let at = store.position(campaign, id)?;
        Some(Discarded(Box::new(store.texts.remove(at))))
    }

    pub fn restore(&self, discarded: Discarded) -> Result<(), (Discarded, String)> {
        let mut store = self.store.borrow_mut();
        let Discarded(mut text) = discarded;
        store.take_recent(text.campaign, text.id);
        if let Some(at) = store.position(text.campaign, text.id) {
            if store.texts[at].draft.unsaved() {
                let name = &text.draft.file.name;
                let why = format!("{name} has unsaved words now. Save or discard them first.");
                return Err((Discarded(text), why));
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
}

/// What waits, and what a file act must leave alone.
impl Texts {
    /// Refuses an act that gives a note another id while unsaved words belong to it.
    pub(super) fn guard_identity(&self, note: Uuid) -> Result<(), String> {
        let drafts = &self.store.borrow().drafts;
        match drafts.iter().any(|draft| draft.note == Some(note)) {
            true => Err("Save or discard the unsaved words of this note first.".into()),
            false => self.guard_roster(note),
        }
    }

    /// A roster can name this ID even when no text of the draft names its file.
    pub(super) fn guard_roster(&self, note: Uuid) -> Result<(), String> {
        self.store
            .borrow()
            .rosters
            .get(&note)
            .map_or(Ok(()), |why| Err(why.to_string()))
    }

    pub fn set_rosters(&self, rosters: HashMap<Uuid, Rc<str>>) {
        self.store.borrow_mut().rosters = rosters;
    }

    /// The unsaved words of the app outside this store.
    pub fn set_drafts(&self, drafts: Vec<DraftUse>) {
        self.store.borrow_mut().drafts = drafts;
    }

    /// Whether a page has unsaved words in this file of the open campaign.
    pub fn waits(&self, campaign: Uuid, path: &str) -> bool {
        let store = self.store.borrow();
        let mut drafts = store.drafts.iter();
        let mut texts = store.unsaved(campaign);
        drafts.any(|draft| draft.edits_file() && draft.path == path)
            || texts.any(|text| text.relative == path)
    }

    /// The first file with unsaved words that an act cannot leave alone: the words name `target`, or
    /// the act writes the file. The path is empty for words that have no file yet.
    pub(super) fn unsaved_file(
        &self,
        target: Option<&dyn Named>,
        index: &ContentIndex,
        campaign: Uuid,
        writes: &HashSet<&str>,
    ) -> Option<Unsaved> {
        let store = self.store.borrow();
        let drafts = store.drafts.iter().filter_map(|draft| {
            let note = draft.note.filter(|_| draft.path.is_empty());
            let at = note.and_then(|note| index.position(note));
            let path = at.map_or(&*draft.path, |at| &index.items[at].entry.path);
            let written = draft.edits_file() && writes.contains(path);
            let target = target.filter(|_| !matches!(draft.part, DraftPart::Label(_)));
            (written || target.is_some_and(|target| target.in_draft(draft)))
                .then(|| (path, draft.part.clone()))
        });
        let texts = store.unsaved(campaign).filter(|text| {
            writes.contains(&*text.relative)
                || target.is_some_and(|target| {
                    target.in_text(text.id, &text.relative, text.draft.body.as_str())
                })
        });
        let mut paths = drafts.chain(texts.map(|text| (&*text.relative, DraftPart::Words)));
        paths.next().map(|(path, part)| Unsaved {
            path: path.to_owned(),
            part,
        })
    }

    /// The canvases with an unsaved label that is this name.
    pub(super) fn labels(&self, name: &str) -> Vec<String> {
        let store = self.store.borrow();
        let is_name = |label: &String| splat::content::links::same_name(label.trim(), name);
        let drafts = store.drafts.iter();
        let labels =
            drafts.filter(|draft| matches!(&draft.part, DraftPart::Label(label) if is_name(label)));
        labels.map(|draft| draft.path.clone()).collect()
    }

    /// The unsaved texts of a place that no reader can show, and whether each file is gone.
    pub fn waiting(
        &self,
        campaign: Uuid,
        place: Place,
        writable: impl Fn(Uuid) -> bool,
    ) -> Vec<(Uuid, String, bool)> {
        let store = self.store.borrow();
        let waiting = store.unsaved(campaign);
        let waiting = waiting.filter(|text| text.place == place && !writable(text.id));
        let mut waiting: Vec<_> = waiting
            .map(|text| {
                let gone = text.draft.state.is_missing();
                (text.id, text.draft.file.name.clone(), gone)
            })
            .collect();
        waiting.sort_by(|a, b| a.1.cmp(&b.1));
        waiting
    }

    pub fn words(&self, campaign: Uuid, id: Uuid) -> Option<String> {
        self.with(campaign, id, |text| text.draft.body.as_str().to_owned())
    }

    pub fn unsaved_at(&self, id: Uuid, place: Place) -> bool {
        let store = self.store.borrow();
        let mut texts = store.texts.iter();
        texts.any(|text| text.draft.unsaved() && text.id == id && text.place == place)
    }

    /// Unsaved words that no autosave writes in a moment.
    pub fn kept_at(&self, id: Uuid, place: Place) -> bool {
        let store = self.store.borrow();
        let mut texts = store.texts.iter();
        texts.any(|text| {
            let waits = text.draft.autosaves() && text.read_only.is_none();
            text.draft.unsaved() && !waits && text.id == id && text.place == place
        })
    }

    /// The file did not take the words: it changed, went away or cannot be written.
    pub fn stuck_at(&self, id: Uuid, place: Place) -> bool {
        let store = self.store.borrow();
        let mut texts = store.texts.iter();
        texts.any(|text| text.draft.needs_attention() && text.id == id && text.place == place)
    }

    pub fn holds(&self, campaign: &Campaign, note: Uuid, text: &str) -> bool {
        self.with(campaign.id, note, |open| {
            !open.draft.unsaved() && open.draft.file_text() == Some(text)
        })
        .unwrap_or_default()
    }
}

/// Writes of one note's file, each checked against the open draft.
impl Texts {
    pub(super) fn file_written(&self, path: &Path) {
        let recent = &mut self.store.borrow_mut().recent;
        recent.retain(|text| text.draft.path != path);
    }

    pub fn write(
        &self,
        campaign: &Campaign,
        relative: &str,
        note: Uuid,
        patch: impl FnOnce(&str) -> Result<String, String>,
    ) -> Result<Written, String> {
        let before = self.whole(campaign, relative, note)?;
        check_owner(relative, &before, note)?;
        let after = patch(&before)?;
        self.commit(campaign, relative, Some(note), before, after, None)
    }

    /// Use the link's real range for the file and the log. A diff cannot distinguish
    /// identical phrases or infer which part of the typed label survived.
    pub fn remove_link(
        &self,
        campaign: &Campaign,
        relative: &str,
        note: Uuid,
        before: String,
        link: &InsertedLink,
    ) -> Result<(), String> {
        let changed = || crate::library::NOTE_CHANGED.to_owned();
        if self.whole(campaign, relative, note)? != before {
            return Err(changed());
        }
        let body = self
            .saved_body(campaign.id, note, relative, &before)
            .ok_or_else(changed)?;
        let edit = link.removal().ok_or_else(changed)?;
        if body.revision != link.base()
            || body.words.get(edit.range.clone()) != Some(link.link.as_str())
        {
            return Err(changed());
        }
        let head = before
            .strip_suffix(body.words.as_ref())
            .ok_or_else(changed)?;
        let mut after = before.clone();
        after.replace_range(
            head.len() + edit.range.start..head.len() + edit.range.end,
            &edit.text,
        );
        check_owner(relative, &before, note)?;
        self.commit(campaign, relative, Some(note), before, after, Some(edit))?;
        Ok(())
    }

    pub(super) fn repair(
        &self,
        campaign: &Campaign,
        relative: &str,
        baseline: &str,
        draft: &str,
    ) -> Result<Written, String> {
        let before = super::file_fault::read_campaign_note(campaign, relative)?;
        if before != baseline {
            return Err(crate::library::NOTE_CHANGED.into());
        }
        self.commit(campaign, relative, None, before, draft.to_owned(), None)
    }

    fn replace(
        campaign: &Campaign,
        relative: &str,
        before: &str,
        after: &str,
        denied: impl FnOnce(ReadOnly),
    ) -> Result<WriteUndo, String> {
        let path = crate::library::note_path(&campaign.path, relative)?;
        #[allow(
            clippy::disallowed_methods,
            reason = "Texts has checked the open draft or the exact baseline for repair"
        )]
        crate::file_act::replace(Some(&campaign.path), &path, before, after)
            .inspect_err(|error| {
                if let crate::file_act::Refusal::ReadOnly(why) = error {
                    denied(*why);
                }
            })
            .map_err(|error| error.note_words(relative))
    }

    fn commit(
        &self,
        campaign: &Campaign,
        relative: &str,
        owner: Option<Uuid>,
        before: String,
        after: String,
        removal: Option<Edit>,
    ) -> Result<Written, String> {
        let mut undo = None;
        if after != before {
            // A repair or a conversion always needs a complete Splat entry.
            if owner != Some(super::note_id(relative)) || !plain_body_change(&before, &after) {
                splat::content::Entry::parse(relative, &after)?;
            }
            undo = Some(Self::replace(campaign, relative, &before, &after, |_| {})?);
            campaign_note_written(&campaign.path, campaign.id, relative);
            let mut store = self.store.borrow_mut();
            store.writes += 1;
            if let Some(id) = owner
                && let Some(text) = store.with_history(campaign.id, id)
                && text.relative == relative
            {
                let draft = &mut text.draft;
                if let Some(edit) = removal {
                    draft.body.edit(draft.body.revision(), edit);
                }
                draft.follow_write();
            } else {
                drop(store);
                self.file_written(&campaign.path.join(relative));
            }
        }
        Ok(Written {
            before,
            after,
            undo,
        })
    }

    pub(super) fn swap(
        &self,
        campaign: &Campaign,
        relative: &str,
        note: Uuid,
        undo: &WriteUndo,
        denied: impl FnOnce(ReadOnly),
    ) -> Result<WriteUndo, String> {
        self.save_first(campaign, note)?;
        self.restore_note(campaign, relative, undo, |store| {
            let now = super::file_fault::read_note(&campaign.path, relative)?;
            let changed = || format!("{relative} changed. Nothing was put back.");
            if file_id(relative, &now) != Some(note) {
                return Err(changed());
            }
            let back = crate::file_act::put_back(undo.replaced(), undo.written(), &now)
                .map_err(|why| format!("{relative} changed. {why} Nothing was put back."))?;
            if file_id(relative, &back) != Some(note) || back == now {
                return Err(changed());
            }
            if splat::content::file_id(&now).whole().is_some() {
                let restored = splat::content::Entry::parse(relative, &back)?;
                let current = splat::content::Entry::parse(relative, &now)?;
                let mut fields = store
                    .drafts
                    .iter()
                    .filter(|d| d.note == Some(note))
                    .filter_map(|d| match d.part {
                        DraftPart::Field(field) => Some(field),
                        _ => None,
                    });
                if let Some(field) = fields.find(|f| f.read(&current) != f.read(&restored)) {
                    return Err(format!(
                        "{relative} has unsaved changes to {}. Save them first.",
                        field.name()
                    ));
                }
            }
            Self::replace(campaign, relative, &now, &back, |why| {
                // The write learned this first. The next poll must not move a pressed result.
                if let Some(text) = store.at_path(campaign.id, note, &campaign.path.join(relative))
                {
                    text.read_only = Some(why);
                }
                denied(why);
            })
        })
    }

    pub fn undo_write(
        &self,
        campaign: &Campaign,
        relative: &str,
        undo: &WriteUndo,
    ) -> Result<(), String> {
        self.restore_note(campaign, relative, undo, |_| {
            crate::file_act::restore_entry(undo, &campaign.path, relative)
        })
    }

    fn restore_note<T>(
        &self,
        campaign: &Campaign,
        relative: &str,
        undo: &WriteUndo,
        write: impl FnOnce(&mut Store) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut store = self.store.borrow_mut();
        let path = campaign.path.join(relative);
        let owners = [undo.written(), undo.replaced()].map(|text| file_id(relative, text));
        for id in owners.into_iter().flatten() {
            if let Some(text) = store.at_path(campaign.id, id, &path) {
                if text.draft.state.is_conflict() {
                    return Err(CHOOSE_FIRST.to_owned());
                } else if text.draft.unsaved() {
                    return Err(SAVE_FIRST.to_owned());
                }
            }
        }
        check_campaign_note(&campaign.path, campaign.id, relative)?;
        let inverse = write(&mut store)?;
        campaign_note_written(&campaign.path, campaign.id, relative);
        store.writes += 1;
        if let Some(id) = owners[1]
            && let Some(text) = store.with_history(campaign.id, id)
            && text.draft.path == path
        {
            text.draft.follow_write();
            text.read_only = None;
            text.stale = true;
        } else {
            drop(store);
            self.file_written(&path);
        }
        Ok(inverse)
    }

    /// The note's file after its open draft is saved.
    pub fn whole(&self, campaign: &Campaign, relative: &str, note: Uuid) -> Result<String, String> {
        check_campaign_note(&campaign.path, campaign.id, relative)?;
        self.save_first(campaign, note)?;
        super::file_fault::read_note(&campaign.path, relative)
    }

    fn save_first(&self, campaign: &Campaign, note: Uuid) -> Result<(), String> {
        let mut store = self.store.borrow_mut();
        let Some(text) = store.find(campaign.id, note) else {
            return Ok(());
        };
        let saved = text.save();
        let result = match &text.draft.state {
            DraftState::Conflict { .. } => Err(CHOOSE_FIRST.to_owned()),
            DraftState::Failed(_) => Err(text.draft.problem().unwrap_or_default()),
            _ => Ok(()),
        };
        store.writes += u64::from(saved);
        result
    }

    pub fn moved(&self, campaign: &Campaign, note: Option<Uuid>, to: &str) {
        let Some(note) = note else { return };
        self.store.borrow_mut().take_recent(campaign.id, note);
        self.with(campaign.id, note, |text| {
            text.relative = to.to_owned();
            text.draft.path = campaign.path.join(to);
            text.check_access();
            if !text.draft.unsaved() {
                text.draft.follow_disk();
            }
        });
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Texts {
    pub fn check_next_poll(&self) {
        self.store.borrow_mut().checked = None;
    }

    pub fn edited(&self, campaign: Uuid, id: Uuid, place: Place, words: &str) {
        self.own(campaign, id, place, words.to_owned(), words.len());
    }

    pub fn unsaved(&self, campaign: Uuid) -> usize {
        self.store.borrow().unsaved(campaign).count()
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
        let texts = Texts::default();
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
        let restored = Texts::default();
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
        let outside = format!("{head}From disk again.");
        fs::write(&path, &outside).unwrap();
        assert!(
            restored.reload(campaign.id, id).is_err(),
            "Lookup saw the earlier file"
        );
        assert!(!restored.same_conflict(campaign.id, id, seen_at, first));
        let (_, draft, disk) = restored.comparison(campaign.id, id).unwrap();
        assert_eq!((&*draft.words, &*disk), ("My draft.", "From disk again."));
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
        let restored = Texts::default();
        restored.recover(&mut drafts, &campaign);
        let current = restored.view(&campaign, item, Place::Lookup).unwrap();
        assert!(matches!(current.state, TextState::Conflict { .. }));
        assert_eq!(&*current.words, "My draft. More.");
        assert_eq!(fs::read_to_string(&path).unwrap(), outside);
        let game = path.with_file_name("Game.md");
        fs::write(
            &game,
            crate::library::note_text("Other", "campaign", Some("other")),
        )
        .unwrap();
        let refused = restored.overwrite(&campaign, id);
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            outside,
            "the file belongs to another campaign"
        );
        assert!(refused.is_err_and(|why| why.contains(relative)));
        assert!(restored.comparison(campaign.id, id).is_some());
        // The old index still names the file when the other campaign arrives.
        let fresh = Texts::default();
        let opened = fresh.view(&campaign, item, Place::World);
        assert!(opened.is_err_and(|why| why.contains(relative)));
        assert!(
            restored
                .reload(campaign.id, id)
                .is_err_and(|why| why.contains(relative))
        );
        assert_eq!(
            restored.words(campaign.id, id).as_deref(),
            Some("My draft. More.")
        );
        fs::remove_file(game).unwrap();
        let change = restored.overwrite(&campaign, id).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("{head}My draft. More.")
        );
        change.undo(&restored, &campaign).unwrap();
        assert_eq!(
            restored.words(campaign.id, id).as_deref(),
            Some("From disk again.")
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), outside);

        let observing = Texts::default();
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
            Some("From disk again.")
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

        let saved = Texts::default();
        let single = Texts::default();
        let pair = Texts::default();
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

        let pending = Texts::default();
        pending.begin_draw();
        pending.view(&campaign, item, Place::World).unwrap();
        pending.edited(campaign.id, id, Place::World, "Published.");
        pending.save_pending();
        let event = || (pending.writes(), pending.poll(Instant::now()));
        let first = event();
        pending.edited(campaign.id, id, Place::Lookup, "Unwritten.");
        crate::note_draft::FAILING_WRITES.set(Some(28));
        let warning = pending.prepare_external_edit(&path).unwrap();
        let reason = warning.words(&pending, &path).unwrap();
        let refused = (event(), fs::read_to_string(&path).unwrap());
        crate::note_draft::FAILING_WRITES.set(None);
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
        let typed = Texts::default();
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
        let reopened = Texts::default();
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
