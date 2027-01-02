//! One reader of World notes: the note it shows, its open fields and Log lines, and each act on
//! the note. The World page, Lookup and a canvas have one each.
use super::{
    files::{Note, Rename, Target, Watch},
    *,
};
use crate::requests::Ask;
use crate::{
    design::{
        Acts, ResultOrder,
        acts::{Redo, RedoWords},
    },
    file_act::WriteUndo,
    library::{Retiring, roster_using},
    lookup::{Changed, IndexRead},
    note_draft::SaveDeadline,
    roll_table::TableAct,
};
use std::{ops::Range, time::Instant};

pub enum Nav {
    Item(usize),
    Missing(String),
    Show(Uuid),
}

/// A link action can create one file. The original link may already hold the name.
#[derive(Clone)]
pub(super) struct CreatedLink {
    note: MadeNote,
    draft: Option<LinkDraft>,
}

/// A written change of one note, with any file made for its link.
#[derive(Clone)]
pub struct Change {
    pub campaign: Uuid,
    pub path: String,
    pub undo: WriteUndo,
    pub word: String,
    pub label: String,
    pub(super) created: Option<Box<CreatedLink>>,
}

impl Change {
    pub fn undo(&self, texts: &texts::Texts, campaign: &Campaign) -> Result<(), String> {
        if campaign.id != self.campaign {
            return Err("This change belongs to another campaign. Nothing was changed.".into());
        }
        if let Some((id, back)) = self.ids()
            && id != back
        {
            texts.guard_identity(id)?;
            crate::canvas::check_retired_id(&campaign.path, id)?;
            // A link by path still reaches this file. Only a saved ID needs to stay.
            if let Some(roster) =
                roster_using(campaign, Retiring::Reidentified(&[id]), &HashSet::new())?
            {
                return Err(format!(
                    "{} stays. The saved roster in {roster} uses it. Remove its row and save first.",
                    self.path
                ));
            }
        }
        if let Some(created) = &self.created {
            made_unchanged(&campaign.path, &created.note)?;
        }
        texts.undo_write(campaign, &self.path, &self.undo)?;
        if let Some(created) = &self.created {
            created.note.act.undo()?;
            texts.file_written(&campaign.path.join(&created.note.relative));
        }
        Ok(())
    }

    /// The note's id as the change left it and as its Undo puts it back.
    fn ids(&self) -> Option<(Uuid, Uuid)> {
        let id = |text| texts::file_id(&self.path, text);
        Some((id(self.undo.written())?, id(self.undo.replaced())?))
    }
}

#[derive(Clone, Default)]
pub enum FieldState {
    /// Nothing to save, or words that came back and wait for the DM.
    #[default]
    Idle,
    /// The DM typed. The words save after a pause, or when the keyboard leaves the field.
    Waiting(SaveDeadline<Instant>),
    Failed(String),
    /// The file holds another value: its words.
    Conflict(String),
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct FieldDraft {
    #[serde(skip)]
    campaign: Uuid,
    pub note: Uuid,
    pub field: InlineField,
    start: String,
    pub words: String,
    name: String,
    #[serde(skip)]
    pub state: FieldState,
    /// The saves of this open field that each have an act, oldest first.
    #[serde(skip)]
    saved: Vec<SavedField>,
    /// Spellings accepted in this edit, including ones a typing Undo can bring back.
    #[serde(skip)]
    picked: HashSet<String>,
}

/// One save of an open field, for an Undo of its letters that goes back over the save.
#[derive(Clone)]
struct SavedField {
    acts: Vec<ResultOrder>,
    undo: WriteUndo,
    before: String,
    /// The last change of the words was an Undo or a Redo in the field.
    replayed: bool,
}

impl SavedField {
    /// The saves as one, when nothing else wrote the note between them.
    fn joined(saves: &[Self]) -> Option<Self> {
        let (first, next) = saves.split_first()?;
        next.iter().try_fold(first.clone(), |mut all, next| {
            all.undo = all.undo.join(&next.undo)?;
            all.acts.extend(&next.acts);
            Some(all)
        })
    }
}

impl FieldDraft {
    pub fn opened_with(&self) -> &str {
        self.saved.first().map_or(&self.start, |save| &save.before)
    }

    /// A timed save during this edit must not reset the filter.
    pub fn suggestion(&self, caret: usize) -> FieldSuggestion {
        let original = self.opened_with();
        self.field.suggestion(&self.words, caret, |item| {
            self.words == original
                || matches!(self.field, InlineField::Tags | InlineField::Aliases)
                    && (self.picked.contains(item)
                        || details::list_items(original)
                            .iter()
                            .any(|word| word == item))
        })
    }

    pub fn dirty(&self) -> bool {
        self.words.trim() != self.start.trim()
            && (self.field.value(&self.words)).map_or(true, |value| {
                self.field.words(Some(&value)).trim() != self.start.trim()
            })
    }

    /// Unsaved words that only the DM can send on.
    fn waits(&self) -> bool {
        self.dirty() && !matches!(self.state, FieldState::Waiting(_))
    }

    fn follow(&mut self, entry: &Entry) {
        let start = self.field.read(entry);
        // The same value keeps the words: the DM can have typed a space so far.
        if start != self.start {
            self.words.clone_from(&start);
            self.start = start;
            self.picked.clear();
            self.state = FieldState::Idle;
        }
    }

    /// An Undo or a Redo by Splat changed the file. Unsaved words stay, and their save meets no
    /// other version.
    fn follow_undo(&mut self, was: &Entry, now: &Entry) {
        if !self.dirty() {
            self.follow(now);
        } else if self.start.trim() == self.field.read(was).trim() {
            self.start = self.field.read(now);
        }
    }
}

/// The session and the day of a Log line. Without both, the line has no stamp.
#[derive(Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct LogStamp {
    session: Option<Uuid>,
    link: Option<String>,
    day: Option<u64>,
}

impl LogStamp {
    fn words(self) -> Option<String> {
        match (self.link, self.day) {
            (Some(link), Some(day)) => Some(format!("{link}, Day {day}")),
            (Some(link), None) => Some(link),
            (None, Some(day)) => Some(format!("Day {day}")),
            _ => None,
        }
    }
}

#[derive(Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum LogSource {
    #[default]
    Manual,
    Scene(SceneSession),
    Reminder(stories::Reminder),
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SceneSession {
    pub id: Uuid,
    pub link: String,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct LogDraft {
    id: Uuid,
    #[serde(skip)]
    campaign: Uuid,
    note: Uuid,
    name: String,
    words: String,
    #[serde(rename = "scene")]
    source: LogSource,
    stamp: Option<LogStamp>,
    from: Option<Uuid>,
    #[serde(skip)]
    select: bool,
    #[serde(skip)]
    focus: bool,
}

impl LogDraft {
    fn unsaved(&self) -> bool {
        !self.words.trim().is_empty()
    }

    fn owner(&self) -> (Uuid, Uuid) {
        (self.campaign, self.note)
    }

    fn reminder(&self) -> Option<&stories::Reminder> {
        match &self.source {
            LogSource::Reminder(reminder) => Some(reminder),
            _ => None,
        }
    }
}

/// What the Log line editor shows.
pub struct LogView {
    pub more: bool,
    pub reminder: Option<String>,
    /// The stamp, and what a press on it does.
    pub stamp: Option<(String, String)>,
    pub words: String,
    pub name: String,
    /// The end of the Log, which the new line comes after.
    pub last: Vec<String>,
    pub select: bool,
    pub focus: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Field(InlineField),
    Log(Uuid),
    Link,
    Text,
}

impl Part {
    pub fn key(self) -> String {
        match self {
            Self::Field(field) => field.key().to_owned(),
            Self::Log(id) => format!("log-{id}"),
            Self::Link => "link".to_owned(),
            Self::Text => "text".to_owned(),
        }
    }
}

/// Unsaved words whose note is missing or cannot be written.
pub struct Waiting {
    pub note: Uuid,
    pub part: Part,
    pub repair: Option<String>,
    pub message: String,
    pub words: String,
}

/// The draft store keeps another form aside, so none may be read in part.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    fields: Vec<FieldDraft>,
    logs: Vec<LogDraft>,
}

#[derive(Clone)]
pub struct LinkDraft {
    source: String,
    pub key: &'static str,
    pub creation: FieldCreation,
}

/// A note to make for a link field, before the DM confirms it.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldCreation {
    pub name: String,
    pub kind: WorldType,
    pub place: Option<Uuid>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PickAct {
    Match(usize),
    Clear,
    Create(FieldCreation),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueShown {
    Link(usize, String),
    PlaceChoices(String),
    Missing(String),
    NotSet,
    NotRead,
    Words(String),
    Groups(Vec<(String, Option<usize>)>),
    Relationships(Vec<Related>),
}

pub struct ValueRow {
    pub key: &'static str,
    pub label: &'static str,
    pub value: ValueShown,
    pub blocked: Option<String>,
}

type RunId = (Uuid, Uuid);

/// The form of a new relationship: the word that the DM types before the choice of a note.
pub struct Relating {
    pub note: Uuid,
    pub word: String,
    /// The form opens now and takes the keyboard.
    pub focus: bool,
}

/// The form that adds the shown note to a fight.
#[derive(Clone, Default)]
pub struct Adding {
    run: Option<RunId>,
    entry: Uuid,
    pub open_search: bool,
    pub stat_block: Option<Uuid>,
    pub save: bool,
    pub side: String,
    pub initiative: String,
}

impl Adding {
    pub fn total(&self) -> Result<Option<i64>, &'static str> {
        match self.initiative.trim() {
            "" => Ok(None),
            text => design::parse_signed(text)
                .map(Some)
                .ok_or("Initiative must be a whole number."),
        }
    }
}

pub struct Join {
    pub run: Option<RunId>,
    pub group: Arc<RunGroup>,
    pub total: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AddToFight {
    pub entry: Uuid,
    pub stat_block: Uuid,
    pub npc: bool,
}

pub struct LinkChoice {
    /// Two presses on the same link can have different return tabs.
    pub id: u64,
    pub positions: Vec<usize>,
    pub words: String,
    pub heading: Option<String>,
}

pub struct TitleFacts {
    pub title: String,
    pub kind_line: String,
    pub add_log: bool,
    pub fight: Option<StartFight>,
}

/// The next text editor that should take the caret. Only an explicit Create
/// after a failed campaign read supplies the words for its first view.
pub enum TextFocus {
    Note(Uuid),
    Created(MadeNote),
}

impl TextFocus {
    pub fn after_create(campaign: &Campaign, note: &MadeNote, read: IndexRead<'_>) -> Self {
        // Sync can replace Campaign.md while a form still shows the last good index.
        if matches!(read, IndexRead::Failed(_))
            || campaign
                .files()
                .check_note(&note.act.files()[0].path)
                .is_err()
        {
            Self::Created(note.clone())
        } else {
            Self::Note(note.id)
        }
    }

