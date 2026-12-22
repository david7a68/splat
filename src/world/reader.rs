//! One reader of World notes: the note it shows, its open fields and Log lines, and each act on
//! the note. The World page, Lookup and a canvas have one each.
use super::{
    file_fault::read_note,
    files::{Target, Watch},
    *,
};
use crate::{
    design::Acts, file_act::WriteUndo, lookup::Changed, note_draft::SaveDeadline,
    roll_table::TableAct,
};
use std::time::Instant;

pub enum Nav {
    Item(usize),
    Missing(String),
    Show(Uuid),
}

/// A written change of one note, with the notes made for its new links.
#[derive(Clone)]
pub struct Change {
    pub campaign: Uuid,
    pub path: String,
    pub undo: WriteUndo,
    pub word: String,
    pub label: String,
    pub created: Vec<MadeNote>,
}

impl Change {
    pub fn undo(&self, texts: &texts::Texts, campaign: &Campaign) -> Result<(), String> {
        if campaign.id != self.campaign {
            return Err("This change belongs to another campaign. Nothing was changed.".into());
        }
        if let (Some(id), _) = self.ids().filter(|(left, back)| left != back).unzip() {
            texts.guard_identity(campaign.id, id)?;
            crate::canvas::check_retired_id(&campaign.path, id)?;
        }
        for made in &self.created {
            made_unchanged(&campaign.path, made)?;
        }
        texts.undo_write(campaign, &self.path, &self.undo)?;
        for made in &self.created {
            made.act.undo()?;
            texts.file_written(&campaign.path.join(&made.relative));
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
    #[default]
    Idle,
    Waiting(SaveDeadline<Instant>),
    Failed(String),
    /// The file holds another value: its words, and the whole file when the value is unreadable.
    Conflict {
        theirs: String,
        unread: Option<String>,
    },
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct FieldDraft {
    #[serde(skip)]
    campaign: Uuid,
    #[serde(skip)]
    pub note: Uuid,
    pub field: InlineField,
    start: String,
    was_unread: bool,
    pub words: String,
    name: String,
    #[serde(skip)]
    pub state: FieldState,
    #[serde(skip)]
    accepted: Option<String>,
}

impl FieldDraft {
    pub fn dirty(&self) -> bool {
        self.words.trim() != self.start.trim()
            && (self.field.value(&self.words)).map_or(true, |value| {
                self.field.words(Some(&value)).trim() != self.start.trim()
            })
    }

    fn follow(&mut self, entry: &Entry) {
        self.start = self.field.read(entry);
        self.was_unread = self.field.unread(entry).is_some();
        self.words.clone_from(&self.start);
        self.state = FieldState::Idle;
    }
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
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
    #[serde(skip)]
    campaign: Uuid,
    #[serde(skip)]
    note: Uuid,
    name: String,
    words: String,
    #[serde(rename = "scene")]
    source: LogSource,
    stamp: Option<LogStamp>,
    from: Option<Uuid>,
    #[serde(skip)]
    moved: Option<stories::Reminder>,
    #[serde(skip)]
    select: bool,
    #[serde(skip)]
    focus: bool,
}

impl LogDraft {
    fn unsaved(&self) -> bool {
        !self.words.trim().is_empty()
    }
}

/// What the Log line editor shows.
pub struct LogView {
    pub more: bool,
    pub moved: bool,
    pub reminder: Option<String>,
    pub stamp: Option<String>,
    pub use_current: Option<String>,
    pub words: String,
    pub name: String,
    pub select: bool,
    pub focus: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Field(InlineField),
    Log,
    Text,
}

impl Part {
    pub fn key(self) -> &'static str {
        match self {
            Self::Field(field) => field.key(),
            Self::Log => "log",
            Self::Text => "text",
        }
    }
}

/// Unsaved words whose note is gone.
pub struct Waiting {
    pub note: Uuid,
    pub part: Part,
    pub message: String,
    pub words: String,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct Saved {
    fields: Vec<(Uuid, FieldDraft)>,
    logs: std::collections::BTreeMap<Uuid, LogDraft>,
    parked: Vec<(Uuid, LogDraft)>,
}

#[derive(Clone)]
pub struct Picker {
    pub key: &'static str,
    pub focus: bool,
    pub creation: Option<FieldCreation>,
}

/// A note to make for a link field, before the DM confirms it.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldCreation {
    pub name: String,
    pub kind: WorldType,
    pub place: Option<Uuid>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickAct {
    Match(usize),
    Remove(usize),
    Clear,
    Create(String, Option<Uuid>),
    CreateChosen,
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
}

pub struct ValueRow {
    pub key: &'static str,
    pub label: &'static str,
    pub value: ValueShown,
    pub blocked: Option<String>,
}

type RunId = (Uuid, Uuid);

/// The form that adds the shown note to a fight.
#[derive(Clone, Default)]
pub struct Adding {
    run: Option<RunId>,
    entry: Uuid,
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
    generation: u64,
    pub positions: Vec<usize>,
    pub words: String,
    heading: Option<String>,
}

pub struct TitleFacts {
    pub title: String,
    pub kind_line: String,
    pub add_log: bool,
    pub start: Option<StartFight>,
    pub add: Option<StartFight>,
}

pub struct Reader {
    pub acts: Acts<Reader>,
    watch: Watch,
    /// Results that another note shows too: the group of a new member, the source of a reminder.
    elsewhere: Vec<(String, Uuid)>,
    pub campaign: Option<Campaign>,
    pub index: Option<Arc<ContentIndex>>,
    pub reload: Changed,
    pub nav: Option<Nav>,
    texts: texts::Texts,
    draft_editor: splat_content::recovery::Editor,
    showing: Option<(Uuid, String)>,
    fields: Vec<FieldDraft>,
    focus_field: Option<InlineField>,
    logs: Vec<LogDraft>,
    links_from: Option<(Uuid, u64)>,
    pub picker: Option<Picker>,
    pub other_type: String,
    pub adding: Option<Adding>,
    pub many: Option<LinkChoice>,
    place_choices_open: bool,
    passage: Option<(Option<Uuid>, Passage)>,
    focus_text: Option<Uuid>,
    form_focused: bool,
    pub compact: bool,
    facts: Option<((Uuid, u64), Arc<NoteFacts>)>,
    pub join: Option<Join>,
    pub start_fight: Option<StartFight>,
    pub add_to_fight: Option<AddToFight>,
    pub run_owner: Option<RunId>,
    pub start_blocked: Option<&'static str>,
    pub beside_editor: bool,
    pub open_timeline: Option<String>,
    pub sides: Option<Vec<String>>,
    pub in_run: std::collections::BTreeMap<Uuid, (usize, Option<i64>)>,
    pub select_run: Option<usize>,
    pub played: Option<String>,
    pub played_id: Option<Uuid>,
    pub day: Option<u64>,
}

pub struct NoteFacts {
    pub warnings: Vec<String>,
    /// The note without its faults, for the parts that Splat can still read.
    pub unflagged: Option<Arc<crate::design::memo::Revised<Entry>>>,
    pub has_prose: bool,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for Reader {
    fn default() -> Self {
        texts::WorldNotes::default().reader()
    }
}

fn object(campaign: Uuid, note: Uuid, part: &str) -> String {
    format!("{campaign}/{note}/{part}")
}

const NOT_SHOWN: &str = "The note changed. Choose it again.";
const TAKEN: &str = "New unsaved words are here now. Save or discard them first.";

impl Reader {
    pub fn new(texts: texts::Texts) -> Self {
        Self {
            acts: Acts::default(),
            watch: Watch::default(),
            elsewhere: Vec::new(),
            campaign: None,
            index: None,
            reload: Changed::Nothing,
            nav: None,
            texts,
            draft_editor: Default::default(),
            showing: None,
            fields: Vec::new(),
            focus_field: None,
            logs: Vec::new(),
            links_from: None,
            picker: None,
            other_type: String::new(),
            adding: None,
            many: None,
            place_choices_open: false,
            passage: None,
            focus_text: None,
            form_focused: false,
            compact: false,
            facts: None,
            join: None,
            start_fight: None,
            add_to_fight: None,
            run_owner: None,
            start_blocked: None,
            beside_editor: false,
            open_timeline: None,
            sides: None,
            in_run: Default::default(),
            select_run: None,
            played: None,
            played_id: None,
            day: None,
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
        let index = index.filter(|index| index.campaign.as_ref() == campaign);
        let generation = |index: Option<&Arc<ContentIndex>>| index.map(|index| index.generation());
        let moved = generation(self.index.as_ref()) != generation(index);
        if self.campaign.as_ref() != campaign {
            self.campaign = campaign.cloned();
        }
        if moved {
            self.index = index.cloned();
        }
        if !moved && !written {
            return;
        }
        if let Some(index) = index {
            for draft in self.fields.iter_mut().filter(|draft| !draft.dirty()) {
                if let Some(at) = index.position(draft.note) {
                    draft.follow(&index.items[at].entry);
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
        let at = index.place(*id, path)?;
        Some((self.campaign.clone()?, index, at))
    }

    pub fn showing(&self) -> Option<Uuid> {
        self.showing.as_ref().map(|(id, _)| *id)
    }

    pub fn open_item(&mut self, item: &Item) {
        let id = item.entry.id;
        if self.showing() == Some(id) {
            self.showing = Some((id, item.entry.path.clone()));
            return;
        }
        self.drop_refusal();
        self.fields.retain(FieldDraft::dirty);
        self.logs.retain(|log| log.unsaved() || log.note == id);
        self.showing = Some((id, item.entry.path.clone()));
        self.focus_field = None;
        self.many = None;
        self.picker = None;
        self.other_type.clear();
        self.place_choices_open = false;
    }

    fn drop_refusal(&mut self) {
        let refusal = self.acts.newest_first().find(|act| Acts::is_refusal(act));
        if let Some(id) = refusal.map(|act| act.id) {
            self.acts.dismiss(id);
        }
    }

    pub fn error(&self) -> Option<&str> {
        self.acts
            .newest_first()
            .find(|act| Acts::is_refusal(act))
            .map(|act| act.words.as_str())
    }

    pub fn take_picker_refusal(&mut self) -> Option<String> {
        self.picker.as_ref()?;
        let words = self.error().map(str::to_owned);
        self.drop_refusal();
        words
    }

    /// Whether the reader shows the result of `object` beside the note `open`.
    pub fn shows_act(&self, object: &str, open: Option<Uuid>) -> bool {
        let mut parts = object.split('/');
        let (campaign, note, part) = (parts.next(), parts.next(), parts.next());
        let id = |words: Option<&str>| words.and_then(|words| Uuid::parse_str(words).ok());
        let (Some(campaign), Some(note)) = (id(campaign), id(note)) else {
            return false;
        };
        self.campaign.as_ref().is_some_and(|c| c.id == campaign)
            && (open == Some(note)
                || self
                    .elsewhere
                    .iter()
                    .any(|(other, on)| other == object && open == Some(*on))
                || (part != Some("")
                    && self
                        .index
                        .as_ref()
                        .is_some_and(|index| index.position(note).is_none())))
            && (part != Some("reload") || self.texts.reloaded(campaign, note))
    }

    pub fn clear(&mut self) {
        let old = std::mem::replace(self, Self::new(self.texts.clone()));
        *self = Self {
            acts: old.acts,
            watch: old.watch,
            elsewhere: old.elsewhere,
            campaign: old.campaign,
            index: old.index,
            reload: old.reload,
            draft_editor: old.draft_editor,
            fields: old.fields,
            logs: old.logs,
            compact: old.compact,
            ..Self::new(self.texts.clone())
        };
        self.fields.retain(FieldDraft::dirty);
    }

    pub fn recover(
        &mut self,
        drafts: &mut splat_content::recovery::Drafts,
        key: &'static str,
        campaign: Uuid,
    ) {
        let (claim, saved) = drafts.claim::<Saved>(&self.draft_editor, key);
        let saved = saved.unwrap_or_default();
        for (note, draft) in saved.fields {
            if self.field_at(note, draft.field).is_none() {
                self.fields.push(FieldDraft {
                    campaign,
                    note,
                    ..draft
                });
            }
        }
        for (note, log) in saved.logs.into_iter().chain(saved.parked) {
            let held = |held: &LogDraft| {
                held.note == note && held.words == log.words && held.source == log.source
            };
            if !self.logs.iter().any(held) {
                self.logs.push(LogDraft {
                    campaign,
                    note,
                    ..log
                });
            }
        }
        let here = |owner: Uuid| owner == campaign;
        let fields: Vec<_> = self
            .fields
            .iter()
            .filter(|draft| here(draft.campaign) && draft.dirty())
            .map(|draft| (draft.note, draft.clone()))
            .collect();
        let parked: Vec<_> = self
            .logs
            .iter()
            .filter(|log| here(log.campaign) && log.unsaved())
            .map(|log| (log.note, log.clone()))
            .collect();
        claim.changes(drafts, !fields.is_empty() || !parked.is_empty(), || Saved {
            fields,
            logs: Default::default(),
            parked,
        });
    }

    fn place(&self) -> texts::Place {
        if self.compact {
            texts::Place::Lookup
        } else {
            texts::Place::World
        }
    }

    /// Each field and Log line with unsaved words: its note, the note's name and the words.
    fn unsaved_words(&self) -> impl Iterator<Item = (Uuid, &str, &str)> {
        let fields = self.fields.iter().filter(|draft| draft.dirty());
        let logs = self.logs.iter().filter(|log| log.unsaved());
        fields
            .map(|draft| (draft.note, draft.name.as_str(), draft.words.as_str()))
            .chain(logs.map(|log| (log.note, log.name.as_str(), log.words.as_str())))
    }

    pub fn has_unsaved_edits(&self) -> bool {
        self.unsaved_words().next().is_some() || self.texts.any_unsaved()
    }

    pub fn unsaved(&self, id: Uuid) -> bool {
        self.unsaved_in(id, self.place())
    }

    pub fn unsaved_in(&self, id: Uuid, place: texts::Place) -> bool {
        self.unsaved_words().any(|(note, ..)| note == id) || self.texts.unsaved_at(id, place)
    }

    pub fn any_edit_in_reader(
        &self,
        place: texts::Place,
        mut found: impl FnMut(Uuid, &str) -> bool,
    ) -> bool {
        self.unsaved_words().any(|(id, name, _)| found(id, name))
            || self.texts.any_edit_in(place, found)
    }

    pub fn unsaved_edits_in(&self, place: texts::Place) -> Vec<(Uuid, String)> {
        let mut names = Vec::new();
        self.any_edit_in_reader(place, |id, name| {
            names.push((id, name.to_owned()));
            false
        });
        names.sort_by(|a, b| a.1.cmp(&b.1));
        names.dedup();
        names
    }

    /// The drafts here that may link a note, for a check before that note goes.
    pub fn draft_uses(&self) -> Vec<texts::DraftUse> {
        let adding = self.adding.iter().map(|form| (form.entry, "", ""));
        self.unsaved_words()
            .chain(adding)
            .map(|(id, _, words)| texts::DraftUse::of(self.index.as_deref(), Some(id), words))
            .collect()
    }

    pub fn takes_escape(&self) -> bool {
        self.picker.is_some() || self.form_focused
    }

    pub fn set_fields_focused(&mut self, focused: bool) {
        self.form_focused = focused;
    }

    /// The unsaved words of notes that are gone, or that cannot be written.
    pub fn waiting(&self) -> Vec<Waiting> {
        let (Some(campaign), Some(index)) = (&self.campaign, &self.index) else {
            return Vec::new();
        };
        let gone = |owner: Uuid, note| owner == campaign.id && index.position(note).is_none();
        let words = |name: &str, what: String, words: &str| {
            format!("“{name}” was deleted. {what}: “{}”", words.trim())
        };
        let mut waiting: Vec<_> = self
            .fields
            .iter()
            .filter(|draft| draft.dirty() && gone(draft.campaign, draft.note))
            .map(|draft| Waiting {
                note: draft.note,
                part: Part::Field(draft.field),
                message: words(
                    &draft.name,
                    format!("{} was not saved", draft.field.name()),
                    &draft.words,
                ),
                words: draft.words.clone(),
            })
            .collect();
        waiting.extend(
            self.logs
                .iter()
                .filter(|log| log.unsaved() && gone(log.campaign, log.note))
                .map(|log| Waiting {
                    note: log.note,
                    part: Part::Log,
                    message: words(&log.name, "The Log line was not added".into(), &log.words),
                    words: log.words.clone(),
                }),
        );
        let writable = |id: Uuid| {
            index
                .position(id)
                .is_some_and(|at| edit::editable_text(&index.items[at], index))
        };
        for (note, name, gone) in self.texts.waiting(campaign.id, self.place(), writable) {
            waiting.push(Waiting {
                note,
                part: Part::Text,
                message: if gone {
                    format!("The note for your unsaved text of {name} is gone from its folder. It was deleted or moved out of the campaign.")
                } else {
                    format!("Your unsaved text of {name} waits: its note changed on disk and cannot be written now. Copy the text, or repair the note.")
                },
                words: self.texts.words_of(campaign.id, note).unwrap_or_default(),
            });
        }
        waiting
    }

    pub fn discard_waiting(&mut self, note: Uuid, part: Part) {
        let Some(campaign) = self.campaign.as_ref().map(|campaign| campaign.id) else {
            return;
        };
        match part {
            Part::Field(field) => {
                if let Some(at) = self.field_at(note, field) {
                    self.discard_draft(at);
                }
            }
            Part::Log => self.discard_first_log(note),
            Part::Text => {
                let Some(discarded) = self.texts.discard(campaign, note) else {
                    return;
                };
                let name = discarded.name().to_owned();
                let held = RefCell::new(Some(discarded));
                self.discarded(object(campaign, note, "text"), &name, move |reader| {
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

    fn discarded(
        &mut self,
        object: String,
        name: &str,
        undo: impl Fn(&mut Self) -> Result<(), String> + 'static,
    ) {
        self.acts.done(
            object,
            format!("Discarded the draft of “{name}”."),
            format!("Undo discard of {name}"),
            undo,
        );
    }
}

/// Writes and their results.
impl Reader {
    fn record(&mut self, campaign: &Campaign, note: Uuid, change: Change) -> String {
        let object = object(campaign.id, note, "");
        let path = |relative: &str| campaign.path.join(relative);
        let made = change
            .created
            .iter()
            .map(|made| (path(&made.relative), made.text()));
        let files = std::iter::once((path(&change.path), change.undo.written())).chain(made);
        self.watch.keep(
            &object,
            files.map(|(path, text)| (path, Some(text.to_owned()))),
        );
        self.changed_files(&change);
        self.elsewhere.retain(|(other, _)| *other != object);
        self.acts.done(
            &object,
            change.word.clone(),
            change.label.clone(),
            move |reader| {
                let campaign = reader.campaign.clone().ok_or(NOT_SHOWN)?;
                if !change.created.is_empty() {
                    let index = reader.index.as_ref().ok_or(NOT_SHOWN)?;
                    let fresh = files::fresh(&reader.texts, index)?;
                    for made in &change.created {
                        let host = (change.path.as_str(), change.undo.replaced());
                        Target::made(made, &fresh)?.unused(
                            &campaign,
                            &fresh,
                            &reader.texts,
                            Some(host),
                            None,
                        )?;
                    }
                }
                change.undo(&reader.texts, &campaign)?;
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
        for made in &change.created {
            self.reload
                .add(Changed::note(change.campaign, &made.relative));
        }
    }

    /// Writes one file and keeps its result, or says why nothing was written.
    fn write(
        &mut self,
        (campaign, item): (&Campaign, &Item),
        (word, label): (String, String),
        patch: impl FnOnce(&str) -> Result<String, String>,
    ) -> Option<String> {
        let entry = &item.entry;
        let written = self
            .texts
            .write(campaign, &entry.path, entry.id, patch)
            .and_then(|written| written.change(campaign.id, &entry.path, word, label));
        match written {
            Ok(change) => Some(self.record(campaign, entry.id, change)),
            Err(why) => {
                self.acts.refuse(why);
                None
            }
        }
    }

    pub fn write_question(
        &self,
        campaign: &Campaign,
        item: &Item,
        (at, moved): (usize, bool),
        line: &str,
        answer: &str,
        done: bool,
    ) -> Result<(), String> {
        let entry = &item.entry;
        self.texts
            .write(campaign, &entry.path, entry.id, |before| {
                if moved && done && checks::unique_task(before, line) != Some(at) {
                    return Err(
                        "The question changed or appears more than once. Check the note.".into(),
                    );
                }
                checks::decide_file(before, at, line, answer, done).ok_or_else(|| {
                    format!(
                        "This question changed in {}. Nothing was written.",
                        entry.name
                    )
                })
            })
            .map(drop)
    }

    pub fn overwrite_text(&mut self, id: Uuid) {
        let Some(campaign) = self.campaign.clone() else {
            return;
        };
        match self.texts.overwrite(&campaign, id) {
            Ok(change) => drop(self.record(&campaign, id, change)),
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
                move |reader| {
                    reader.texts.undo_reload(campaign, id);
                    Ok(())
                },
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
        let links = if index.mentions_of(item.entry.id).is_empty() {
            ""
        } else {
            " Links that use the old name were not changed."
        };
        let word = format!("Name changed to {stem}.{links}");
        let labels = (word, "Undo change to Name".to_owned());
        self.write((&campaign, item), labels, |before| {
            let name = [("splat_name", Some(stem.to_owned().into()))];
            let after = crate::content_workspace::patch_fields(before, &name)?;
            Ok(crate::content_workspace::rename_first_heading(
                after,
                &item.entry.name,
                stem,
            ))
        });
    }

    /// Gives one of two files with one id its own id.
    pub fn separate(&mut self, copy: &DuplicateCopy) {
        let Some(campaign) = self.campaign.clone() else {
            return;
        };
        match new_identity(&self.texts, &campaign, copy) {
            Ok((change, id)) => {
                self.record(&campaign, id, change);
                self.nav = Some(Nav::Show(id));
            }
            Err(why) => self.acts.refuse(why),
        }
    }

    pub fn make_type(&mut self, kind: &WorldType) {
        let Some((campaign, index, at)) = self.shown() else {
            return;
        };
        match make_entry(&self.texts, &campaign, &index.items[at], kind) {
            Ok((id, change)) => {
                self.record(&campaign, id, change);
                self.other_type.clear();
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
        let object = self.write((&campaign, source), labels, |file| {
            let file = splat_content::normalise_line_endings(file);
            let (head, body) = edit::split_text(&file, name).ok_or("The note changed.")?;
            Ok(format!("{head}{}", patch(body)?))
        });
        self.elsewhere.extend(object.clone().zip(self.showing()));
        object.is_some()
    }

    /// Adds a person to the shown group, in the person's note.
    pub fn add_member(&mut self, person: Uuid) -> Result<(), String> {
        let (campaign, index, at) = self.shown().ok_or(NOT_SHOWN)?;
        let group = &index.items[at].entry;
        let member = &index.items[index.position(person).ok_or(NOT_SHOWN)?];
        if !accepts_members(&index.items[at], &index) {
            return Err(NOT_SHOWN.into());
        }
        let path = &member.entry.path;
        if !edit::editable(member, &index) || world_type(&member.entry) != WorldType::NPC {
            return Err(format!("Choose a campaign NPC. {path} is unavailable."));
        }
        let current = Entry::parse(&group.path, &read_note(&campaign.path, &group.path)?)?;
        if current.id != group.id
            || current.name != group.name
            || world_type(&current) != world_type(group)
        {
            return Err(format!("{} changed. Choose the group again.", group.path));
        }
        let stamp = self.log_as();
        let written = self.texts.write(&campaign, path, person, |now| {
            let entry = Entry::parse(path, now)?;
            if world_type(&entry) != WorldType::NPC || entry.name != member.entry.name {
                return Err(format!("{path} changed. Choose the member again."));
            }
            if let Some(unread) = fields::unread_groups(&entry) {
                return Err(format!("{path} · {}", unread.reason));
            }
            let mut groups = link_values(&entry, "part_of").to_vec();
            if groups
                .iter()
                .any(|value| index.world_value_target(value) == Some(at))
            {
                return Err(format!("{} is already a member.", entry.name));
            }
            groups.push(picked_link(&index, at, true));
            let value = Value::Sequence(groups);
            let set = set_value(
                &index,
                now,
                "part_of",
                &value,
                value.clone(),
                stamp.as_deref(),
            )?;
            set.after
                .ok_or_else(|| "This group is already in Part of.".into())
        })?;
        let word = format!("Added “{}” to “{}”.", member.entry.name, group.name);
        let change = written.change(campaign.id, path, word, "Undo add member".into())?;
        let object = self.record(&campaign, person, change);
        self.elsewhere.push((object, group.id));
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
                self.open_log(campaign.id, item.entry.id, &item.entry.name, roll.words());
                return;
            }
            TableAct::Mark(table) => table,
        };
        let taken = |key: &str| {
            let tables = &index.loot_sources().tables;
            tables.iter().any(|table| table.key == key)
        };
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
        self.write((&campaign, item), labels, |before| {
            let before = splat_content::normalise_line_endings(before);
            let (head, words) =
                edit::split_text(&before, &item.entry.name).ok_or(crate::roll_table::MARK_STALE)?;
            let marked = crate::roll_table::mark_table(words, &table)?;
            Ok(format!("{head}{marked}"))
        });
    }

    /// Writes a value of the shown note, with the new note that it links to.
    fn change(&mut self, key: &str, value: Value, plan: Option<PlannedNote>) -> bool {
        let Some((campaign, index, at)) = self.shown() else {
            return false;
        };
        let item = &index.items[at];
        let entry = &item.entry;
        let list = is_link_list(key);
        let label = field_label(key, item);
        let one = |value: &Value| match edit::value_target(&index, value) {
            Some(at) => index.shown_name(at),
            None => edit::value_name(&index, value, label),
        };
        let name = |value: &Value| match value.as_sequence() {
            Some(links) if links.is_empty() => None,
            Some(links) => Some(links.iter().map(one).collect::<Vec<_>>().join(", ")),
            None => (!empty_optional(value)).then(|| one(value)),
        };
        let stamp = self.log_as();
        let texts = self.texts.clone();
        let (mut word, mut made) = (String::new(), Vec::new());
        let written = texts.write(&campaign, &entry.path, entry.id, |now| {
            let mut value = value;
            if list {
                let disk = Entry::parse(&entry.path, now)?;
                if key == "part_of"
                    && let Some(unread) = fields::unread_groups(&disk)
                {
                    return Err(unread.reason);
                }
                let wanted = value.as_sequence().map_or(&[][..], Vec::as_slice);
                let (seen, disk) = (link_values(entry, key), link_values(&disk, key));
                value = Value::Sequence(merge_groups(&index, seen, wanted, disk));
            }
            let stored = edit::stored_value(&index, value.clone());
            let set = set_value(&index, now, key, &value, stored, stamp.as_deref())?;
            if let Some(plan) = plan {
                if set.unread || (!list && set.before.as_ref() != reader_field(entry, key)) {
                    return Err(crate::library::NOTE_CHANGED.as_str().into());
                }
                if set.after.is_none() {
                    return Err(format!(
                        "{} already holds that value. Nothing was made.",
                        entry.path
                    ));
                }
                made.push(plan.make(&texts, &campaign)?);
            }
            word = change_words(
                label,
                set.before.as_ref().and_then(name).as_deref(),
                name(&value).as_deref(),
            );
            Ok(set.after.unwrap_or_else(|| now.to_owned()))
        });
        let written = match written {
            Ok(written) if !written.changed() => {
                self.picker = None;
                self.place_choices_open = false;
                return true;
            }
            written => written.and_then(|written| {
                written.change(
                    campaign.id,
                    &entry.path,
                    word,
                    format!("Undo change to {label}"),
                )
            }),
        };
        match written {
            Ok(mut change) => {
                change.created = made;
                self.record(&campaign, entry.id, change);
                self.picker = None;
                self.place_choices_open = false;
                true
            }
            Err(mut why) => {
                for made in made {
                    if let Err(stays) = unmake(&campaign, &made, &texts) {
                        let stays = stays.reason();
                        why = format!("{why} {} was made and stays. {stays}", made.relative);
                    }
                }
                self.acts.refuse(why);
                false
            }
        }
    }
}

/// The link fields: the value picker and a note made for a link.
impl Reader {
    pub fn press_change(&mut self, key: &'static str) {
        let Some((campaign, index, at)) = self.shown() else {
            return;
        };
        let entry = &index.items[at].entry;
        let Some(field) = InlineField::of_key(key) else {
            if unread_field(entry, key).is_none() {
                self.picker = Some(Picker {
                    key,
                    focus: true,
                    creation: None,
                });
            }
            return;
        };
        if field != InlineField::Status && field.unread(entry).is_some() {
            return;
        }
        self.picker = None;
        self.focus_field = Some(field);
        if self.field_at(entry.id, field).is_none() {
            let mut draft = FieldDraft {
                campaign: campaign.id,
                note: entry.id,
                field,
                start: String::new(),
                was_unread: false,
                words: String::new(),
                name: entry.name.clone(),
                state: FieldState::Idle,
                accepted: None,
            };
            draft.follow(entry);
            self.fields.push(draft);
        }
    }

    pub fn escape(&mut self) -> bool {
        self.picker.take().is_some()
    }

    pub fn place_chooser_open(&self, item: &Item, index: &ContentIndex) -> bool {
        let id = item.entry.id;
        self.place_choices_open
            && self.showing() == Some(id)
            && index.place_of(id).is_none()
            && !index.place_choices(id).is_empty()
    }

    pub fn toggle_place_choices(&mut self) {
        self.place_choices_open = !self.place_choices_open;
    }

    pub fn choose_place(&mut self, at: usize) {
        if let Some((_, index, _)) = self.shown() {
            let path = index.items[at].entry.path.trim_end_matches(".md");
            self.change("in", format!("[[{path}]]").into(), None);
        }
    }

    pub fn preview_creation(&mut self, name: &str, place: Option<Uuid>) {
        if let Some(picker) = &mut self.picker {
            picker.creation = FieldCreation::of(picker.key, name, place);
        }
    }

    fn picked_links<'a>(&self, item: &'a Item) -> &'a [Value] {
        self.picker
            .as_ref()
            .filter(|picker| is_link_list(picker.key))
            .map_or(&[], |picker| link_values(&item.entry, picker.key))
    }

    pub fn picker_leave_out(&self, item: &Item, index: &ContentIndex) -> Vec<Uuid> {
        let linked = self
            .picked_links(item)
            .iter()
            .filter_map(|value| index.world_value_target(value))
            .map(|at| index.items[at].entry.id);
        std::iter::once(item.entry.id).chain(linked).collect()
    }

    pub fn picker_removes(&self, item: &Item, index: &ContentIndex) -> Vec<String> {
        self.picked_links(item)
            .iter()
            .map(|link| {
                let shared = index
                    .world_value_target(link)
                    .filter(|&at| index.shares_name(at));
                let name =
                    shared.map_or_else(|| link_name(link, "note"), |at| index.shown_name(at));
                format!("Remove {name}")
            })
            .collect()
    }

    pub fn pick(&mut self, act: PickAct) {
        let Some((_, index, at)) = self.shown() else {
            return;
        };
        let item = &index.items[at];
        let Some(picker) = self.picker.clone() else {
            return;
        };
        let (key, list) = (picker.key, is_link_list(picker.key));
        let mut links = self.picked_links(item).to_vec();
        let creation = match act {
            PickAct::Match(at) if list => {
                links.push(picked_link(&index, at, true));
                None
            }
            PickAct::Match(at) => {
                self.change(key, picked_link(&index, at, false), None);
                return;
            }
            PickAct::Remove(at) if at < links.len() => {
                links.remove(at);
                None
            }
            PickAct::Remove(_) => return,
            PickAct::Clear => {
                links.clear();
                None
            }
            PickAct::Create(name, place) => match FieldCreation::of(key, &name, place) {
                Some(creation) => Some(creation),
                None => return,
            },
            PickAct::CreateChosen => match picker.creation {
                Some(creation) => Some(creation),
                None => return,
            },
        };
        let Some(creation) = creation else {
            let value = if list {
                Value::Sequence(links)
            } else {
                Value::Null
            };
            self.change(key, value, None);
            return;
        };
        match self.plan_creation(key, &creation) {
            Ok((link, plan)) => {
                let value = if list {
                    links.push(link);
                    Value::Sequence(links)
                } else {
                    link
                };
                self.change(key, value, Some(plan));
            }
            Err(why) => self.acts.refuse(why),
        }
    }

    fn plan_creation(
        &self,
        key: &str,
        creation: &FieldCreation,
    ) -> Result<(Value, PlannedNote), String> {
        let (campaign, index, at) = self.shown().ok_or(NOT_SHOWN)?;
        let mut above = creation.place.filter(|_| key == "in");
        while let Some(id) = above {
            if id == index.items[at].entry.id || index.in_place_loop(id) {
                return Err("This would create a place loop. Choose another place.".into());
            }
            above = index.place_of(id).map(|at| index.items[at].entry.id);
        }
        let place = creation
            .place
            .map(|parent| {
                SuggestedPlace::picked(&index, parent)
                    .and_then(|place| place.checked_link(&campaign, &index))
                    .ok_or("The place changed. Choose a place again.")
            })
            .transpose()?;
        PlannedNote::of(&campaign, &index, &creation.name, &creation.kind, place)
    }
}

impl FieldCreation {
    fn of(key: &str, name: &str, place: Option<Uuid>) -> Option<Self> {
        let kind = field_creation(key)?.kind();
        let name = name.trim().to_owned();
        (!name.is_empty()).then_some(Self { name, kind, place })
    }
}

/// The text fields.
impl Reader {
    fn field_at(&self, note: Uuid, field: InlineField) -> Option<usize> {
        self.fields
            .iter()
            .position(|draft| draft.note == note && draft.field == field)
    }

    pub fn field(&self, field: InlineField) -> Option<&FieldDraft> {
        Some(&self.fields[self.field_at(self.showing()?, field)?])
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

    pub fn field_error(&self, field: InlineField) -> Option<String> {
        field.value(self.field_words(field)?).err()
    }

    pub fn take_field_focus(&mut self, field: InlineField) -> bool {
        self.focus_field.take_if(|key| *key == field).is_some()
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
    }

    pub fn set_field_text(&mut self, field: InlineField, words: &str) {
        let at = self.showing().and_then(|id| self.field_at(id, field));
        let Some(draft) = at.map(|at| &mut self.fields[at]) else {
            return;
        };
        if draft.words == words {
            return;
        }
        words.clone_into(&mut draft.words);
        let previous = match &draft.state {
            FieldState::Conflict { .. } => return,
            FieldState::Waiting(deadline) => Some(*deadline),
            _ => None,
        };
        draft.state = if draft.dirty() && field.autosaves() {
            FieldState::Waiting(SaveDeadline::edited(previous, Instant::now()))
        } else {
            FieldState::Idle
        };
    }

    fn focus_next(&mut self, after: InlineField) {
        self.focus_field = self
            .open_fields()
            .min_by_key(|&field| (field <= after, field));
    }

    /// Escape and Discard: a clean field closes, a changed one leaves an Undo.
    pub fn close_field(&mut self, field: InlineField) {
        if let Some(at) = self.showing().and_then(|id| self.field_at(id, field)) {
            if self.fields[at].dirty() {
                self.discard_draft(at);
            } else {
                self.fields.remove(at);
            }
            self.focus_next(field);
        }
    }

    fn discard_draft(&mut self, at: usize) {
        let draft = self.fields.remove(at);
        let name = self.field_name(&draft);
        self.discarded(draft.object(), name, move |reader| reader.put_back(&draft));
    }

    fn field_name(&self, draft: &FieldDraft) -> &'static str {
        self.index
            .as_ref()
            .and_then(|index| Some(&index.items[index.position(draft.note)?]))
            .map_or(draft.field.name(), |item| draft.field.label(item))
    }

    fn put_back(&mut self, draft: &FieldDraft) -> Result<(), String> {
        if let Some(at) = self.field_at(draft.note, draft.field) {
            if self.fields[at].dirty() {
                return Err(TAKEN.into());
            }
            self.fields.remove(at);
        }
        self.focus_field = Some(draft.field);
        self.fields.push(draft.clone());
        Ok(())
    }

    /// Takes the file's value in place of the DM's words, with an Undo.
    pub fn reload_field(&mut self, field: InlineField) {
        let Some(at) = self.showing().and_then(|id| self.field_at(id, field)) else {
            return;
        };
        let draft = self.fields[at].clone();
        let FieldState::Conflict { theirs, unread } = &draft.state else {
            return;
        };
        if unread.is_some() {
            self.fields.remove(at);
        } else {
            self.fields[at] = FieldDraft {
                start: theirs.clone(),
                words: theirs.clone(),
                state: FieldState::Idle,
                ..draft.clone()
            };
        }
        let name = self.field_name(&draft);
        self.acts.done(
            draft.object(),
            format!("Reloaded {name} from the note."),
            format!("Undo reload {name}"),
            move |reader| reader.put_back(&draft),
        );
    }

    pub fn overwrite_field(&mut self, field: InlineField) {
        let Some(at) = self.showing().and_then(|id| self.field_at(id, field)) else {
            return;
        };
        let draft = &mut self.fields[at];
        if let FieldState::Conflict { theirs, unread } = std::mem::take(&mut draft.state) {
            draft.start = theirs;
            draft.accepted = unread;
            self.commit_field(at, false);
        }
    }

    /// Enter and Save.
    pub fn save_field(&mut self, field: InlineField) {
        let Some(at) = self.showing().and_then(|id| self.field_at(id, field)) else {
            return;
        };
        if !self.fields[at].dirty() {
            self.close_field(field);
        } else if self.commit_field(at, false) {
            self.focus_next(field);
        }
    }

    pub fn next_field_save(&self) -> Option<Instant> {
        self.fields
            .iter()
            .filter_map(|draft| match draft.state {
                FieldState::Waiting(deadline) => Some(deadline.due),
                _ => None,
            })
            .min()
    }

    pub fn save_fields_due(&mut self, now: Instant) {
        let Some(campaign) = self.campaign.as_ref().map(|campaign| campaign.id) else {
            return;
        };
        let mut at = 0;
        while at < self.fields.len() {
            let draft = &mut self.fields[at];
            let due = matches!(draft.state, FieldState::Waiting(deadline) if deadline.due <= now);
            at += 1;
            if due && draft.campaign == campaign {
                draft.state = FieldState::Idle;
                if self.played.is_none() || !logged_in_play(draft.field.key()) {
                    let count = self.fields.len();
                    self.commit_field(at - 1, true);
                    at -= count - self.fields.len();
                }
            }
        }
    }

    fn commit_field(&mut self, at: usize, timer: bool) -> bool {
        let (Some(campaign), Some(index)) = (self.campaign.clone(), self.index.clone()) else {
            return false;
        };
        let draft = self.fields[at].clone();
        let (field, key) = (draft.field, draft.field.key());
        let Some(item) = index.position(draft.note).map(|at| &index.items[at]) else {
            return false;
        };
        let Ok(value) = field.value(&draft.words) else {
            return false;
        };
        if !edit::editable(item, &index) || matches!(draft.state, FieldState::Conflict { .. }) {
            return false;
        }
        let entry = &item.entry;
        let saved = field.words(Some(&value));
        let label = field_label(key, item);
        let stamp = self.log_as();
        let (mut word, mut conflict) = (String::new(), None);
        let written = self.texts.write(&campaign, &entry.path, entry.id, |now| {
            let set = set_value(&index, now, key, &value, value.clone(), stamp.as_deref())?;
            let theirs = field.words(set.before.as_ref());
            let Some(after) = set.after else {
                return Ok(now.to_owned());
            };
            let accepted = draft.accepted.as_deref() == Some(now);
            if theirs.trim() != draft.start.trim()
                || (!accepted && (set.unread || draft.was_unread))
            {
                let unread = (set.unread || draft.was_unread).then(|| now.to_owned());
                conflict = Some(FieldState::Conflict { theirs, unread });
                return Ok(now.to_owned());
            }
            let words = |words: &str| {
                let words = words.trim().to_owned();
                (!words.is_empty()).then_some(words)
            };
            word = change_words(label, words(&theirs).as_deref(), words(&saved).as_deref());
            Ok(after)
        });
        let changed = match written {
            Err(why) => {
                self.fields[at].state = FieldState::Failed(why);
                return false;
            }
            Ok(written) if written.changed() => {
                let label = format!("Undo change to {label}");
                written.change(campaign.id, &entry.path, word, label).ok()
            }
            Ok(_) => None,
        };
        if let Some(conflict) = conflict {
            self.fields[at].state = conflict;
            return false;
        }
        if let Some(change) = changed {
            self.record(&campaign, entry.id, change);
        }
        self.acts.changed(draft.object());
        if timer && self.showing() == Some(draft.note) {
            self.fields[at] = FieldDraft {
                start: saved,
                was_unread: false,
                accepted: None,
                state: FieldState::Idle,
                ..draft
            };
        } else {
            self.fields.remove(at);
        }
        true
    }
}

impl FieldDraft {
    fn object(&self) -> String {
        object(self.campaign, self.note, self.field.key())
    }
}

/// The Log lines.
impl Reader {
    fn log_at(&self, note: Uuid) -> Option<usize> {
        self.logs.iter().position(|log| log.note == note)
    }

    fn log(&mut self) -> Option<&mut LogDraft> {
        let at = self.log_at(self.showing()?)?;
        Some(&mut self.logs[at])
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
            self.open_log(campaign.id, entry.id, &entry.name, "");
        }
    }

    pub fn open_log(&mut self, campaign: Uuid, note: Uuid, name: &str, words: &str) {
        self.open_scene_log((campaign, note), name, words, None);
    }

    pub fn open_scene_log(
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
        self.links_from = None;
        self.acts.changed(object(next.campaign, next.note, "log"));
        let same = |log: &LogDraft| {
            log.note == next.note
                && matches!((&log.source, &next.source), (LogSource::Reminder(a), LogSource::Reminder(b)) if a.same_prompt(b))
        };
        if let Some(at) = self.logs.iter().position(same) {
            next = self.logs.remove(at);
        } else if !next.words.is_empty() {
            next.stamp = Some(self.first_stamp(&next.source));
            next.select = true;
        }
        next.focus = true;
        self.put_log(next);
    }

    fn put_log(&mut self, log: LogDraft) {
        self.logs
            .retain(|other| other.note != log.note || other.unsaved());
        self.logs.insert(0, log);
    }

    pub fn next_log(&mut self) {
        if let Some(at) = self.showing().and_then(|id| self.log_at(id)) {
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
        LogStamp {
            session: self.played_id,
            link: self.played.clone(),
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

    fn stamp_of(&self, log: &LogDraft) -> Option<String> {
        let stamp = log.stamp.clone();
        stamp
            .unwrap_or_else(|| self.first_stamp(&log.source))
            .words()
    }

    pub fn relink_log_sessions(
        &mut self,
        campaign: Uuid,
        listing: u64,
        mut link: impl FnMut(Uuid) -> Option<String>,
    ) {
        if self.links_from == Some((campaign, listing)) {
            return;
        }
        self.links_from = Some((campaign, listing));
        for log in self.logs.iter_mut().filter(|log| log.campaign == campaign) {
            if let LogSource::Scene(scene) = &mut log.source
                && let Some(now) = link(scene.id)
            {
                scene.link = now;
            }
            if let Some(stamp) = &mut log.stamp
                && let Some(now) = stamp.session.and_then(&mut link)
            {
                stamp.link = Some(now);
            }
        }
    }

    pub fn log_view(&self, item: &Item, index: &ContentIndex) -> Option<LogView> {
        if !takes_log(item, index) {
            return None;
        }
        let mut lines = self.logs.iter().filter(|log| log.note == item.entry.id);
        let open = lines.next()?;
        let named = |stamp: &str| plain_named_links(stamp, index.session_names());
        let current = self.current_stamp();
        Some(LogView {
            more: lines.next().is_some(),
            moved: open.moved.is_some(),
            reminder: match &open.source {
                LogSource::Reminder(reminder) => Some(reminder.describe()),
                _ => None,
            },
            use_current: open
                .stamp
                .as_ref()
                .filter(|stamp| !matches!(open.source, LogSource::Scene(_)) && **stamp != current)
                .map(|_| match current.words() {
                    Some(stamp) => format!("Use {}", named(&stamp)),
                    None => "Remove session and day".to_owned(),
                }),
            stamp: self
                .stamp_of(open)
                .map(|stamp| format!("{}:", named(&stamp))),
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
        let source = self.log().map(|open| open.source.clone());
        let Some(first) = source.map(|source| self.first_stamp(&source)) else {
            return;
        };
        if let Some(open) = self.log() {
            open.stamp = (!words.is_empty()).then(|| open.stamp.take().unwrap_or(first));
            words.clone_into(&mut open.words);
        }
    }

    pub fn use_current_stamp(&mut self) {
        let now = self.current_stamp();
        if let Some(open) = self.log() {
            open.stamp = Some(now);
        }
    }

    pub fn reconnect_reminder(&mut self) {
        if let Some(open) = self.log()
            && let Some(moved) = open.moved.take()
        {
            open.source = LogSource::Reminder(moved);
            self.save_log();
        }
    }

    pub fn save_log(&mut self) {
        let Some((campaign, index, at)) = self.shown() else {
            return;
        };
        let item = &index.items[at];
        let Some(open) = self.log() else {
            return;
        };
        if !open.unsaved() {
            open.focus = true;
            return;
        }
        let open = open.clone();
        let words = open.words.trim();
        let line = match self.stamp_of(&open) {
            Some(stamp) => format!("{stamp}: {words}"),
            None => words.to_owned(),
        };
        let reminder = match &open.source {
            LogSource::Reminder(reminder) => Some(reminder),
            _ => None,
        };
        let labels = if reminder.is_some() {
            (
                "Logged the outcome and cleared the reminder.".to_owned(),
                "Undo log and clear".to_owned(),
            )
        } else {
            (
                format!("Added to the Log for “{}”.", item.entry.name),
                "Undo add Log line".to_owned(),
            )
        };
        let mut moved = None;
        let object = self.write((&campaign, item), labels, |before| match reminder {
            Some(reminder) => reminder.record(before, &line).inspect_err(|_| {
                moved = reminder.unique(before).filter(|cue| cue != reminder);
            }),
            None => lines::add_log(before, &line),
        });
        let Some(object) = object else {
            if let Some(open) = self.log() {
                open.moved = moved;
            }
            return;
        };
        if let Some(at) = self.log_at(item.entry.id) {
            self.logs.remove(at);
        }
        if let Some(from) = open.from {
            self.elsewhere.push((object, from));
            self.nav = Some(Nav::Show(from));
        }
    }

    pub fn discard_log(&mut self) {
        if let Some(id) = self.showing() {
            self.discard_first_log(id);
        }
    }

    fn discard_first_log(&mut self, note: Uuid) {
        let Some(at) = self.log_at(note) else {
            return;
        };
        let log = self.logs.remove(at);
        if log.unsaved() {
            let object = object(log.campaign, note, "log");
            self.discarded(object, "Log line", move |reader| {
                let focus = true;
                reader.put_log(LogDraft {
                    focus,
                    ..log.clone()
                });
                Ok(())
            });
        }
    }
}

/// Links, headings and passages.
impl Reader {
    pub fn follow(
        &mut self,
        from: &crate::lookup::NoteFile,
        index: &ContentIndex,
        target: &str,
    ) -> Option<Nav> {
        match index.resolve_link(target, Some(from)) {
            Go::Own(heading) => self.go(index.at_file(from.id(), from.path())?, heading),
            Go::Item(at, heading) => self.go(at, heading),
            Go::Many(positions, heading) => {
                self.choose_link(index, positions, target, heading);
                None
            }
            Go::Missing(words) => Some(Nav::Missing(words)),
            Go::Timeline(id) => {
                self.open_timeline = Some(id);
                None
            }
        }
    }

    pub fn follow_to(
        &mut self,
        index: &ContentIndex,
        to: &crate::lookup::card::Destination,
    ) -> Option<Nav> {
        use crate::lookup::card::Destination;
        match to {
            Destination::Pending(link) => self.follow_to(index, &link.resolve(index)),
            Destination::Object { id, path, heading } => {
                self.go(index.place(*id, path)?, heading.clone())
            }
            Destination::Several {
                files,
                words,
                heading,
            } => {
                self.offer_files(index, files, words, heading.clone());
                None
            }
            Destination::Nothing { words } => {
                let name = words.split(['|', '#']).next().unwrap_or(words);
                Some(Nav::Missing(name.trim().to_owned()))
            }
            Destination::Timeline(id) => {
                self.open_timeline = Some(id.clone());
                None
            }
        }
    }

    pub fn go_to(&mut self, at: usize) -> Option<Nav> {
        self.go(at, None)
    }

    fn go(&mut self, at: usize, heading: Option<String>) -> Option<Nav> {
        self.many = None;
        self.show_passage(None, heading.map(Passage::Heading));
        Some(Nav::Item(at))
    }

    pub fn choose_link(
        &mut self,
        index: &ContentIndex,
        positions: Vec<usize>,
        words: &str,
        heading: Option<String>,
    ) {
        self.many = (!positions.is_empty()).then(|| LinkChoice {
            generation: index.generation(),
            positions,
            words: words.to_owned(),
            heading,
        });
    }

    pub fn offer_files(
        &mut self,
        index: &ContentIndex,
        files: &[crate::lookup::NoteFile],
        words: &str,
        heading: Option<String>,
    ) {
        let positions = files
            .iter()
            .filter_map(|file| index.place(file.id(), file.path()))
            .collect();
        self.choose_link(index, positions, words, heading);
    }

    pub fn link_choices(&self) -> &[usize] {
        self.many.as_ref().map_or(&[], |choice| &choice.positions)
    }

    pub fn refresh_choice(&mut self, index: &ContentIndex) {
        self.many
            .take_if(|choice| choice.generation != index.generation());
    }

    pub fn choose_many(&mut self, index: &ContentIndex, position: usize) -> Option<Nav> {
        self.refresh_choice(index);
        let choice = self
            .many
            .take_if(|choice| choice.positions.contains(&position))?;
        let target = choice.heading.map(Passage::Heading);
        self.show_passage(Some(index.items[position].entry.id), target);
        Some(Nav::Item(position))
    }

    pub fn drop_choice(&mut self) {
        self.many = None;
    }

    pub fn show_heading(&mut self, heading: Option<String>) {
        self.show_passage(None, heading.map(Passage::Heading));
    }

    pub fn show_passage(&mut self, document: Option<Uuid>, target: Option<Passage>) {
        self.passage = target.map(|target| (document, target));
    }

    pub fn requested_passage(&self) -> Option<&Passage> {
        self.passage.as_ref().map(|(_, target)| target)
    }

    pub fn take_passage_for(&mut self, id: Uuid) -> Option<Passage> {
        self.passage
            .take_if(|(document, _)| document.is_none_or(|to| to == id))
            .map(|(_, target)| target)
    }

    pub fn focus_new_text(&mut self, id: Uuid) {
        self.focus_text = Some(id);
    }

    pub fn take_text_focus(&mut self, id: Uuid) -> bool {
        self.focus_text.take_if(|waiting| *waiting == id).is_some()
    }
}

/// The run: a fight to start, and the form that adds the note to one.
impl Reader {
    pub fn title_facts(&self, item: &Item, index: &ContentIndex) -> TitleFacts {
        let own = self.campaign.is_some();
        let duplicate = index.duplicate_world.contains_key(&item.entry.path);
        let kind = ReaderStatus::of(item, index, own).kind_words(item, duplicate);
        let id = item.entry.id;
        let fight = || start_fight(item, index);
        TitleFacts {
            title: item.reading().map_or_else(
                || index.name_of(item).to_owned(),
                |reading| reading.title.clone(),
            ),
            kind_line: if self.compact && own && duplicate {
                format!("{kind} · {} · {}", item.owner, item.entry.path)
            } else {
                format!("{kind} · {}", item.owner)
            },
            add_log: self.can_log(item, index),
            start: (self.sides.is_none() && !self.beside_editor)
                .then(fight)
                .flatten(),
            add: self.sides.as_ref().and_then(|_| fight()).filter(|fight| {
                !fight.npc || !(self.in_run.contains_key(&id) || self.join_form(id).is_some())
            }),
        }
    }

    pub fn press_fight(&mut self) {
        let Some((_, index, at)) = self.shown() else {
            return;
        };
        let item = &index.items[at];
        let facts = self.title_facts(item, &index);
        if self.start_blocked.is_none() {
            self.start_fight = facts.start;
        }
        if let Some(fight) = facts.add {
            self.add_to_fight = fight.addition(item.entry.id);
            if self.add_to_fight.is_none() {
                self.adding = Some(self.new_join(item, &index));
            }
        }
    }

    fn new_join(&self, item: &Item, index: &ContentIndex) -> Adding {
        let sides = self.sides.as_deref().unwrap_or_default();
        let enemies = "enemies".to_owned();
        Adding {
            run: self.run_owner,
            entry: item.entry.id,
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
        let stat = form.stat_block.and_then(|id| index.position(id));
        let (Some(stat), Ok(total)) = (stat, form.total()) else {
            return;
        };
        let stat = &index.items[stat].entry;
        if form.save && self.join_saves(item) {
            if !self.change("creature", stored_link(stat), None) {
                let why = self.error().unwrap_or_default().to_owned();
                self.acts.refuse(format!("{why} To add without saving, clear “Save this as their stat block” and try again."));
                return;
            }
            if let Some(form) = &mut self.adding {
                form.save = false;
            }
        }
        self.join = Some(Join {
            run: form.run,
            group: npc_group(&item.entry, stat, &form.side),
            total,
        });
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

    pub fn in_run_of(&self, id: Uuid) -> Option<(usize, Option<i64>)> {
        self.in_run.get(&id).copied()
    }
}

/// What the note's body shows.
impl Reader {
    /// What the note's words say of themselves, read once for each index.
    pub fn facts(&mut self, item: &Item, index: &ContentIndex) -> Arc<NoteFacts> {
        let entry = &item.entry;
        let key = (entry.id, index.generation());
        if let Some((_, facts)) = self.facts.as_ref().filter(|(kept, _)| *kept == key) {
            return facts.clone();
        }
        let prefix = format!("{}:", entry.path);
        let errors = index
            .errors
            .iter()
            .filter(|error| error.starts_with(&prefix));
        let warnings = errors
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
        field_rows(Some(self), item, index)
    }

    pub fn duplicate_rows(item: &Item, index: &ContentIndex) -> Vec<ValueRow> {
        field_rows(None, item, index)
    }
}

/// The note's unreadable properties: a short message and the whole one.
pub fn flag_words(entry: &Entry) -> Vec<(String, String)> {
    let words = |flag: &splat::content::layout::Flag| {
        (flag.short_message().to_owned(), flag.message.to_string())
    };
    entry.flags.iter().map(words).collect()
}

/// The buttons that give one of two files with one id its own id, first the one to choose.
pub fn separations(item: &Item, index: &ContentIndex) -> Vec<(DuplicateCopy, String, String)> {
    let mut copies = index
        .duplicate_copies(item)
        .map(<[_]>::to_vec)
        .unwrap_or_default();
    let file = |copy: &DuplicateCopy| copy.root().join(copy.path());
    let first = crate::content_workspace::duplicate_repair_path(copies.iter().map(file));
    copies.sort_by_key(|copy| Some(file(copy)) != first);
    let paths: Vec<_> = copies.iter().map(|copy| copy.path().to_owned()).collect();
    let consequence = |at: usize| match (at, paths.as_slice()) {
        (0, [_, other, ..]) => format!("Existing links keep {other}."),
        (_, [other, ..]) => format!("Existing links will then use {other}."),
        _ => String::new(),
    };
    copies
        .into_iter()
        .enumerate()
        .map(|(at, copy)| {
            let file = copy.path().rsplit('/').next().unwrap_or(copy.path());
            let label = format!("Make {file} a separate note");
            (copy, label, consequence(at))
        })
        .collect()
}

fn linked_value(
    item: &Item,
    index: &ContentIndex,
    key: &str,
    label: &str,
    use_cache: bool,
) -> ValueShown {
    let entry = &item.entry;
    if is_link_list(key) {
        let shown = |name: String, target: Option<usize>| {
            (target.map_or(name, |at| index.shown_name(at)), target)
        };
        return ValueShown::Groups(if use_cache && key == "part_of" {
            index
                .groups_of(entry)
                .iter()
                .map(|(name, target)| shown(name.to_string(), *target))
                .collect()
        } else {
            link_values(entry, key)
                .iter()
                .map(|value| shown(link_name(value, label), index.world_value_target(value)))
                .collect()
        });
    }
    let Some(value) = reader_field(entry, key) else {
        return ValueShown::NotSet;
    };
    let place = use_cache && key == "in";
    let target = if place {
        index.place_of(entry.id)
    } else {
        index.world_value_target(value)
    };
    let name = link_name(value, label);
    let choices = || index.place_choices(entry.id).len();
    match target {
        Some(at) => ValueShown::Link(at, index.shown_name(at)),
        None if place && choices() > 0 => {
            ValueShown::PlaceChoices(place_choices_words(&name, choices()))
        }
        None => ValueShown::Missing(name),
    }
}

fn field_rows(reader: Option<&Reader>, item: &Item, index: &ContentIndex) -> Vec<ValueRow> {
    let mut rows = Vec::new();
    let entry = &item.entry;
    let definition = world_type(entry).definition();
    let editable = reader.is_some() && edit::editable(item, index);
    let offered = |key| {
        editable
            && definition.map_or_else(|| WorldDefinition::common(key), |kind| kind.suggests(key))
    };
    let joining = reader.is_some_and(|reader| reader.join_form(entry.id).is_some());
    for key in std::iter::once("creature").chain(CREATION_FIELDS.iter().copied()) {
        let blocked = if key == "part_of" {
            fields::unread_groups(entry).map(|unread| unread.reason)
        } else {
            unread_field(entry, key).map(str::to_owned)
        };
        let label = field_label(key, item);
        let value = if blocked.is_some() {
            ValueShown::NotRead
        } else if reader_field(entry, key).is_none_or(is_empty_list) {
            if !offered(key) || (key == "creature" && joining) {
                continue;
            }
            ValueShown::NotSet
        } else {
            linked_value(item, index, key, label, reader.is_some())
        };
        rows.push(ValueRow {
            key,
            label,
            value,
            blocked,
        });
    }
    for &field in InlineField::ALL {
        let open = reader.is_some_and(|reader| reader.field_at(entry.id, field).is_some());
        let key = field.key();
        let unread = field.unread(entry).is_some();
        let words = field.read(entry);
        let empty = words.trim().is_empty();
        let status = field == InlineField::Status;
        let shows = if status {
            ReaderStatus::of(item, index, true) == ReaderStatus::Row
        } else {
            unread || !empty || offered(key)
        };
        if !open && !shows {
            continue;
        }
        rows.push(ValueRow {
            key,
            label: field.label(item),
            value: if unread {
                ValueShown::NotRead
            } else if status && stories::is_story(item) {
                ValueShown::Words(stories::group(item).1)
            } else if empty {
                ValueShown::NotSet
            } else {
                ValueShown::Words(words)
            },
            blocked: (!status && unread).then(|| {
                let what = match field {
                    InlineField::When | InlineField::Until => "date",
                    _ => "field",
                };
                format!("Correct the {what} in Obsidian first.")
            }),
        });
    }
    rows
}

pub fn accepts_members(item: &Item, index: &ContentIndex) -> bool {
    edit::editable(item, index)
        && matches!(world_type(&item.entry).as_str(), "organization" | "faction")
}