    pub fn id(&self) -> Uuid {
        match self {
            Self::Note(id) => *id,
            Self::Created(note) => note.id,
        }
    }
}

/// The value that a save result describes. Its Undo checks the file separately.
struct FieldResult {
    note: Uuid,
    key: String,
    saved: Value,
}

impl FieldResult {
    fn superseded(&self, index: &ContentIndex) -> bool {
        let Some(at) = index.position(self.note) else {
            return true;
        };
        let entry = &index.items[at].entry;
        let now = reader_field(entry, &self.key);
        // Until the index catches up, it can still hold the words we replaced.
        !holds_value(index, &self.key, now, &self.saved, &self.saved)
            && index.is_current(&entry.path)
    }
}

struct Permission {
    note: Uuid,
    file: PathBuf,
    why: crate::library::ReadOnly,
}

#[derive(Default)]
pub struct Reader {
    pub acts: Acts<Reader>,
    /// Match the file checked by the step, even when another note shows its result.
    permissions: HashMap<ResultOrder, Permission>,
    watch: Watch,
    field_results: HashMap<ResultOrder, FieldResult>,
    /// Results that another note shows too: the group of a new member, the source of a reminder.
    elsewhere: Vec<(String, Uuid)>,
    pub campaign: Option<Campaign>,
    pub index: Option<Arc<ContentIndex>>,
    pub reload: Changed,
    pub nav: Option<Nav>,
    /// The whole note that the last change of a link, or its Undo, left.
    wrote: Option<String>,
    texts: texts::Texts,
    draft_editor: splat_content::recovery::Editor,
    showing: Option<(Uuid, String)>,
    fields: Vec<FieldDraft>,
    pub focus_field: Option<InlineField>,
    /// The field that has the keyboard, in this draw and in the one before.
    typing: Option<(Uuid, InlineField)>,
    typed: Option<(Uuid, InlineField)>,
    /// All text fields stand open in one form.
    pub form: bool,
    /// Lookup shows the controls of the values, after `Edit fields`.
    editing: bool,
    logs: Vec<LogDraft>,
    links_from: Option<(Uuid, u64)>,
    pub picker: Option<&'static str>,
    /// The value whose choices start with its name, which no note has.
    pub finding_lost: Option<&'static str>,
    pub adding: Option<Adding>,
    pub relating: Option<Relating>,
    pub many: Option<LinkChoice>,
    /// A jump in a note. It can name the note that it is for.
    pub passage: Option<(Option<Uuid>, Passage)>,
    pub focus_text: Option<TextFocus>,
    pub form_focused: bool,
    pub compact: bool,
    facts: Option<((Uuid, u64), Arc<NoteFacts>)>,
    pub asks: Vec<Ask>,
    pub run_owner: Option<RunId>,
    pub beside_editor: bool,
    pub sides: Option<Vec<String>>,
    pub in_run: std::collections::BTreeMap<Uuid, (usize, Option<i64>)>,
    pub played: Option<String>,
    pub played_id: Option<Uuid>,
    /// The session that a Log line gets while none is in play: the last one that was played.
    pub last_session: Option<(Uuid, String)>,
    pub day: Option<u64>,
}

pub struct NoteFacts {
    pub warnings: Vec<String>,
    /// The note without its faults, for the parts that Splat can still read.
    pub unflagged: Option<Arc<crate::design::memo::Revised<Entry>>>,
    pub has_prose: bool,
}

fn object(campaign: Uuid, note: Uuid, part: &str) -> String {
    format!("{campaign}/{note}/{part}")
}

pub(super) const NOT_SHOWN: &str = "The note changed. Choose it again.";
const TAKEN: &str = "New unsaved words are here now. Save or discard them first.";

impl Reader {
    pub fn new(texts: texts::Texts) -> Self {
        Self {
            texts,
            ..Default::default()
        }
    }

    pub fn texts(&self) -> &texts::Texts {
        &self.texts
    }

    /// Takes the campaign and index of this frame. After a change, clean fields take the note's
    /// new values, and a result ends when its file no longer is as the act left it.
    pub fn follow_index(
        &mut self,
        campaign: Option<&Campaign>,
        index: Option<&Arc<ContentIndex>>,
        written: bool,
    ) {
        let place = campaign.map(Campaign::place);
        let index = index.filter(|index| index.campaign.as_ref().map(Campaign::place) == place);
        let generation = |index: Option<&Arc<ContentIndex>>| index.map(|index| index.generation());
        let moved = generation(self.index.as_ref()) != generation(index);
        if self.campaign.as_ref().map(Campaign::place) != place {
            self.focus_text = None;
            self.field_results.clear();
            self.permissions.clear();
            self.campaign = campaign.cloned();
            self.acts.campaign(campaign.map(|campaign| campaign.id));
        }
        if moved {
            self.index = index.cloned();
            self.many = None;
        }
        if !moved && !written {
            return;
        }
        if let Some(index) = index {
            self.retire_results(|result| result.superseded(index));
            for draft in self.fields.iter_mut().filter(|draft| !draft.dirty()) {
                // An index from before a write holds the value that the write replaced.
                if let Some(at) = index.position(draft.note)
                    && let entry = &index.items[at].entry
                    && index.is_current(&entry.path)
                {
                    draft.follow(entry);
                }
            }
        }
        for object in self.watch.ended() {
            self.acts.changed(object);
        }
    }

    /// The shown note, as the last frame drew it.
    fn shown(&self) -> Option<(Campaign, Arc<ContentIndex>, usize)> {
        let (id, path) = self.showing.as_ref()?;
        let index = self.index.clone()?;
        let at = index.at_file(*id, path)?;
        Some((self.campaign.clone()?, index, at))
    }

    pub fn showing(&self) -> Option<Uuid> {
        self.showing.as_ref().map(|(id, _)| *id)
    }

    pub fn open_item(&mut self, item: &Item) {
        let id = item.entry.id;
        let campaign = self.campaign.as_ref().map(|campaign| campaign.id);
        self.acts.open(object(campaign.unwrap_or_default(), id, ""));
        if self.showing() == Some(id) {
            self.showing = Some((id, item.entry.path.clone()));
            return;
        }
        (self.form, self.editing) = (false, false);
        self.logs.retain(|log| log.unsaved() || log.note == id);
        self.showing = Some((id, item.entry.path.clone()));
        self.focus_field = None;
        self.many = None;
        self.picker = None;
        self.relating = None;
    }

    /// A dismissed or unrelated refusal leaves the whole draft warning in place.
    pub fn explains_permission(&self, item: &Item, why: crate::library::ReadOnly) -> bool {
        let Some(campaign) = &self.campaign else {
            return false;
        };
        let note = item.entry.id;
        self.acts
            .shown(|owner| self.shows_act(owner, Some(note)))
            .any(|act| {
                let step = act
                    .refused_redo_of
                    .or_else(|| act.refused.as_ref().map(|_| act.id));
                let Some(permission) = step.and_then(|step| self.permissions.get(&step)) else {
                    return false;
                };
                permission.note == note
                    && permission.why == why
                    && permission.file == campaign.path.join(&item.entry.path)
            })
    }

    /// Whether the reader shows the result of `object` beside the note `open`.
    pub fn shows_act(&self, object: &str, open: Option<Uuid>) -> bool {
        let (Some((campaign, Some(note), part)), Some(own)) =
            (files::act_parts(object), &self.campaign)
        else {
            return false;
        };
        let lost = |index: &Arc<ContentIndex>| index.position(note).is_none();
        let mut elsewhere = self.elsewhere.iter();
        own.id == campaign
            && (open == Some(note)
                || elsewhere.any(|(other, on)| other == object && open == Some(*on))
                || (!part.is_empty() && self.index.as_ref().is_some_and(lost)))
    }

    pub fn clear(&mut self) {
        let old = std::mem::replace(self, Self::new(self.texts.clone()));
        *self = Self {
            acts: old.acts,
            permissions: old.permissions,
            watch: old.watch,
            field_results: old.field_results,
            elsewhere: old.elsewhere,
            campaign: old.campaign,
            index: old.index,
            reload: old.reload,
            draft_editor: old.draft_editor,
            fields: old.fields,
            typed: old.typed,
            logs: old.logs,
            compact: old.compact,
            ..Self::new(self.texts.clone())
        };
    }

    pub fn recover(
        &mut self,
        drafts: &mut splat_content::recovery::Drafts,
        key: &'static str,
        campaign: Uuid,
    ) {
        let (claim, saved) = drafts.claim::<Saved>(&self.draft_editor, key);
        let saved = saved.unwrap_or_default();
        for draft in saved.fields {
            if self.field_in(campaign, draft.note, draft.field).is_none() {
                self.fields.push(FieldDraft { campaign, ..draft });
            }
        }
        for log in saved.logs {
            if !self.logs.iter().any(|held| held.id == log.id) {
                self.logs.push(LogDraft { campaign, ..log });
            }
        }
        let fields = self.fields.iter();
        let fields = fields.filter(|draft| draft.campaign == campaign && draft.dirty());
        let logs = self.logs.iter();
        let logs = logs.filter(|log| log.campaign == campaign && log.unsaved());
        let work = Saved {
            fields: fields.cloned().collect(),
            logs: logs.cloned().collect(),
        };
        let unsaved = !work.fields.is_empty() || !work.logs.is_empty();
        claim.changes(drafts, unsaved, || work);
    }

    fn place(&self) -> texts::Place {
        if self.compact {
            texts::Place::Lookup
        } else {
            texts::Place::World
        }
    }

    /// The fields and Log lines of the open campaign that hold unsaved words.
    fn dirty(
        &self,
    ) -> (
        impl Iterator<Item = &FieldDraft>,
        impl Iterator<Item = &LogDraft>,
    ) {
        let campaign = self.campaign.as_ref().map(|campaign| campaign.id);
        let here = move |owner| Some(owner) == campaign;
        let fields = self.fields.iter();
        let logs = self.logs.iter();
        (
            fields.filter(move |draft| here(draft.campaign) && draft.dirty()),
            logs.filter(move |log| here(log.campaign) && log.unsaved()),
        )
    }

    /// Each of them: its note, the note's name and the words.
    fn unsaved_words(&self) -> impl Iterator<Item = (Uuid, &str, &str)> {
        let (fields, logs) = self.dirty();
        fields
            .map(|draft| (draft.note, draft.name.as_str(), draft.words.as_str()))
            .chain(logs.map(|log| (log.note, log.name.as_str(), log.words.as_str())))
    }

    pub fn waiting_log(&self, id: Uuid) -> bool {
        self.dirty().1.any(|log| log.note == id)
    }

    pub fn unsaved(&self, id: Uuid) -> bool {
        self.unsaved_in(id, self.place())
    }

    pub fn unsaved_in(&self, id: Uuid, place: texts::Place) -> bool {
        self.unsaved_words().any(|(note, ..)| note == id) || self.texts.unsaved_at(id, place)
    }

    pub fn kept_in(&self, id: Uuid, place: texts::Place) -> bool {
        self.unsaved_words().any(|(note, ..)| note == id) || self.texts.kept_at(id, place)
    }

    pub fn unsaved_edits_in(&self, place: texts::Place) -> Vec<(Uuid, String)> {
        let own = self
            .unsaved_words()
            .map(|(id, name, _)| (id, name.to_owned()));
        let mut names: Vec<_> = own.collect();
        if let Some(campaign) = &self.campaign {
            let texts = self.texts.waiting(campaign.id, place, |_| false);
            names.extend(texts.into_iter().map(|(id, name, _)| (id, name)));
        }
        names.sort_by(|a, b| a.1.cmp(&b.1));
        names.dedup();
        names
    }

    /// The drafts here that may link a note, for a check before that note goes.
    pub fn draft_uses(&self) -> Vec<texts::DraftUse> {
        let (fields, logs) = self.dirty();
        let draft = |id, words: &str| texts::DraftUse::of(self.index.as_deref(), Some(id), words);
        fields
            .map(|d| texts::DraftUse {
                part: texts::DraftPart::Field(d.field),
                ..draft(d.note, &d.words)
            })
            .chain(logs.map(|log| texts::DraftUse {
                part: texts::DraftPart::Log(self.place()),
                ..draft(log.note, &log.words)
            }))
            .chain(self.adding.iter().map(|form| draft(form.entry, "")))
            .collect()
    }

    pub fn takes_escape(&self) -> bool {
        self.picker.is_some() || self.form_focused
    }

    /// The unsaved words of notes that are gone, or that cannot be written.
    pub fn waiting(&self) -> Vec<Waiting> {
        let (Some(campaign), Some(index)) = (&self.campaign, &self.index) else {
            return Vec::new();
        };
        let gone =
            |note: &Uuid| index.position(*note).is_none() || index.world_copies(*note).is_some();
        let wait = |note, part, name: &str, words: String, message: String| {
            let copies = index.world_copies(note);
            let message = match copies {
                None => message,
                Some(copies) => {
                    let paths = copies
                        .iter()
                        .map(DuplicateCopy::path)
                        .collect::<Vec<_>>()
                        .join(", ");
                    let draft = match part {
                        Part::Log(_) => format!("Log line for “{name}”"),
                        Part::Field(field) => format!("{} for “{name}”", field.name()),
                        Part::Link => format!("Linked note for “{name}”"),
                        Part::Text => format!("Text of “{name}”"),
                    };
                    let start = crate::design::start_of(words.trim(), 60);
                    format!(
                        "These files have the same note ID: {paths}. {draft} still in draft: “{start}”"
                    )
                }
            };
            Waiting {
                note,
                part,
                repair: copies
                    .filter(|copies| copies.iter().any(|copy| copy.campaign_note()))
                    .map(|_| format!("Check copies of {name}")),
                message,
                words,
            }
        };
        let lost = |note, part, name: &str, what: String, words: &str| {
            let message = format!("“{name}” was deleted. {what}: “{}”", words.trim());
            wait(note, part, name, words.to_owned(), message)
        };
        let (fields, logs) = self.dirty();
        let fields = fields.filter(|draft| gone(&draft.note)).map(|draft| {
            let (field, name) = (draft.field, &draft.name);
            let what = format!("{} was not saved", field.name());
            lost(draft.note, Part::Field(field), name, what, &draft.words)
        });
        let logs = logs.filter_map(|log| {
            let part = Part::Log(log.id);
            if gone(&log.note) {
                let what = "The Log line was not added".to_owned();
                return Some(lost(log.note, part, &log.name, what, &log.words));
            }
            let item = &index.items[index.position(log.note)?];
            if edit::editable(item, index) {
                return None;
            }
            let path = &item.entry.path;
            let message = format!(
                "{path} now has the ID for “{}”. Copy the Log draft to a World note.",
                log.name
            );
            Some(wait(log.note, part, &log.name, log.words.clone(), message))
        });
        let mut waiting: Vec<_> = fields.chain(logs).collect();
        for (&(owner, note), draft) in self.texts.links.borrow().iter() {
            if owner == campaign.id && gone(&note) {
                let source = &draft.source;
                let name = &draft.creation.name;
                let kind = type_label(&draft.creation.kind);
                let message = format!(
                    "“{source}” is missing. The draft of “{name}” ({kind}) is waiting for it."
                );
                waiting.push(wait(note, Part::Link, source, name.clone(), message));
            }
        }
        let writable = |id: Uuid| {
            index
                .position(id)
                .is_some_and(|at| edit::editable_text(&index.items[at], index))
        };
        for (note, name, gone) in self.texts.waiting(campaign.id, self.place(), writable) {
            let message = if gone {
                format!(
                    "The note for your unsaved text of {name} is gone from its folder. It was deleted or moved out of the campaign."
                )
            } else {
                format!(
                    "Your unsaved text of {name} waits: its note changed on disk and cannot be written now. Copy the text, or repair the note."
                )
            };
            let words = self.texts.words(campaign.id, note).unwrap_or_default();
            waiting.push(wait(note, Part::Text, &name, words, message));
        }
        waiting
    }

    pub fn discard_waiting(&mut self, note: Uuid, part: Part) {
        let Some(campaign) = self.campaign.as_ref().map(|campaign| campaign.id) else {
            return;
        };
        match part {
            Part::Link => {
                let Some(link) = self.take_link(note) else {
                    return;
                };
                let name = link.creation.name.clone();
                let owner = object(campaign, note, "link");
                self.acts.discarded(owner, &name, move |reader| {
                    reader.restore_link((campaign, note), &link, || Ok(()))
                });
            }
            Part::Field(field) => {
                if let Some(at) = self.field_at(note, field) {
                    self.discard_draft(at);
                }
            }
            Part::Log(id) => {
                if let Some(at) = self.logs.iter().position(|log| log.id == id) {
                    self.discard_log_at(at);
                }
            }
            Part::Text => {
                let Some(discarded) = self.texts.discard(campaign, note) else {
                    return;
                };
                let name = discarded.name().to_owned();
                let held = RefCell::new(Some(discarded));
                let owner = object(campaign, note, "text");
                self.acts.discarded(owner, &name, move |reader| {
                    let Some(discarded) = held.borrow_mut().take() else {
                        return Ok(());
                    };
                    reader.texts.restore(discarded).map_err(|(back, why)| {
                        *held.borrow_mut() = Some(back);
                        why
                    })
                });
            }
        }
    }
}

/// Writes and their results.
impl Reader {
    fn record_field(
        &mut self,
        campaign: &Campaign,
        note: Uuid,
        change: Change,
        key: &str,
        saved: Value,
        redo: Redo,
    ) -> String {
        let object = self.record(campaign, note, change, redo);
        // Keep only the values of results in this reader's history.
        let active = self
            .acts
            .newest_first()
            .map(|act| act.id)
            .collect::<HashSet<_>>();
        self.field_results.retain(|id, _| active.contains(id));
        let result = FieldResult {
            note,
            key: key.to_owned(),
            saved,
        };
        self.field_results.insert(ResultOrder::latest(), result);
        object
    }

    /// A newer draft or saved value sends the message to Recent actions. The checked Undo stays.
    fn retire_results(&mut self, superseded: impl Fn(&FieldResult) -> bool) {
        let ended = self
            .acts
            .newest_first()
            .filter(|act| !act.dismissed && act.refused.is_none())
            .filter(|act| self.field_results.get(&act.id).is_some_and(&superseded))
            .map(|act| act.id)
            .collect::<Vec<_>>();
        for id in ended {
            self.acts.dismiss(id);
        }
    }

    fn record(&mut self, campaign: &Campaign, note: Uuid, change: Change, redo: Redo) -> String {
        let object = object(campaign.id, note, "");
        self.changed_files(&change);
        self.elsewhere.retain(|(other, _)| *other != object);
        if change.created.is_none() && change.ids() == Some((note, note)) {
            self.watch.forget(&object);
            let (path, mut undo) = (change.path, change.undo);
            let step = ResultOrder::step(crate::design::HasUndo::Now);
            self.acts.swap_at(
                step,
                &object,
                change.word,
                change.label,
                redo,
                move |reader| {
                    reader.permissions.remove(&step);
                    let campaign = reader.campaign.as_ref().ok_or(NOT_SHOWN)?;
                    let index = reader.index.as_ref().ok_or(NOT_SHOWN)?;
                    if index.at_file(note, &path).is_none()
                        || index.duplicate_world.contains_key(&path)
                    {
                        return Err(format!("{path} changed. Check the note first."));
                    }
                    no_loop_back(index, note, &path, &undo)?;
                    reader.reload.add(Changed::note(campaign.id, &path));
                    undo = reader.texts.swap(campaign, &path, note, &undo, |why| {
                        // Only refused Undos can survive the start of another step.
                        let held: HashSet<_> = reader
                            .acts
                            .newest_first()
                            .filter(|act| act.refused.is_some())
                            .map(|act| act.id)
                            .collect();
                        reader.permissions.retain(|id, _| held.contains(id));
                        reader.permissions.insert(
                            step,
                            Permission {
                                note,
                                file: campaign.path.join(&path),
                                why,
                            },
                        );
                    })?;
                    // The open fields go with the file, before the next key.
                    let [was, now] = [undo.replaced(), undo.written()];
                    let entries = [was, now].map(|text| Entry::parse(&path, text));
                    if let [Ok(was), Ok(now)] = &entries {
                        let owner = (campaign.id, note);
                        let fields = reader.fields.iter_mut();
                        for draft in fields.filter(|d| (d.campaign, d.note) == owner) {
                            draft.follow_undo(was, now);
                        }
                    }
                    reader.wrote = Some(undo.written().to_owned());
                    Ok(())
                },
            );
            return object;
        }
        // A new identity or a new file has dependencies beyond the words of this note.
        let path = |relative: &str| campaign.path.join(relative);
        let made = change
            .created
            .iter()
            .map(|created| (path(&created.note.relative), created.note.text()));
        let files = std::iter::once((path(&change.path), change.undo.written())).chain(made);
        self.watch.keep(
            &object,
            files.map(|(path, text)| (path, Some(text.to_owned()))),
        );
        self.acts.done(
            &object,
            change.word.clone(),
            change.label.clone(),
            move |reader| {
                let campaign = reader.campaign.clone().ok_or(NOT_SHOWN)?;
                let index = reader.index.as_ref().ok_or(NOT_SHOWN)?;
                no_loop_back(index, note, &change.path, &change.undo)?;
                if let Some(created) = &change.created {
                    let fresh = files::fresh(&reader.texts, index)?;
                    fresh.other_campaigns.check_destination(&change.path)?;
                    Target::made(&created.note, &fresh)?.unused(
                        &campaign,
                        &fresh,
                        &reader.texts,
                        Some(&change.path),
                        None,
                    )?;
                }
                let undo = || change.undo(&reader.texts, &campaign);
                match change
                    .created
                    .as_ref()
                    .and_then(|created| created.draft.as_ref())
                {
                    Some(link) => reader.restore_link((campaign.id, note), link, undo)?,
                    None => undo()?,
                }
                reader.wrote = Some(change.undo.replaced().to_owned());
                reader.changed_files(&change);
                if let Some((left, back)) = change.ids()
                    && left != back
                {
                    reader.nav = Some(Nav::Show(back));
                }
                Ok(())
            },
        );
        object
    }

    fn changed_files(&mut self, change: &Change) {
        self.reload
            .add(Changed::note(change.campaign, &change.path));
        if let Some(created) = &change.created {
            self.reload
                .add(Changed::note(change.campaign, &created.note.relative));
        }
    }

    /// Writes one file and keeps its result, or says why nothing was written.
    fn write(
        &mut self,
        (campaign, item): (&Campaign, &Item),
        (word, label): (String, String),
        redo: Redo,
        patch: impl FnOnce(&str) -> Result<String, String>,
    ) -> Option<String> {
        let entry = &item.entry;
        let written = self
            .texts
            .write(campaign, &entry.path, entry.id, patch)
            .and_then(|written| written.change(campaign.id, &entry.path, word, label));
        match written {
            Ok(change) => Some(self.record(campaign, entry.id, change, redo)),
            Err(why) => {
                self.acts.refuse(why);
                None
            }
        }
    }

    pub fn overwrite_text(&mut self, id: Uuid) {
        let Some(campaign) = self.campaign.clone() else {
            return;
        };
        match self.texts.overwrite(&campaign, id) {
            Ok(change) => {
                let text = change.undo.written().into();
                self.record(&campaign, id, change, Redo::Note(RedoWords::Retry(text)));
            }
            Err(why) => self.acts.refuse(why),
        }
    }

    pub fn reload_text(&mut self, id: Uuid, name: &str) {
        let Some(campaign) = self.campaign.as_ref().map(|campaign| campaign.id) else {
            return;
        };
        match self.texts.reload(campaign, id) {
            Ok(()) => self.acts.done(
                object(campaign, id, "reload"),
                "Reloaded from disk. Your previous text is kept until you type in it again.",
                format!("Undo reload {name}"),
                move |reader| reader.texts.undo_reload(campaign, id),
            ),
            Err(why) => self.acts.refuse(why),
        }
    }

    /// Gives the note the name of its file.
    pub fn rename_note(&mut self, stem: &str) {
        let Some((campaign, index, at)) = self.shown() else {
            return;
        };
        let item = &index.items[at];
        let old = &item.entry.name;
        let keeps_name = Note::of(&index, item.entry.id).is_some_and(|note| {
            let mut rename = Rename::new(note, &index);
            stem.clone_into(&mut rename.words);
            rename.keeps_name()
        });
        let rest = match keeps_name {
            true => format!(" “{old}” stays as an alias."),
            false if !index.is_mentioned(item.entry.id) => String::new(),
            false => " Links that use the old name were not changed.".into(),
        };
        let word = format!("Name changed to {stem}.{rest}");
        let labels = (word, "Undo change to Name".to_owned());
        let seen = crate::content_workspace::ReviewedName::shown(item);
        let written = self.write((&campaign, item), labels, Redo::NoWords, |before| {
            seen.check_unique(&campaign, &item.entry.path, before)?;
            let name = [("splat_name", Some(stem.to_owned().into()))];
            let after = crate::content_workspace::patch_fields(before, &name)?;
            let after = crate::content_workspace::rename_first_heading(after, old, stem);
            match keeps_name {
                true => fields::keep_alias(&after, old),
                false => Ok(after),
            }
        });
        if written.is_none() {
            self.reload.add(Changed::Everything);
        }
    }

    /// Keep the repair open on a remaining World note until only one file has the ID.
    pub fn separate(&mut self, copy: &DuplicateCopy, modules: &[Module]) {
        let Some(campaign) = self.campaign.clone() else {
            return;
        };
        match new_identity(&self.texts, &campaign, copy, modules) {
            Ok(Separation { change, id, .. }) => {
                let object = self.record(&campaign, id, change, Redo::NoWords);
                let next = self
                    .index
                    .as_ref()
                    .and_then(|index| index.world_copies(copy.id()))
                    .filter(|copies| copies.len() > 2)
                    .and_then(|copies| {
                        copies
                            .iter()
                            .find(|other| other.kind() == "world" && other.path() != copy.path())
                    });
                let show = next.map_or(id, |other| note_id(other.path()));
                if show != id {
                    self.elsewhere.push((object, show));
                }
                self.nav = Some(Nav::Show(show));
            }
            Err(why) => {
                self.reload.add(Changed::Everything);
                self.acts.refuse(why);
            }
        }
    }

    pub fn make_type(&mut self, kind: &WorldType) {
        let Some((campaign, index, at)) = self.shown() else {
            return;
        };
        match make_entry(&self.texts, &campaign, &index.items[at], kind) {
            Ok((id, change)) => {
                self.record(&campaign, id, change, Redo::NoWords);
                self.nav = Some(Nav::Show(id));
            }
            Err(why) => self.acts.refuse(why),
        }
    }

    pub fn link_mention(
        &mut self,
        source: &Item,
        target: &str,
        patch: impl FnOnce(&str) -> Result<String, String>,
    ) -> bool {
        let Some(campaign) = self.campaign.clone() else {
            return false;
        };
        let name = &source.entry.name;
        let labels = (
            format!("Linked to {target}."),
            format!("Undo change to {name}"),
        );
        let object = self.write((&campaign, source), labels, Redo::NoWords, |file| {
            let file = splat_content::normalise_line_endings(file);
            let (head, body) = edit::split_text(&file, name).ok_or("The note changed.")?;
            Ok(format!("{head}{}", patch(body)?))
        });
        self.elsewhere.extend(object.clone().zip(self.showing()));
        object.is_some()
    }

    /// Adds a person to the shown group, in the person's note.
    pub fn add_member(&mut self, person: Uuid) -> Result<(), String> {
        let (_, index, at) = self.shown().ok_or(NOT_SHOWN)?;
        let member = &index.items[index.position(person).ok_or(NOT_SHOWN)?];
        if !accepts_members(&index.items[at], &index)
            || !edit::editable(member, &index)
            || world_type(&member.entry) != WorldType::NPC
        {
            return Err(NOT_SHOWN.into());
        }
        let group = Some(picked_link(&index, at, true));
        let object = self.link(member, "part_of", group, None, None)?;
        self.elsewhere.extend(object.zip(self.showing()));
        Ok(())
    }

    /// Puts a note in a place, in its own file. The pane keeps the note that it shows.
    pub fn put_in(&mut self, note: Uuid, place: Uuid) -> Result<(), String> {
        let index = self.index.clone().ok_or(NOT_SHOWN)?;
        let at = |id| index.position(id).ok_or(NOT_SHOWN);
        let (at, to) = (at(note)?, at(place)?);
        if !can_go_in(&index, at, to) {
            return Err(NOT_SHOWN.into());
        }
        let link = picked_link(&index, to, false);
        let object = self.link(&index.items[at], "in", Some(link), None, None)?;
        let elsewhere = object.zip(self.showing().filter(|&shown| shown != note));
        self.elsewhere.extend(elsewhere);
        Ok(())
    }

    pub fn press_table(&mut self, act: TableAct) {
        let Some((campaign, index, at)) = self.shown() else {
            return;
        };
        let item = &index.items[at];
        if !edit::editable(item, &index) {
            return;
        }
        let mut table = match act {
            TableAct::Log(roll) => {
                let owner = (campaign.id, item.entry.id);
                return self.open_log(owner, &item.entry.name, &roll, None);
            }
            TableAct::Mark(table) => table,
        };
        let sources = index.loot_sources();
        let taken = |key: &str| sources.table(key).is_some();
        let stem = table.marker.key.clone();
        for n in 2.. {
            if !taken(&table.marker.key) {
                break;
            }
            table.marker.key = format!("{stem}_{n}");
        }
        let word = format!(
            "Added the {} table from “{}” to the roll tables. File {}.",
            design::reader::human_label(&table.marker.key),
            item.entry.name,
            item.entry.path
        );
        let labels = (word, "Undo add roll table".to_owned());
        self.write((&campaign, item), labels, Redo::NoWords, |before| {
            let before = splat_content::normalise_line_endings(before);
            let (head, words) =
                edit::split_text(&before, &item.entry.name).ok_or(crate::roll_table::MARK_STALE)?;
            let marked = crate::roll_table::mark_table(words, &table)?;
            Ok(format!("{head}{marked}"))
        });
    }

    /// Writes a link of a note on the values that its file holds now: `out` goes, by its places
    /// in the list that the DM saw, and `to` comes, with the new note that `to` names. Gives the
    /// object of the result.
    fn link(
        &mut self,
        item: &Item,
        key: &str,
        to: Option<Value>,
        out: Option<(&[Value], Range<usize>)>,
        plan: Option<(PlannedNote, LinkDraft)>,
    ) -> Result<Option<String>, String> {
        let campaign = self.campaign.clone().ok_or(NOT_SHOWN)?;
        let index = self.index.clone().ok_or(NOT_SHOWN)?;
        let (entry, list) = (&item.entry, is_link_list(key));
        let place = to.as_ref().filter(|_| key == "in");
        let place = place.and_then(|to| index.world_value_target(to));
        let ends = index.position(entry.id).zip(place);
        if ends.is_some_and(|(note, place)| holds(&index, note, place)) {
            return Err(PLACE_LOOP.into());
        }
        let label = field_label(key, item);
        let name = |value: &Value| {
            let values = value
                .as_sequence()
                .map_or(std::slice::from_ref(value), Vec::as_slice);
            let values = values.iter().filter(|value| !empty_optional(value));
            let names = values.map(|value| match edit::value_target(&index, value) {
                Some(at) => linked_name(&index, key, at),
                None => link_name(value, label),
            });
            names.collect::<Vec<_>>().join(", ")
        };
        let stamp = self.log_as();
        let texts = self.texts.clone();
        let (mut word, mut made) = (String::new(), None);
        let mut saved = Value::Null;
        let (plan, draft) = plan.unzip();
        let making = plan.as_ref().and_then(PlannedNote::words);
        let written = texts.write(&campaign, &entry.path, entry.id, |now| {
            // A link joins the list as it is now. One value takes the place of what the DM saw.
            // What this reader wrote last is no change from outside, also before the index has it.
            if (!list || plan.is_some()) && self.wrote.as_deref() != Some(now) {
                as_shown(entry, now, key)?;
            }
            let value = if list {
                let target = |value: &Value| index.world_value_target(value);
                let same = |a: &Value, b: &Value| {
                    a == b || target(a).is_some_and(|at| target(b) == Some(at))
                };
                let mut links = link_values(&Entry::parse(&entry.path, now)?, key).to_vec();
                if let Some((seen, gone)) = out {
                    if links != seen {
                        return Err(NOT_SHOWN.into());
                    }
                    links.drain(gone);
                }
                links.extend(to.filter(|to| !links.iter().any(|link| same(link, to))));
                Value::Sequence(links)
            } else {
                to.unwrap_or_default()
            };
            saved = edit::stored_value(&index, value.clone());
            let (before, after) =
                set_value(&index, now, key, &value, saved.clone(), stamp.as_deref())?;
            if let Some(plan) = plan {
                made = Some(plan.make(&texts, &campaign)?);
            }
            word = change_words(
                label,
                &before.as_ref().map(name).unwrap_or_default(),
                &name(&value),
            );
            if self.showing() != Some(entry.id) {
                word = format!("{}: {word}", entry.name);
            }
            if let Some(making) = &making {
                word = format!("{word} {making}");
            }
            Ok(after.unwrap_or_else(|| now.to_owned()))
        });
        let change = written.and_then(|written| {
            let undo = format!("Undo change to {label}");
            let change = written.changed();
            change
                .then(|| written.change(campaign.id, &entry.path, word, undo))
                .transpose()
        });
        match change {
            Ok(Some(mut change)) => {
                change.created = made.map(|note| Box::new(CreatedLink { note, draft }));
                self.wrote = Some(change.undo.written().to_owned());
                Ok(Some(self.record_field(
                    &campaign,
                    entry.id,
                    change,
                    key,
                    saved,
                    Redo::NoWords,
                )))
            }
            Ok(None) => Ok(None),
            Err(why) => Err(match made.map(|made| (unmake(&campaign, &made), made)) {
                Some((Err(stays), made)) => {
                    format!(
                        "{why} {} was made and stays. {}",
                        made.relative,
                        stays.reason()
                    )
                }
                _ => why,
            }),
        }
    }

    /// Changes a link of the shown note.
    fn change(
        &mut self,
        key: &str,
        to: Option<Value>,
        out: Option<(&[Value], Range<usize>)>,
        plan: Option<(PlannedNote, LinkDraft)>,
    ) -> Result<(), String> {
        let (_, index, at) = self.shown().ok_or(NOT_SHOWN)?;
        self.link(&index.items[at], key, to, out, plan)?;
        self.picker = None;
        Ok(())
    }
}

/// Refuses when the file has another value now than the page showed.
fn as_shown(entry: &Entry, now: &str, key: &str) -> Result<(), String> {
    match held(&Entry::parse(&entry.path, now)?, key) == held(entry, key) {
        true => Ok(()),
        false => Err(batch::Refusal::Changed.words(Path::new(&entry.path))),
    }
}

/// Whether a place is the note, or is in it.
fn holds(index: &ContentIndex, note: usize, place: usize) -> bool {
    place == note || index.places_above(place).contains(&note)
}

/// An Undo and a Redo put a note back in a place by the rule of a move: not in a place that it holds
/// now.
fn no_loop_back(
    index: &ContentIndex,
    note: Uuid,
    path: &str,
    undo: &WriteUndo,
) -> Result<(), String> {
    let place = |text: &str| {
        let entry = Entry::parse(path, text).ok()?;
        index.world_value_target(reader_field(&entry, "in")?)
    };
    let back = place(undo.replaced()).filter(|&back| place(undo.written()) != Some(back));
    match index.position(note).zip(back) {
        Some((note, back)) if holds(index, note, back) => {
            let [note, back] = [note, back].map(|at| index.shown_name(at));
            Err(format!(
                "“{back}” is in “{note}” now, so “{note}” cannot go back into it. Move “{back}” first."
            ))
        }
        _ => Ok(()),
    }
}

/// Whether a note can go to a place: not to itself, to a place in it, or to where it is.
pub fn can_go_in(index: &ContentIndex, note: usize, place: usize) -> bool {
    let entry = &index.items[note].entry;
    edit::editable(&index.items[note], index)
        && details::unread(entry, "in").is_none()
        && index.place_of(entry.id) != Some(place)
        && super::SuggestedPlace::eligible(index, place)
        && !holds(index, note, place)
}

/// The link fields: the value picker and a note made for a link.
impl Reader {
    /// Opens the choices of a value that names no note, with that name in the search.
    pub fn press_lost(&mut self, key: &'static str) {
        self.press_change(key);
        self.finding_lost = Some(key);
    }

    pub fn press_change(&mut self, key: &'static str) {
        self.finding_lost = None;
        let Some((campaign, index, at)) = self.shown() else {
            return;
        };
        let entry = &index.items[at].entry;
        if details::unread(entry, key).is_some() {
            return;
        }
        let Some(field) = InlineField::of_key(key) else {
            self.picker = Some(key);
            return;
        };
        self.picker = None;
        self.focus_field = Some(field);
        if self.field_at(entry.id, field).is_none() {
            let words = field.read(entry);
            self.fields.push(FieldDraft {
                campaign: campaign.id,
                note: entry.id,
                field,
                start: words.clone(),
                words,
                name: entry.name.clone(),
                state: FieldState::Idle,
                saved: Vec::new(),
                picked: HashSet::new(),
            });
        }
    }

    /// Closes the picker, else the form, else the controls of the values.
    pub fn escape(&mut self) -> bool {
        let picker = self.picker.take().is_some();
        let form = !picker && self.form;
        if form {
            self.save_form(None);
        }
        picker || form || std::mem::take(&mut self.editing)
    }

    /// Ctrl+S with the keyboard beside the fields. A picker waits for its own keys.
    pub fn save_values(&mut self) {
        self.editing &= self.form || self.picker.is_some();
        self.save_form(None);
    }

    /// Done ends the form and the controls. Words that cannot be saved keep their field.
    pub fn done(&mut self) {
        self.save_form(None);
        self.editing = false;
    }

    pub fn edit_values(&mut self) {
        self.editing = true;
    }

    /// Escape ends the controls of the values. An open field has its own answer.
    pub fn ends_editing(&self) -> bool {
        self.editing && self.open_fields().next().is_none()
    }

    /// The controls that change the values show. An open field and a linked note that waits for
    /// `Create and link` keep them.
    pub fn edits_values(&self) -> bool {
        let owner = self.campaign.as_ref().map(|campaign| campaign.id);
        let links = || {
            owner
                .zip(self.showing())
                .is_some_and(|owner| self.texts.links.borrow().contains_key(&owner))
        };
        self.editing || self.open_fields().next().is_some() || links()
    }

    pub fn choose_place(&mut self, at: usize) {
        if let Some((_, index, _)) = self.shown() {
            let path = index.items[at].entry.path.trim_end_matches(".md");
            let link = Some(format!("[[{path}]]").into());
            if let Err(why) = self.change("in", link, None, None) {
                self.acts.refuse(why);
            }
        }
    }

    /// True if the picker should keep its query while a template is read again.
    pub fn pick(&mut self, act: PickAct) -> bool {
        let (Some((_, index, _)), Some(key)) = (self.shown(), self.picker) else {
            return false;
        };
        let done = match act {
            PickAct::Match(to) => {
                let link = picked_link(&index, to, is_link_list(key));
                self.change(key, Some(link), None, None)
            }
            PickAct::Clear => self.change(key, None, None, None),
            PickAct::Create(new) => match self.create(key, new, false) {
                Ok(()) => Ok(()),
                Err(CreateError::Other(why)) => Err(why),
                Err(CreateError::Template(..)) => return true,
            },
        };
        if let Err(why) = done {
            self.acts.refuse(why);
        }
        false
    }

    pub fn link_draft(&self, note: Uuid) -> Option<LinkDraft> {
        let owner = (self.campaign.as_ref()?.id, note);
        self.texts.links.borrow().get(&owner).cloned()
    }

    /// Reserve the shared draft before removing a file. A refusal changes neither.
    fn restore_link(
        &self,
        owner: (Uuid, Uuid),
        link: &LinkDraft,
        undo: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let mut links = self.texts.links.borrow_mut();
        let std::collections::btree_map::Entry::Vacant(slot) = links.entry(owner) else {
            return Err(TAKEN.into());
        };
        undo()?;
        slot.insert(link.clone());
        Ok(())
    }

    fn take_link(&self, note: Uuid) -> Option<LinkDraft> {
        let owner = (self.campaign.as_ref()?.id, note);
        self.texts.links.borrow_mut().remove(&owner)
    }

    pub fn start_link(&mut self, note: Uuid, key: &'static str, creation: FieldCreation) -> bool {
        let Some((campaign, index, at)) = self.shown() else {
            return false;
        };
        let entry = &index.items[at].entry;
        if entry.id != note || self.picker != Some(key) {
            return false;
        }
        self.picker = None;
        let mut links = self.texts.links.borrow_mut();
        let std::collections::btree_map::Entry::Vacant(slot) = links.entry((campaign.id, note))
        else {
            self.acts.refuse("Create or discard the linked note first.");
            return false;
        };
        slot.insert(LinkDraft {
            source: entry.name.clone(),
            key,
            creation,
        });
        true
    }

    pub fn edit_link(&mut self, note: Uuid, edit: impl FnOnce(&mut FieldCreation)) {
        if let Some(campaign) = &self.campaign
            && let Some(link) = self.texts.links.borrow_mut().get_mut(&(campaign.id, note))
        {
            edit(&mut link.creation);
        }
    }

    pub fn create_link(&mut self, note: Uuid) {
        if self.showing() == Some(note)
            && let Some(link) = self.link_draft(note)
        {
            match self.create(link.key, link.creation, true) {
                Ok(()) => drop(self.take_link(note)),
                Err(CreateError::Other(why)) => self.acts.refuse(why),
                Err(CreateError::Template(..)) => {} // The draft shows the current reason.
            }
        }
    }

    /// Takes one link out of its list, wherever it stands there now.
    pub fn remove_link(&mut self, key: &str, link: &Value) {
        let Some((_, index, note)) = self.shown() else {
            return;
        };
        let seen = link_values(&index.items[note].entry, key);
        let at = seen.iter().position(|value| value == link);
        if let Some(at) = at
            && let Err(why) = self.change(key, None, Some((seen, at..at + 1)), None)
        {
            self.acts.refuse(why);
        }
    }

    /// Makes the note that the value names. A link that finds it as it stands keeps its words, and
    /// then only the new file is written.
    fn create(
        &mut self,
        key: &'static str,
        new: FieldCreation,
        from_form: bool,
    ) -> Result<(), CreateError> {
        let (campaign, index, at) = self.shown().ok_or(NOT_SHOWN)?;
        let entry = &index.items[at].entry;
        let draft = LinkDraft {
            source: entry.name.clone(),
            key,
            creation: new,
        };
        let (link, plan) =
            PlannedNote::of(&campaign, &index, (entry.id, key), draft.creation.clone())
                .inspect_err(|why| {
                    if matches!(why, CreateError::Template(..)) {
                        self.reload.add(Changed::templates(campaign.id));
                    }
                })?;
        if let Some(link) = link {
            return self
                .change(key, Some(link.into()), None, Some((plan, draft)))
                .map_err(Into::into);
        }
        let now = self.texts.whole(&campaign, &entry.path, entry.id)?;
        as_shown(entry, &now, key)?;
        let place = plan
            .within
            .as_ref()
            .map(|place| format!(" It is in {place}."));
        let made = plan.make(&self.texts, &campaign)?;
        let place = place.unwrap_or_default();
        // A one-click repair of an existing link leaves its original name in the note.
        let in_value = held(entry, key)
            .iter()
            .filter_map(Value::as_str)
            .any(|words| words.contains(&draft.creation.name));
        let draft = (from_form || !in_value).then_some(draft);
        let change = Change {
            campaign: campaign.id,
            path: entry.path.clone(),
            undo: WriteUndo::unchanged(campaign.path.join(&entry.path), now),
            word: format!(
                "Created “{}”. Saved in {}.{place}",
                made.name, made.relative
            ),
            label: format!("Undo create {}", made.name),
            created: Some(Box::new(CreatedLink { note: made, draft })),
        };
        self.record(&campaign, entry.id, change, Redo::NoWords);
        self.picker = None;
        Ok(())
    }
}

impl FieldCreation {
    pub fn of(key: &str, name: &str, place: Option<Uuid>) -> Option<Self> {
        let kind = field_creation(key)?.kind();
        let name = name.trim().to_owned();
        (!name.is_empty()).then_some(Self { name, kind, place })
    }
}

/// The text fields.
impl Reader {
    /// The place of a draft. A copy of a campaign has the same note ids and other drafts.
    fn field_in(&self, campaign: Uuid, note: Uuid, field: InlineField) -> Option<usize> {
        self.fields
            .iter()
            .position(|draft| (draft.campaign, draft.note, draft.field) == (campaign, note, field))
    }

    fn field_at(&self, note: Uuid, field: InlineField) -> Option<usize> {
        self.field_in(self.campaign.as_ref()?.id, note, field)
    }

    /// The place of a draft of the shown note.
    fn open_at(&self, field: InlineField) -> Option<usize> {
        self.field_at(self.showing()?, field)
    }

    pub fn field(&self, field: InlineField) -> Option<&FieldDraft> {
        Some(&self.fields[self.open_at(field)?])
    }

    pub fn open_fields(&self) -> impl Iterator<Item = InlineField> + '_ {
        let open = |field: &InlineField| self.field(*field).is_some();
        InlineField::ALL.iter().copied().filter(open)
    }

    pub fn field_words(&self, field: InlineField) -> Option<&str> {
        Some(&self.field(field)?.words)
    }

    pub fn field_unsaved(&self, field: InlineField) -> bool {
        self.field(field).is_some_and(FieldDraft::dirty)
    }

    /// Opens every text field of the note for writing.
    pub fn edit_text_fields(&mut self) {
        let Some((_, index, at)) = self.shown() else {
            return;
        };
        let item = &index.items[at];
        if !edit::editable(item, &index) {
            return;
        }
        let mut first = None;
        for row in self.value_rows(item, &index) {
            if let Some(field) = InlineField::of_key(row.key)
                && field.autosaves()
                && row.blocked.is_none()
            {
                first.get_or_insert(field);
                self.press_change(row.key);
            }
        }
        self.focus_field = first;
        self.form = first.is_some();
    }

    /// This draw shows `field` with the keyboard in it.
    pub fn types_in(&mut self, field: InlineField) {
        self.typing = self.showing().map(|note| (note, field));
    }

    /// After each draw: saves what the DM typed in the field that the keyboard left. A saved field
    /// closes, but not while the pointer is down, so that a press keeps its target. Says whether to
    /// draw again.
    pub fn end_draw(&mut self, pressed: bool) -> bool {
        let now = self.typing.take();
        let left = std::mem::replace(&mut self.typed, now).filter(|left| Some(*left) != now);
        if let Some((note, field)) = left
            && let Some(at) = self.field_at(note, field)
        {
            self.save_typed(at);
        }
        let count = self.fields.len();
        if !pressed && !self.form {
            (self.fields).retain(|draft| draft.dirty() || Some((draft.note, draft.field)) == now);
        }
        left.is_some() || count != self.fields.len()
    }

    pub fn set_field_text(&mut self, field: InlineField, words: &str) {
        self.change_field_text(field, words, false);
    }

    /// The field performs the replacement so that Undo restores the exact typed words.
    pub fn suggest_field(
        &mut self,
        field: InlineField,
        suggestion: &FieldSuggestion,
        value: String,
    ) -> Option<String> {
        let at = self.open_at(field)?;
        let draft = &mut self.fields[at];
        if matches!(field, InlineField::Tags | InlineField::Aliases) {
            draft.picked.insert(value.clone());
        }
        Some(suggestion.apply(field, &draft.words, value))
    }

    /// `replayed`: an Undo or a Redo in the field made this change.
    pub fn change_field_text(&mut self, field: InlineField, words: &str, replayed: bool) {
        let Some(at) = self.open_at(field) else {
            return;
        };
        let draft = &mut self.fields[at];
        if let Some(saved) = draft.saved.last_mut() {
            saved.replayed = replayed;
        }
        if draft.words == words {
            return;
        }
        words.clone_into(&mut draft.words);
        let previous = match &draft.state {
            FieldState::Conflict(_) => return,
            FieldState::Waiting(deadline) => Some(*deadline),
            _ => None,
        };
        draft.state = if draft.dirty() {
            FieldState::Waiting(SaveDeadline::edited(previous, Instant::now()))
        } else {
            FieldState::Idle
        };
        if matches!(draft.state, FieldState::Waiting(_)) {
            let note = draft.note;
            self.retire_results(|result| result.note == note && result.key == field.key());
        }
        // An Undo of the letters came back to the words before a save. The file follows now, so that
        // the next press takes an older act, and not this save, which the DM sees undone.
        let saved = |save: &SavedField| save.before.trim() == words.trim();
        let draft = &self.fields[at];
        if replayed && draft.saved.iter().any(saved) && self.timer(draft).is_some() {
            self.save_typed(at);
        }
    }

    /// Discard: a clean field closes, a changed one leaves an Undo.
    pub fn close_field(&mut self, field: InlineField) {
        if let Some(at) = self.open_at(field) {
            if let FieldState::Conflict(shown) = self.fields[at].state.clone() {
                match self.field_on_disk(field) {
                    Ok(now) if now == shown => {}
                    Ok(now) => {
                        self.fields[at].state = FieldState::Conflict(now);
                        return;
                    }
                    Err(why) => return self.acts.refuse(why),
                }
            }
            if self.fields[at].dirty() {
                self.discard_draft(at);
            } else {
                self.fields.remove(at);
            }
        }
    }

    /// Check just the value shown in the warning. Changes elsewhere in the note can stay.
    fn field_on_disk(&mut self, field: InlineField) -> Result<String, String> {
        let (campaign, index, at) = self.shown().ok_or(NOT_SHOWN)?;
        let entry = &index.items[at].entry;
        let path = &entry.path;
        let text = file_fault::read_campaign_note(&campaign, path)?;
        texts::check_owner(path, &text, entry.id)?;
        let now = Entry::parse(path, &text).map_err(|why| format!("{path}: {why}"))?;
        if let Some(why) = details::unread(&now, field.key()) {
            return Err(format!("{path}: {why}"));
        }
        let words = field.read(&now);
        if words != field.read(entry) {
            self.reload.add(Changed::note(campaign.id, path));
        }
        Ok(words)
    }

    fn discard_draft(&mut self, at: usize) {
        let mut draft = self.fields.remove(at);
        // Undo saves nothing by itself: the words wait for the next key or Save.
        if let FieldState::Waiting(_) = draft.state {
            draft.state = FieldState::Idle;
        }
        let name = draft.field.name();
        self.acts
            .discarded(draft.object(), name, move |reader| reader.put_back(&draft));
    }

    fn put_back(&mut self, draft: &FieldDraft) -> Result<(), String> {
        if let Some(at) = self.field_in(draft.campaign, draft.note, draft.field) {
            if self.fields[at].dirty() {
                return Err(TAKEN.into());
            }
            self.fields.remove(at);
        }
        self.focus_field = Some(draft.field);
        self.fields.push(draft.clone());
        Ok(())
    }

    /// Saves over the value that the file holds now, after the DM saw it.
    pub fn overwrite_field(&mut self, field: InlineField) {
        let Some(at) = self.open_at(field) else {
            return;
        };
        let draft = &mut self.fields[at];
        if let FieldState::Conflict(theirs) = std::mem::take(&mut draft.state) {
            draft.start = theirs;
            self.save_field(field);
        }
    }

    /// Saves a word from the menu of a value. The word that the note has changes nothing.
    pub fn choose_words(&mut self, field: InlineField, words: &str) {
        let shown = self.shown();
        if shown.is_some_and(|(_, index, at)| field.says(&index.items[at].entry, words)) {
            return;
        }
        self.press_change(field.key());
        if !self.field_unsaved(field) {
            self.set_field_text(field, words);
            self.save_field(field);
        }
    }

    /// Why the shown note can take no chosen value for `field`: the words that say what to do first.
    pub fn refuses(&self, field: InlineField) -> Option<String> {
        let Some((_, index, at)) = self.shown() else {
            return Some(NOT_SHOWN.into());
        };
        details::unread(&index.items[at].entry, field.key())
    }

    /// Saves a value that the DM did not type. When the file does not take it, no draft stays: its
    /// words are of no use to the DM.
    pub fn give_words(&mut self, field: InlineField, words: &str) -> Result<(), String> {
        let (_, index, at) = self.shown().ok_or(NOT_SHOWN)?;
        self.choose_words(field, words);
        let Some(left) = self.open_at(field).filter(|_| self.field_unsaved(field)) else {
            return Ok(());
        };
        Err(match self.fields.remove(left).state {
            FieldState::Failed(why) => why,
            _ => batch::Refusal::Changed.words(Path::new(&index.items[at].entry.path)),
        })
    }

    /// Opens the form of a new relationship. Words that wait in the text of the value come first.
    pub fn press_relate(&mut self) {
        if let Some(note) = self.showing() {
            self.relating = match self.relation_words() {
                Ok(_) => Some(Relating {
                    note,
                    word: String::new(),
                    focus: true,
                }),
                Err(why) => return self.acts.refuse(why),
            };
        }
    }

    /// The relationships of the shown note as its text field has them.
    fn relation_words(&self) -> Result<String, String> {
        let (_, index, at) = self.shown().ok_or(NOT_SHOWN)?;
        match self.field_unsaved(InlineField::Relationships) {
            true => Err(TAKEN.into()),
            false => Ok(InlineField::Relationships.read(&index.items[at].entry)),
        }
    }

    /// Adds the relationship that the form names, with the note `to`.
    pub fn relate(&mut self, to: usize) -> Result<(), String> {
        let (_, index, _) = self.shown().ok_or(NOT_SHOWN)?;
        let word = &self.relating.as_ref().ok_or(NOT_SHOWN)?.word;
        let now = self.relation_words()?;
        let before = match now.trim() {
            "" => String::new(),
            now => format!("{now}; "),
        };
        let words = format!("{before}{}", details::escape_item(word.trim()));
        let words = add_relationship(&words, &index.link_to(to));
        let words = words.filter(|_| !word.trim().is_empty());
        let words = words.ok_or("Type how they are related before you choose a note.")?;
        self.relating = None;
        self.choose_words(InlineField::Relationships, &words);
        Ok(())
    }

    /// Takes one relationship out, by its words in the file.
    pub fn unrelate(&mut self, held: &str) {
        let done = self.relation_words().and_then(|now| {
            let mut items = details::list_items(&now);
            let at = items.iter().position(|item| item == held.trim());
            items.remove(at.ok_or(NOT_SHOWN)?);
            let items = items.iter().map(|item| details::escape_item(item));
            Ok(items.collect::<Vec<_>>().join("; "))
        });
        match done {
            Ok(words) => self.choose_words(InlineField::Relationships, &words),
            Err(why) => self.acts.refuse(why),
        }
    }

    /// Enter and Ctrl+S: saves the field, and closes the form that it stands in.
    pub fn finish_field(&mut self, field: InlineField) {
        match self.form {
            true => self.save_form(Some(field)),
            false => self.save_field(field),
        }
    }

    /// Escape in a field: saves what the DM typed. Words that came back keep waiting.
    pub fn leave_field(&mut self, field: InlineField) {
        if self.form {
            self.save_form(None);
        } else if !self.field(field).is_some_and(FieldDraft::waits) {
            self.save_field(field);
        }
        self.focus_field = None;
    }

    /// Saves and closes a field. It stays while the file holds another value.
    pub fn save_field(&mut self, field: InlineField) {
        self.focus_field.take_if(|next| *next == field);
        let Some(at) = self.open_at(field) else {
            return;
        };
        if !self.fields[at].dirty() {
            self.fields.remove(at);
        } else {
            self.commit_field(at, false);
        }
    }

    /// Closes the form, and saves what the DM typed and the words of `own`. A field that cannot be
    /// saved stays and gets the keyboard.
    pub fn save_form(&mut self, own: Option<InlineField>) {
        self.form = false;
        self.focus_field = None;
        for field in self.open_fields().collect::<Vec<_>>() {
            if own != Some(field) && self.field(field).is_some_and(FieldDraft::waits) {
                continue;
            }
            self.save_field(field);
            if self.field(field).is_some() {
                self.focus_field = Some(field);
            }
        }
    }

    /// When the timer saves the words of this field. In play, a change of some fields writes a Log
    /// line, so no timer sends half a word.
    fn timer(&self, draft: &FieldDraft) -> Option<Instant> {
        let field = draft.field;
        match draft.state {
            FieldState::Waiting(deadline)
                if field.autosaves() && (self.played.is_none() || !logged_in_play(field.key())) =>
            {
                Some(deadline.due)
            }
            _ => None,
        }
    }

    fn save_typed(&mut self, at: usize) {
        if let FieldState::Waiting(_) = self.fields[at].state {
            self.fields[at].state = FieldState::Idle;
            self.commit_field(at, true);
        }
    }

    pub fn next_field_save(&self) -> Option<Instant> {
        self.fields
            .iter()
            .filter_map(|draft| self.timer(draft))
            .min()
    }

    /// Save now what the timer would save.
    pub fn save_fields(&mut self) {
        self.save_fields_if(|_| true);
    }

    /// Whether a field or a Log line of the note has words that no timer saves.
    pub fn field_waits(&self, note: Uuid) -> bool {
        let (mut fields, mut logs) = self.dirty();
        fields.any(|draft| draft.note == note && self.timer(draft).is_none())
            || logs.any(|log| log.note == note)
    }

    /// The file did not take a field of the note, or holds another value.
    pub fn field_stuck(&self, note: Uuid) -> bool {
        let stuck =
            |state: &FieldState| matches!(state, FieldState::Failed(_) | FieldState::Conflict(_));
        let mut fields = self.dirty().0;
        fields.any(|draft| draft.note == note && stuck(&draft.state))
    }

    pub fn save_fields_due(&mut self, now: Instant) {
        self.save_fields_if(|due| due <= now);
    }

    fn save_fields_if(&mut self, is_due: impl Fn(Instant) -> bool) {
        let campaign = self.campaign.as_ref().map(|campaign| campaign.id);
        for at in (0..self.fields.len()).rev() {
            let draft = &self.fields[at];
            if Some(draft.campaign) == campaign && self.timer(draft).is_some_and(&is_due) {
                self.save_typed(at);
            }
        }
    }

    /// Writes the words of a field. A saved field closes, unless the note still shows it (`stays`).
    fn commit_field(&mut self, at: usize, stays: bool) {
        let (Some(campaign), Some(index)) = (self.campaign.clone(), self.index.clone()) else {
            return;
        };
        let mut draft = self.fields[at].clone();
        let (field, key) = (draft.field, draft.field.key());
        let Some(position) = index.position(draft.note) else {
            return;
        };
        let item = &index.items[position];
        if !edit::editable(item, &index) || matches!(draft.state, FieldState::Conflict(_)) {
            return;
        }
        let value = match field.value(&draft.words) {
            Ok(value) => value,
            Err(why) => {
                self.fields[at].state = FieldState::Failed(why);
                return;
            }
        };
        let entry = &item.entry;
        let saved = field.words(Some(&value));
        let label = field_label(key, item);
        let stamp = self.log_as();
        // An Undo of the letters that goes back over saves changes their acts. It adds none.
        let back = |save: &SavedField| save.before.trim() == saved.trim();
        let back = draft.saved.iter().rposition(back);
        let from = back.unwrap_or(draft.saved.len().saturating_sub(1));
        let last = draft.saved.last().filter(|last| last.replayed);
        let last = last.and_then(|_| SavedField::joined(&draft.saved[from..]));
        let (mut replaced, mut conflict) = (String::new(), None);
        let written = self.texts.write(&campaign, &entry.path, entry.id, |now| {
            if let Some(last) = &last
                && last.before.trim() == saved.trim()
                && last.undo.written() == now
            {
                return Ok(last.undo.replaced().to_owned());
            }
            let (before, after) =
                set_value(&index, now, key, &value, value.clone(), stamp.as_deref())?;
            let theirs = field.words(before.as_ref());
            if after.is_some() && theirs.trim() != draft.start.trim() {
                conflict = Some(theirs);
                return Err(String::new());
            }
            replaced = theirs;
            Ok(after.unwrap_or_else(|| now.to_owned()))
        });
        match written {
            Err(why) => {
                self.fields[at].state =
                    conflict.map_or(FieldState::Failed(why), FieldState::Conflict);
                return;
            }
            Ok(written) if written.changed() => {
                let undo = format!("Undo change to {label}");
                let change = written.change(campaign.id, &entry.path, String::new(), undo);
                if let Ok(mut change) = change {
                    if let Some(last) = last
                        && let Some(both) = last.undo.join(&change.undo)
                        && self.acts.retract(&last.acts)
                    {
                        draft.saved.truncate(from);
                        (change.undo, replaced) = (both, last.before);
                    }
                    if change.undo.written() == change.undo.replaced() {
                        self.changed_files(&change);
                    } else {
                        change.word = if field == InlineField::Relationships {
                            let names = |words: &str| Related::titles(words, &index);
                            let label = format!("{label} for {}", index.shown_name(position));
                            change_words(&label, &names(&replaced), &names(&saved))
                        } else {
                            change_words(label, &replaced, &saved)
                        };
                        let undo = change.undo.clone();
                        let redo = Redo::copy(draft.words.as_str());
                        self.record_field(&campaign, entry.id, change, key, value, redo);
                        draft.saved.push(SavedField {
                            acts: vec![ResultOrder::latest()],
                            undo,
                            before: replaced,
                            replayed: false,
                        });
                    }
                }
            }
            Ok(_) => {}
        }
        self.acts.changed(draft.object());
        if stays && self.showing() == Some(draft.note) {
            self.fields[at] = FieldDraft {
                start: saved,
                state: FieldState::Idle,
                ..draft
            };
        } else {
            self.fields.remove(at);
        }
    }
}

impl FieldDraft {
    fn object(&self) -> String {
        object(self.campaign, self.note, self.field.key())
    }
}

/// The Log lines.
impl Reader {
    fn log_at(&self) -> Option<usize> {
        let owner = (self.campaign.as_ref()?.id, self.showing()?);
        self.logs.iter().position(|log| log.owner() == owner)
    }

    fn log(&mut self) -> Option<&mut LogDraft> {
        self.log_at().map(|at| &mut self.logs[at])
    }

    pub fn can_log(&self, item: &Item, index: &ContentIndex) -> bool {
        self.campaign.is_some() && edit::editable(item, index)
    }

    pub fn add_to_log(&mut self) {
        let Some((campaign, index, at)) = self.shown() else {
            return;
        };
        let entry = &index.items[at].entry;
        if let Some(open) = self.log() {
            open.focus = true;
        } else if edit::editable(&index.items[at], &index) {
            self.open_log((campaign.id, entry.id), &entry.name, "", None);
        }
    }

    pub fn open_log(
        &mut self,
        (campaign, note): (Uuid, Uuid),
        name: &str,
        words: &str,
        session: Option<SceneSession>,
    ) {
        self.start_log(LogDraft {
            campaign,
            note,
            name: name.to_owned(),
            words: words.to_owned(),
            source: session.map_or(LogSource::Manual, LogSource::Scene),
            ..Default::default()
        });
    }

    pub fn open_reminder(&mut self, item: &Item, reminder: stories::Reminder, from: Option<Uuid>) {
        self.open_item(item);
        let Some(campaign) = self.campaign.as_ref().map(|campaign| campaign.id) else {
            return;
        };
        self.start_log(LogDraft {
            campaign,
            note: item.entry.id,
            name: item.entry.name.clone(),
            source: LogSource::Reminder(reminder),
            from: from.filter(|origin| *origin != item.entry.id),
            ..Default::default()
        });
    }

    /// Opens a line in front of the note's other lines. The same reminder opens once.
    fn start_log(&mut self, mut next: LogDraft) {
        let same = |log: &LogDraft| {
            let both = log.reminder().zip(next.reminder());
            log.owner() == next.owner() && both.is_some_and(|(a, b)| a.same_prompt(b))
        };
        if let Some(at) = self.logs.iter().position(same) {
            next = self.logs.remove(at);
        } else {
            next.id = Uuid::new_v4();
            if !next.words.is_empty() {
                next.stamp = Some(self.first_stamp(&next.source));
                next.select = true;
            }
        }
        next.focus = true;
        self.put_log(next);
    }

    /// The session can have another link now, also when an Undo brings the line back.
    fn put_log(&mut self, log: LogDraft) {
        self.links_from = None;
        self.logs
            .retain(|other| other.owner() != log.owner() || other.unsaved());
        self.logs.insert(0, log);
    }

    pub fn next_log(&mut self) {
        if let Some(at) = self.log_at() {
            let log = self.logs.remove(at);
            self.logs.push(log);
            if let Some(next) = self.log() {
                next.focus = true;
            }
        }
    }

    fn log_as(&self) -> Option<String> {
        self.played.as_ref()?;
        self.current_stamp().words()
    }

    fn current_stamp(&self) -> LogStamp {
        let (session, link) = match &self.last_session {
            Some((id, link)) if self.played.is_none() => (Some(*id), Some(link.clone())),
            _ => (self.played_id, self.played.clone()),
        };
        LogStamp {
            session,
            link,
            day: self.day,
        }
    }

    fn first_stamp(&self, source: &LogSource) -> LogStamp {
        match source {
            LogSource::Scene(scene) => LogStamp {
                session: Some(scene.id),
                link: Some(scene.link.clone()),
                day: self
                    .day
                    .filter(|_| self.played.as_ref() == Some(&scene.link)),
            },
            _ => self.current_stamp(),
        }
    }

    fn stamp_of(&self, log: &LogDraft) -> LogStamp {
        let stamp = log.stamp.clone();
        stamp.unwrap_or_else(|| self.first_stamp(&log.source))
    }

    /// The stamp after a press on it: the session and day of now, and then none.
    fn next_stamp(&self, shown: &LogStamp) -> LogStamp {
        let now = self.current_stamp();
        if *shown == now {
            LogStamp::default()
        } else {
            now
        }
    }

    pub fn press_stamp(&mut self) {
        if let Some(at) = self.log_at() {
            let next = self.next_stamp(&self.stamp_of(&self.logs[at]));
            self.logs[at].stamp = Some(next);
        }
    }

    /// `link` gives a session its link of now. None: another session has the old link.
    pub fn relink_log_sessions(
        &mut self,
        campaign: Uuid,
        listing: u64,
        mut link: impl FnMut(Uuid, &str) -> Option<String>,
    ) {
        if self.links_from == Some((campaign, listing)) {
            return;
        }
        self.links_from = Some((campaign, listing));
        for log in self.logs.iter_mut().filter(|log| log.campaign == campaign) {
            if let LogSource::Scene(scene) = &mut log.source {
                match link(scene.id, &scene.link) {
                    Some(now) => scene.link = now,
                    None => log.source = LogSource::Manual,
                }
            }
            if let Some(stamp) = &mut log.stamp
                && let (Some(session), Some(old)) = (stamp.session, &stamp.link)
            {
                match link(session, old) {
                    Some(now) => stamp.link = Some(now),
                    // The line shows the session of now, and the DM can change that.
                    None => log.stamp = None,
                }
            }
        }
    }

    pub fn log_view(&self, item: &Item, index: &ContentIndex) -> Option<LogView> {
        if !edit::editable(item, index) {
            return None;
        }
        let owner = (self.campaign.as_ref()?.id, item.entry.id);
        let mut lines = self.logs.iter().filter(|log| log.owner() == owner);
        let open = lines.next()?;
        let named = |stamp: LogStamp| {
            let words = stamp.words()?;
            Some(plain_named_links(&words, &index.session_names))
        };
        let shown = self.stamp_of(open);
        let next = self.next_stamp(&shown);
        let stamp = (shown != next).then(|| {
            let next = named(next).map(|next| format!("Use {next}"));
            (
                named(shown).map_or("No session".to_owned(), |words| format!("{words}:")),
                next.unwrap_or_else(|| "Remove the session and day".to_owned()),
            )
        });
        let log = item.lines.iter().rev().filter(|line| line.log);
        let log = log.filter(|line| line.kind != lines::Kind::Heading);
        let from = crate::lookup::NoteFile::of(&item.entry);
        let words = |line: &lines::Line| line.words_in(index, &from);
        let log = log.map(|line| plain_named_links(&words(line), &index.session_names));
        let mut last: Vec<_> = log.take(2).collect();
        last.reverse();
        Some(LogView {
            last,
            more: lines.next().is_some(),
            reminder: open.reminder().map(stories::Reminder::describe),
            stamp,
            words: open.words.clone(),
            name: format!("Log line for {}", item.entry.name),
            select: open.select,
            focus: open.focus,
        })
    }

    pub fn log_selected(&mut self) {
        if let Some(open) = self.log() {
            (open.select, open.focus) = (false, false);
        }
    }

    pub fn set_log_words(&mut self, words: &str) {
        let Some(at) = self.log_at() else {
            return;
        };
        let stamp = self.stamp_of(&self.logs[at]);
        let open = &mut self.logs[at];
        open.stamp = (!words.is_empty()).then_some(stamp);
        words.clone_into(&mut open.words);
    }

    pub fn save_log(&mut self) {
        let (Some((campaign, index, at)), Some(open)) = (self.shown(), self.log()) else {
            return;
        };
        let item = &index.items[at];
        if !open.unsaved() {
            open.focus = true;
            return;
        }
        let open = open.clone();
        let words = open.words.trim();
        let line = match self.stamp_of(&open).words() {
            Some(stamp) => format!("{stamp}: {words}"),
            None => words.to_owned(),
        };
        let reminder = open.reminder();
        let labels = match reminder {
            Some(_) => (
                "Logged the outcome and cleared the reminder.".to_owned(),
                "Undo log and clear".to_owned(),
            ),
            None => (
                format!(
                    "Added to the Log for “{}”: {}",
                    item.entry.name,
                    crate::design::start_of(words, 60)
                ),
                "Undo add Log line".to_owned(),
            ),
        };
        let object = self.write(
            (&campaign, item),
            labels,
            Redo::retry(open.words.as_str()),
            |before| match reminder {
                Some(reminder) => reminder.record(before, &line),
                None => lines::add_log(before, &line),
            },
        );
        let Some(object) = object else {
            return;
        };
        self.logs.retain(|log| log.id != open.id);
        if let Some(from) = open.from {
            self.elsewhere.push((object, from));
            self.nav = Some(Nav::Show(from));
        }
    }

    pub fn discard_log(&mut self) {
        if let Some(at) = self.log_at() {
            self.discard_log_at(at);
        }
    }

    fn discard_log_at(&mut self, at: usize) {
        let mut log = self.logs.remove(at);
        if log.unsaved() {
            log.focus = true;
            let part = Part::Log(log.id).key();
            let object = object(log.campaign, log.note, &part);
            self.acts.discarded(object, "Log line", move |reader| {
                reader.put_log(log.clone());
                Ok(())
            });
        }
    }
}

/// Links, headings and passages.
impl Reader {
    pub fn follow(
        &mut self,
        index: &ContentIndex,
        to: &crate::lookup::card::Destination,
    ) -> Option<Nav> {
        use crate::lookup::card::Destination;
        match to {
            Destination::Pending(link) => self.follow(index, &link.resolve(index)),
            Destination::Object { id, path, heading } => {
                self.go(index.at_file(*id, path)?, heading.clone())
            }
            Destination::Several {
                files,
                words,
                heading,
            } => {
                self.choose_link(index, files, words, heading.clone());
                None
            }
            Destination::Nothing { words } => {
                let name = splat::content::links::LinkText::of(words).name;
                Some(Nav::Missing(name.to_owned()))
            }
            Destination::Timeline(id) => {
                self.asks.push(Ask::Event(id.clone()));
                None
            }
            Destination::Canvas(_) => {
                self.asks.push(Ask::Open(to.clone()));
                None
            }
        }
    }

    pub fn go(&mut self, at: usize, heading: Option<String>) -> Option<Nav> {
        self.many = None;
        self.show_passage(None, heading.map(Passage::Heading));
        Some(Nav::Item(at))
    }

    pub fn choose_link(
        &mut self,
        index: &ContentIndex,
        files: &[crate::lookup::NoteFile],
        words: &str,
        heading: Option<String>,
    ) {
        let found = |file: &crate::lookup::NoteFile| index.at_file(file.id(), file.path());
        let positions: Vec<_> = files.iter().filter_map(found).collect();
        self.many = (!positions.is_empty()).then(|| LinkChoice {
            id: crate::lookup::next_made(),
            positions,
            words: words.to_owned(),
            heading,
        });
    }

    pub fn link_choices(&self) -> &[usize] {
        self.many.as_ref().map_or(&[], |choice| &choice.positions)
    }

    pub fn choose_many(&mut self, index: &ContentIndex, id: u64, position: usize) -> Option<Nav> {
        let choice = self
            .many
            .take_if(|choice| choice.id == id && choice.positions.contains(&position))?;
        let target = choice.heading.map(Passage::Heading);
        self.show_passage(Some(index.items[position].entry.id), target);
        Some(Nav::Item(position))
    }

    pub fn show_passage(&mut self, document: Option<Uuid>, target: Option<Passage>) {
        self.passage = target.map(|target| (document, target));
    }
}

/// The run: a fight to start, and the form that adds the note to one.
impl Reader {
    pub fn title_facts(&self, item: &Item, index: &ContentIndex) -> TitleFacts {
        let (id, own) = (item.entry.id, self.campaign.is_some());
        let duplicate = index.duplicate_world.contains_key(&item.entry.path);
        let kind = if own && has_status_row(item, index) {
            type_label(&world_type(&item.entry))
        } else if duplicate {
            crate::library::presentation::subtitle(&item.entry)
        } else {
            item.subtitle.clone()
        };
        let path = (self.compact && own && duplicate).then(|| format!(" · {}", item.entry.path));
        let here = self.in_run.contains_key(&id) || self.join_form(id).is_some();
        let offers = self.sides.is_some() || !self.beside_editor;
        let fight = offers.then(|| start_fight(item, index)).flatten();
        TitleFacts {
            title: index.reader_title(item).to_owned(),
            kind_line: format!("{kind} · {}{}", item.owner, path.unwrap_or_default()),
            add_log: self.can_log(item, index),
            fight: fight.filter(|fight| self.sides.is_none() || fight.npc.is_none() || !here),
        }
    }

    /// Adds what is shown to the open fight. The answer is the fight to start when none is open.
    pub fn press_fight(&mut self) -> Option<StartFight> {
        let (_, index, at) = self.shown()?;
        let item = &index.items[at];
        let fight = self.title_facts(item, &index).fight?;
        if self.sides.is_none() {
            return Some(fight);
        }
        if let Some(add) = fight.addition(item.entry.id) {
            self.asks.push(Ask::AddToFight(add));
        } else {
            self.adding = Some(self.new_join(item, &index));
        }
        None
    }

    fn new_join(&self, item: &Item, index: &ContentIndex) -> Adding {
        let sides = self.sides.as_deref().unwrap_or_default();
        let enemies = "enemies".to_owned();
        Adding {
            run: self.run_owner,
            entry: item.entry.id,
            open_search: true,
            stat_block: index
                .world_target(&item.entry, "creature")
                .map(|at| index.items[at].entry.id),
            save: true,
            side: if sides.is_empty() || sides.contains(&enemies) {
                enemies
            } else {
                sides[0].clone()
            },
            initiative: String::new(),
        }
    }

    pub fn join_form(&self, id: Uuid) -> Option<&Adding> {
        self.sides.as_ref()?;
        self.adding
            .as_ref()
            .filter(|form| form.run == self.run_owner && form.entry == id)
    }

    /// Whether the form can save the chosen stat block in the note.
    pub fn join_saves(&self, item: &Item) -> bool {
        self.campaign.is_some() && item.is_private() && creature(&item.entry).is_none()
    }

    pub fn press_join(&mut self) {
        let Some((_, index, at)) = self.shown() else {
            return;
        };
        let item = &index.items[at];
        let Some(form) = self.join_form(item.entry.id).cloned() else {
            return;
        };
        let (Some(stat), Ok(total)) = (form.stat_block, form.total()) else {
            return;
        };
        let at = match index.one_file(stat) {
            Ok(at) => at,
            Err(why) => return self.acts.refuse(why),
        };
        let stat = &index.items[at].entry;
        if form.save && self.join_saves(item) {
            if let Err(why) =
                self.change("creature", Some(picked_link(&index, at, false)), None, None)
            {
                self.acts.refuse(format!("{why} To add without saving, clear “Save this as their stat block” and try again."));
                return;
            }
            if let Some(form) = &mut self.adding {
                form.save = false;
            }
        }
        self.asks.push(Ask::Join(Join {
            run: form.run,
            group: npc_group(&item.entry, stat, &form.side),
            total,
        }));
    }

    pub fn has_pending_join(&self, campaign: Uuid, run: Uuid) -> bool {
        self.adding
            .as_ref()
            .is_some_and(|form| form.run == Some((campaign, run)))
    }

    pub fn adopt_run_file(&mut self, campaign: Uuid, previous: Uuid, current: Uuid) {
        let form = self.adding.as_mut().map(|form| &mut form.run);
        for run in form.into_iter().chain([&mut self.run_owner]) {
            if *run == Some((campaign, previous)) {
                *run = Some((campaign, current));
            }
        }
    }
}

/// The values that say who or what this is, before the others.
const FIRST_VALUES: [&str; 11] = [
    "category",
    "occupation",
    "species",
    "pronouns",
    "status",
    "when",
    "until",
    "in",
    "part_of",
    "role",
    "disposition",
];

/// What the note's body shows.
impl Reader {
    /// What the note's words say of themselves, read once for each index.
    pub fn facts(&mut self, item: &Item, index: &ContentIndex) -> Arc<NoteFacts> {
        let entry = &item.entry;
        let key = (entry.id, index.generation());
        if let Some((_, facts)) = self.facts.as_ref().filter(|(kept, _)| *kept == key) {
            return facts.clone();
        }
        let warnings = index
            .errors_for(&entry.path)
            .cloned()
            .chain(index.place_loop_words(entry.id))
            .chain(super::date_warning(entry))
            .collect();
        let unflagged = (!entry.flags.is_empty()).then(|| {
            let mut entry = entry.clone();
            entry.flags.clear();
            Arc::new(crate::design::memo::Revised::new(entry))
        });
        let sections = crate::library::presentation::reading_sections(&entry.body, &entry.name);
        let facts = Arc::new(NoteFacts {
            warnings,
            unflagged,
            has_prose: !sections.is_empty(),
        });
        self.facts = Some((key, facts.clone()));
        facts
    }

    pub fn value_rows(&self, item: &Item, index: &ContentIndex) -> Vec<ValueRow> {
        self.value_rows_of(item, index, |_| true)
    }

    /// The rows of the wanted keys. The links of the others are not resolved.
    pub fn value_rows_of(
        &self,
        item: &Item,
        index: &ContentIndex,
        wanted: impl Fn(&str) -> bool,
    ) -> Vec<ValueRow> {
        let entry = &item.entry;
        let definition = world_type(entry).definition();
        let editable = edit::editable(item, index);
        let offered = |key| {
            editable
                && definition
                    .map_or_else(|| WorldDefinition::common(key), |kind| kind.suggests(key))
        };
        let joining = self.join_form(entry.id).is_some();
        let links = std::iter::once("creature").chain(CREATION_FIELDS.iter().copied());
        let fields = InlineField::ALL.iter().map(|field| field.key());
        let others = links
            .chain(fields)
            .filter(|key| !FIRST_VALUES.contains(key));
        let rows = FIRST_VALUES.iter().copied().chain(others);
        let rows = rows.filter(|key| wanted(key)).filter_map(|key| {
            let field = InlineField::of_key(key);
            let blocked = details::unread(entry, key);
            let value = match field {
                _ if blocked.is_some() => ValueShown::NotRead,
                None => linked_value(item, index, key),
                Some(field) => {
                    let words = match field {
                        InlineField::Status if stories::is_story(item) => stories::group(item).1,
                        InlineField::Status => super::status_words(entry),
                        _ => field.read(entry),
                    };
                    match words.trim().is_empty() {
                        true => ValueShown::NotSet,
                        false if field == InlineField::Relationships => {
                            ValueShown::Relationships(details::relationships(entry, index))
                        }
                        false => ValueShown::Words(words),
                    }
                }
            };
            let set = value != ValueShown::NotSet;
            let shows = match key {
                "status" => has_status_row(item, index),
                "creature" if joining => set,
                _ => set || offered(key),
            };
            let open = field.is_some_and(|field| self.field_at(entry.id, field).is_some());
            (shows || open).then(|| ValueRow {
                key,
                label: field_label(key, item),
                value,
                blocked,
            })
        });
        rows.collect()
    }
}

/// The path and the shared ID are different ways to reach a note.
pub fn separations(item: &Item, index: &ContentIndex) -> Vec<(DuplicateCopy, String, String)> {
    let Some(copies) = index.duplicate_copies(item) else {
        return Vec::new();
    };
    if copies[0].needs_library() {
        return Vec::new();
    }
    let mut choices = Vec::new();
    for (at, copy) in copies
        .iter()
        .enumerate()
        .filter(|(_, copy)| copy.kind() == "world")
    {
        let help = match copies {
            [a, b] => {
                let other = if a.path() == copy.path() { b } else { a };
                index
                    .repair_users(copy.id())
                    .consequence(other.path(), other.kind(), at == 0)
            }
            _ => remaining_copies(copies.len()),
        };
        let label = format!("Make {} a separate note", copy.short_path());
        choices.push((copy.clone(), label, help));
    }
    choices
}

fn linked_name(index: &ContentIndex, key: &str, at: usize) -> String {
    if key == "creature" {
        index.items[at].name_with_file()
    } else {
        index.shown_name(at)
    }
}

pub fn linked_value(item: &Item, index: &ContentIndex, key: &str) -> ValueShown {
    let entry = &item.entry;
    let name = |value| link_name(value, field_label(key, item));
    if is_link_list(key) {
        let links = link_values(entry, key).iter().map(|value| {
            let target = index.world_value_target(value);
            let shown = target.map(|at| index.shown_name(at));
            (shown.unwrap_or_else(|| name(value)), target)
        });
        let links: Vec<_> = links.collect();
        return match links.is_empty() {
            true => ValueShown::NotSet,
            false => ValueShown::Groups(links),
        };
    }
    let Some(value) = reader_field(entry, key) else {
        return ValueShown::NotSet;
    };
    let place = key == "in" && !index.duplicate_world.contains_key(&entry.path);
    let (target, choices) = match place {
        true => (
            index.place_of(entry.id),
            index.place_choices(entry.id).len(),
        ),
        false => (index.world_value_target(value), 0),
    };
    match target {
        Some(at) => ValueShown::Link(at, linked_name(index, key, at)),
        None if choices > 0 => {
            ValueShown::PlaceChoices(format!("{} · {choices} matches", name(value)))
        }
        None if place && only_text(entry, key, index) => ValueShown::Words(name(value)),
        None => ValueShown::Missing(name(value)),
    }
}

pub fn accepts_members(item: &Item, index: &ContentIndex) -> bool {
    edit::editable(item, index) && is_group(&world_type(&item.entry))
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
