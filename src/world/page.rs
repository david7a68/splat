//! The World page: one list of notes, and the pane beside it, which shows a note, a new note, a
//! generated NPC, a note to repair, or the questions and suggestions of the campaign.
use crate::{
    design::{self, Acts, icons},
    lookup::{Changed, ContentIndex, GeneratedCard, Lookup, WorldGroups},
    npc_generator::{OpenCard, Reroll},
    persistence::Campaign,
    world::{
        self, MadeNote, Nav, Passage, Reader, SuggestedPlace, WorldType,
        checks::{Checks, Found, ProblemPages, decide_file, reopening, unique_task},
        file_fault::{FileFault, read_note},
        files::{Files, SavedCard, Went},
        repair::{OpenError, Repair},
        texts::{AnswerSource, DraftUse},
    },
};
use splat::content::creature_filter::{Facet, Filter};
use splat_content::recovery::{Drafts, Editor, Kind};
use splat_content_ui::requests::Ask;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

pub use crate::world::UNSAVED_NPC;

pub const CHECK_ROWS: usize = 40;
pub const PROBLEMS_TITLE: &str = "Things to check";
pub const PROBLEMS_INTRO: &str = "These lists show notes with a date outside an event, a link to no note, no summary, no links, or a name or sentence on two notes. Choose a note to check it.";

/// The heading of a list group: its order, then its words.
pub type GroupKey = (u8, String);

fn places_key() -> GroupKey {
    (1, "Places".into())
}

fn unplaced_key() -> GroupKey {
    (2, "No place".into())
}

fn directory_key() -> GroupKey {
    (4, "Directory".into())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Reader,
    Canvases,
    Questions,
    Answer,
    Problems,
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Hash)]
pub enum Layout {
    #[default]
    Places,
    Types,
    Directory(Option<Scope>),
    Storylines,
    Reminders,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Scope {
    pub place: Uuid,
    pub nested: bool,
}

/// The sections of a note's connections, each with its own page of rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Connection {
    Linked,
    Relationships,
    Here,
    Residents,
    Members,
    History,
    From,
    Also,
}

type PassageVisit = Option<Arc<Jump>>;

#[derive(Debug, PartialEq)]
struct Jump {
    id: u64,
    target: Passage,
}

/// What the page shows. The history keeps copies of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub note: Option<Uuid>,
    pub view: View,
    pub layout: Layout,
    pub search: String,
    pub filter: Filter,
    pub resolved: bool,
    pub question_page: (usize, usize),
    pub question_search: String,
    pub connection_start: [usize; 8],
    list_visit: u64,
    passage: PassageVisit,
}

impl Place {
    pub fn title(&self, index: &ContentIndex) -> Option<String> {
        match self.view {
            View::Canvases => Some("Canvases".into()),
            View::Questions | View::Answer => Some("Questions".into()),
            View::Problems => Some(PROBLEMS_TITLE.into()),
            View::Reader => Some(index.shown_name(index.position(self.note?)?)),
        }
    }

    pub fn passage_detail(&self, index: &ContentIndex) -> Option<String> {
        if self.view != View::Reader {
            return None;
        }
        Some(match &self.passage.as_ref()?.target {
            Passage::Heading(words) => words.clone(),
            Passage::Match { line, column, .. } => format!("Line {line} · character {column}"),
            Passage::Section { index, words } => format!("Section {} · {words}", index + 1),
            Passage::Excerpt(source, term) => {
                let lines = &index.items[index.position(self.note?)?].lines;
                let at = lines.binary_search_by_key(&source.number, |line| line.source.number);
                let line = at.ok().map(|at| &lines[at]);
                let words = line.filter(|line| line.source == *source).map(|line| {
                    let words = line.snippet(term.as_slice(), crate::matching::MATCH_LINE_WIDTH);
                    format!(" · {words}")
                });
                format!("Line {}{}", source.number + 1, words.unwrap_or_default())
            }
        })
    }

    pub fn is(&self, other: &Self) -> bool {
        self.note == other.note
            && self.view == other.view
            && self.list_visit == other.list_visit
            && self.passage == other.passage
    }
}

/// How the DM left the list of one campaign.
#[derive(Default)]
struct ListView {
    layout: Layout,
    filter: Filter,
    searches: HashMap<Layout, (String, Filter)>,
    outline: Layout,
    stories: Option<Layout>,
    folded: BTreeSet<GroupKey>,
    closed_places: HashSet<Uuid>,
}

struct GroupsKept {
    layout: Layout,
    search: String,
    filter: Filter,
    generation: u64,
    can_name_note: bool,
    groups: Arc<WorldGroups>,
}

/// A note that the DM starts: a type from the New menu, or `note` with a type to choose.
pub struct NewForm {
    pub id: Uuid,
    pub kind: &'static str,
    pub name: String,
    pub note_type: String,
    pub place: Option<SuggestedPlace>,
    focus_name: bool,
}

impl NewForm {
    fn new(kind: &'static str, name: &str, place: Option<SuggestedPlace>) -> Self {
        Self {
            id: Uuid::new_v4(),
            kind,
            name: name.to_owned(),
            note_type: String::new(),
            place,
            focus_name: true,
        }
    }

    pub fn started(&self) -> bool {
        !self.name.is_empty()
            || !self.note_type.is_empty()
            || self.place.as_ref().is_some_and(|place| place.chosen)
    }

    pub fn world_type(&self) -> WorldType {
        WorldType::from_words(if self.kind == "note" {
            &self.note_type
        } else {
            self.kind
        })
    }

    pub fn label(&self) -> &str {
        match (self.name.trim(), self.note_type.trim()) {
            ("", "") => "New note",
            ("", kind) => kind,
            (name, _) => name,
        }
    }
}

/// A question to tick, answer or open again: its line in the note as the DM saw it.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Tick {
    campaign: Uuid,
    note: Uuid,
    at: usize,
    #[serde(skip)]
    moved: bool,
    line: String,
    pub answer: String,
    pub question: String,
    pub note_name: String,
}

impl Tick {
    pub fn reopening(&self) -> bool {
        reopening(&self.line)
    }

    fn object(&self) -> String {
        format!("{}/{}/{}:{}", self.campaign, self.note, self.at, self.line)
    }
}

pub struct AnswerDraft {
    pub id: Uuid,
    pub tick: Tick,
    /// Where the question is now, after a save that did not find it.
    pub moved: Option<usize>,
    _source: AnswerSource,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum SavedAnswers {
    One(Tick),
    All { answers: Vec<Tick> },
}

/// The answers that the DM wrote and did not save.
#[derive(Default)]
struct Answers {
    drafts: Vec<AnswerDraft>,
    selected: Option<Uuid>,
    /// The view to go back to, while the DM writes the selected answer.
    from: Option<View>,
}

impl Answers {
    fn position(&self, id: Uuid) -> Option<usize> {
        self.drafts.iter().position(|draft| draft.id == id)
    }

    fn current(&self) -> Option<&AnswerDraft> {
        Some(&self.drafts[self.position(self.selected?)?])
    }

    fn current_mut(&mut self) -> Option<&mut AnswerDraft> {
        let at = self.position(self.selected?)?;
        Some(&mut self.drafts[at])
    }

    fn matching(&self, note: Uuid, at: usize, line: &str) -> Option<&AnswerDraft> {
        let same = |draft: &&AnswerDraft| draft.tick.note == note && draft.tick.line == line;
        let mut drafts = self.drafts.iter().filter(same);
        let exact = drafts.clone().find(|draft| draft.tick.at == at);
        exact.or_else(|| drafts.next().filter(|_| drafts.next().is_none()))
    }

    fn remove(&mut self, id: Uuid) -> Option<AnswerDraft> {
        let draft = self.drafts.remove(self.position(id)?);
        self.selected = self.drafts.first().map(|draft| draft.id);
        Some(draft)
    }
}

/// Why a note cannot be read, until the DM tries again or the file changes.
pub struct Unread {
    pub fault: FileFault,
    generation: u64,
    again: bool,
}

pub enum Pane {
    Canvases,
    Repair,
    Unread,
    Creation,
    Checks(View),
    Note(usize),
    Empty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardAct {
    Save,
    Again,
    UndoReroll,
    Reroll(crate::npc_generator::Part),
    Discard,
}

/// The words of one list row.
pub struct ListRow {
    pub name: String,
    pub detail: String,
    /// The part of the detail that a search result keeps.
    pub kept: String,
}

pub struct WorldPage {
    pub reader: Reader,
    pub files: Files,
    pub acts: Acts<WorldPage>,
    pub at: Place,
    pub asks: Vec<Ask>,
    pub reload: Changed,
    pub problem_pages: ProblemPages,
    /// Counts the changes of folds, so that the list knows when to lay out its rows again.
    pub folds: u64,
    /// The note whose show took a filter away.
    pub widened: Option<String>,
    /// A deleted note that was open, until the list selects the row after it.
    pub deleted: Option<Uuid>,
    campaign: Option<Uuid>,
    draft_editor: Editor,
    forms: Vec<NewForm>,
    form: Option<Uuid>,
    repairs: Vec<Repair>,
    repair: Option<String>,
    repair_seen: u64,
    unread: Option<Unread>,
    card: Option<OpenCard<GeneratedCard>>,
    card_shown: bool,
    answers: Answers,
    ticks: Vec<Tick>,
    checks: Option<(u64, Arc<Checks>)>,
    /// Each note that cannot be read: its path, the cause and the whole words.
    broken: Vec<(String, String, String)>,
    groups: Option<GroupsKept>,
    lists: HashMap<Uuid, ListView>,
    reveal: Option<Uuid>,
    visits: world::passage::Visits<PassageVisit>,
}

#[cfg(test)]
impl Default for WorldPage {
    fn default() -> Self {
        Self::with_world_notes(&Default::default())
    }
}

impl WorldPage {
    pub fn with_world_notes(notes: &world::texts::WorldNotes) -> Self {
        Self {
            reader: notes.reader(),
            files: Files::new(notes.texts().clone()),
            acts: Default::default(),
            at: Default::default(),
            asks: Vec::new(),
            reload: Default::default(),
            problem_pages: Default::default(),
            folds: 0,
            widened: None,
            deleted: None,
            campaign: None,
            draft_editor: Default::default(),
            forms: Vec::new(),
            form: None,
            repairs: Vec::new(),
            repair: None,
            repair_seen: 0,
            unread: None,
            card: None,
            card_shown: false,
            answers: Default::default(),
            ticks: Vec::new(),
            checks: None,
            broken: Vec::new(),
            groups: None,
            lists: Default::default(),
            reveal: None,
            visits: Default::default(),
        }
    }

    pub fn recover(&mut self, drafts: &mut Drafts, campaign: &Campaign) {
        if drafts.campaign() != Some(campaign.id) {
            return;
        }
        self.follow_campaign(campaign.id);
        self.reader.recover(drafts, Kind::WORLD_READER, campaign.id);
        self.reader.texts().recover(drafts, campaign);

        let (claim, saved) = drafts.claim::<GeneratedCard>(&self.draft_editor, Kind::WORLD_NPC);
        if let Some(card) = saved.filter(|_| self.card.is_none()) {
            self.card = Some(OpenCard::new(GeneratedCard {
                campaign: campaign.id,
                ..card
            }));
        }
        claim.changes(drafts, self.card.is_some(), || {
            self.card.as_ref().map(OpenCard::current)
        });

        let (one, last) = drafts.claim::<SavedAnswers>(&self.draft_editor, Kind::WORLD_ANSWER);
        let (claim, saved) =
            drafts.claim::<Vec<Tick>>(&self.draft_editor, Kind::WORLD_ANSWERS_KEPT);
        let last = match last {
            Some(SavedAnswers::One(tick)) => vec![tick],
            Some(SavedAnswers::All { answers }) => answers,
            None => Vec::new(),
        };
        for tick in saved.into_iter().flatten().chain(last) {
            if tick.campaign == campaign.id
                && self
                    .answers
                    .matching(tick.note, tick.at, &tick.line)
                    .is_none()
            {
                self.keep_answer(tick);
            }
        }
        one.changes(drafts, false, || ());
        let answers = self.answers.drafts.iter().map(|draft| &draft.tick);
        let answers: Vec<_> = answers.filter(|tick| !tick.answer.is_empty()).collect();
        claim.changes(drafts, !answers.is_empty(), || answers);

        let (claim, saved) = drafts
            .claim::<BTreeMap<String, (String, String)>>(&self.draft_editor, Kind::WORLD_REPAIRS);
        for (path, words) in saved.into_iter().flatten() {
            if !self
                .repairs
                .iter()
                .any(|open| open.path == path && open.dirty())
            {
                self.repairs.retain(|open| open.path != path);
                self.repairs.push(Repair::from_draft(path, words));
            }
        }
        let repairs: BTreeMap<_, _> = self.repairs.iter().filter_map(Repair::snapshot).collect();
        claim.changes(drafts, !repairs.is_empty(), || repairs);
    }

    pub fn follow_campaign(&mut self, id: Uuid) {
        if self.campaign == Some(id) {
            return;
        }
        if let Some(old) = self.campaign.replace(id) {
            let view = self.lists.entry(old).or_default();
            (view.layout, view.filter) = (self.at.layout, std::mem::take(&mut self.at.filter));
        }
        let view = self.lists.entry(id).or_default();
        self.at = Place {
            layout: view.layout,
            filter: view.filter.clone(),
            ..Place::default()
        };
        self.widened = None;
        self.forms.clear();
        self.form = None;
        self.repairs.clear();
        self.repair = None;
        self.unread = None;
        self.card = None;
        self.card_shown = false;
        self.answers = Default::default();
        self.problem_pages = Default::default();
        self.reveal = None;
        self.reader.clear();
    }

    /// Follows the index of this frame.
    pub fn refresh(&mut self, index: &ContentIndex, campaign: &Campaign) {
        let generation = index.generation();
        if std::mem::replace(&mut self.repair_seen, generation) != generation
            && let Some(repair) = self.open_repair_mut()
        {
            repair.follow_disk(campaign);
        }
        if let Some(unread) = &self.unread
            && unread.generation != generation
        {
            let path = unread.fault.path.to_string();
            let listed = index.broken_world.iter().any(|(broken, _)| *broken == path);
            if listed && !unread.again {
                self.unread.as_mut().expect("just read").generation = generation;
            } else if listed {
                self.press_repair(campaign, &path);
            } else {
                self.unread = None;
                if let Some(item) = index.items.iter().find(|item| item.entry.path == path) {
                    self.press_note(item.entry.id);
                }
            }
        }
        if self
            .checks
            .as_ref()
            .is_some_and(|(seen, _)| *seen == generation)
        {
            return;
        }
        self.checks = Some((generation, Arc::clone(index.world_checks())));
        let campaign_id = campaign.id;
        let ended = self.ticks.extract_if(.., |tick| {
            let still = index.position(tick.note).is_some_and(|at| {
                read_note(&campaign.path, &index.items[at].entry.path).is_ok_and(|text| {
                    decide_file(&text, tick.at, &tick.line, &tick.answer, false).is_some()
                })
            });
            tick.campaign == campaign_id && !still
        });
        for tick in ended {
            self.acts.changed(tick.object());
        }
        self.broken = index
            .broken_world
            .iter()
            .map(|(path, problem)| {
                let read = crate::library::note_path(&campaign.path, path).map(|file| {
                    std::fs::read_to_string(file).map_err(|error| FileFault::read(path, &error))
                });
                let (cause, whole) = match read {
                    Ok(Err(fault)) => (Some(fault.cause().to_owned()), fault.headline()),
                    Ok(Ok(text)) => {
                        let cause = crate::content_workspace::repair_problem(path, &text).0;
                        (cause, problem.clone())
                    }
                    Err(_) => (None, problem.clone()),
                };
                (
                    path.clone(),
                    cause.unwrap_or_else(|| problem.clone()),
                    whole,
                )
            })
            .collect();
    }

    /// The drafts of the page that may link a note, for a check before that note goes.
    pub fn draft_uses(&self) -> Vec<DraftUse> {
        let index = self.reader.index.as_deref();
        let repairs = self.repairs.iter().filter_map(Repair::snapshot);
        let repairs = repairs.map(|(path, (_, words))| DraftUse {
            note: None,
            path: path.to_owned(),
            words: words.to_owned(),
        });
        let answers = self.answers.drafts.iter().map(|draft| &draft.tick);
        let answers = answers
            .filter(|tick| !tick.answer.is_empty())
            .map(|tick| DraftUse::of(index, Some(tick.note), &tick.answer));
        let started = self.forms.iter().filter(|form| form.started());
        let card = self
            .card
            .as_ref()
            .and_then(|card| card.current().place.as_deref());
        let places = started.filter_map(|form| form.place.as_ref()).chain(card);
        repairs
            .chain(answers)
            .chain(places.map(SuggestedPlace::draft_use))
            .collect()
    }

    /// Whether a result shows with the open pane. An answer that the DM discarded waits until
    /// the DM leaves the answer.
    pub fn shows_act(&self, object: &str) -> bool {
        let mut parts = object.splitn(3, '/');
        let (campaign, note, part) = (parts.next(), parts.next(), parts.next());
        let is = |words: Option<&str>, id: Option<Uuid>| {
            id.is_some_and(|id| words == Some(id.to_string().as_str()))
        };
        is(campaign, self.campaign)
            && match note {
                Some("form" | "npc") => self.repair.is_none(),
                Some("repair") => part == self.repair.as_deref(),
                _ if self.at.view == View::Questions => part != Some("repaired"),
                _ => self.at.view == View::Reader && is(note, self.at.note),
            }
    }

    fn object(&self, part: impl std::fmt::Display) -> String {
        format!("{}/{part}", self.campaign.unwrap_or_default())
    }

    /// The last refusal ends when the DM goes on.
    fn drop_refusal(&mut self) {
        let refusal = self.acts.newest_first().find(|act| Acts::is_refusal(act));
        if let Some(id) = refusal.map(|act| act.id) {
            self.acts.dismiss(id);
        }
    }
}

/// Which note, view and history place is open.
impl WorldPage {
    pub fn selected(&self) -> Option<Uuid> {
        self.at.note
    }

    pub fn view(&self) -> View {
        match self.at.view {
            View::Answer => View::Questions,
            view => view,
        }
    }

    pub fn pane(&self, index: &ContentIndex) -> Pane {
        if self.at.view == View::Canvases {
            Pane::Canvases
        } else if self.repair.is_some() {
            Pane::Repair
        } else if self.unread.is_some() {
            Pane::Unread
        } else if self.form.is_some() || self.card_shown {
            Pane::Creation
        } else if self.at.view != View::Reader {
            Pane::Checks(self.at.view)
        } else {
            let note = self.at.note.and_then(|id| index.position(id));
            note.map_or(Pane::Empty, Pane::Note)
        }
    }

    pub fn row_selected(&self, id: Uuid) -> bool {
        self.at.note == Some(id)
            && self.at.view == View::Reader
            && self.repair.is_none()
            && self.unread.is_none()
            && self.form.is_none()
            && !self.card_shown
    }

    /// Closes what the pane shows, and keeps each draft.
    fn leave_pane(&mut self) {
        self.close_repair();
        self.close_form();
        self.card_shown = false;
        self.unread = None;
        self.drop_refusal();
    }

    fn set_view(&mut self, view: View) {
        self.leave_answer();
        self.at.view = view;
    }

    pub fn open_view(&mut self, view: View) {
        self.set_view(view);
        self.leave_pane();
    }

    pub fn press_note(&mut self, id: Uuid) {
        if self.at.note != Some(id) {
            self.at.connection_start = Default::default();
            self.at.passage = self.visits.resume(self.campaign, id);
        }
        self.at.note = Some(id);
        self.reveal = Some(id);
        self.open_view(View::Reader);
    }

    pub fn reveal(&mut self, campaign: Uuid, id: Uuid) {
        self.follow_campaign(campaign);
        self.press_note(id);
    }

    pub fn press_open(&mut self, index: &ContentIndex, page: usize, heading: Option<String>) {
        let id = index.items[page].entry.id;
        self.open_passage(id, heading.map(Passage::Heading));
    }

    pub fn open_passage(&mut self, id: Uuid, target: Option<Passage>) {
        self.reader.show_passage(Some(id), target);
        self.visit(id);
    }

    fn visit(&mut self, id: Uuid) {
        self.press_note(id);
        if let Some(target) = self.reader.requested_passage() {
            let jump = |id| {
                let target = target.clone();
                Some(Arc::new(Jump { id, target }))
            };
            self.at.passage = self.visits.jump(self.campaign, id, jump);
        }
    }

    pub fn passage(&self) -> u64 {
        self.at.passage.as_ref().map_or(0, |jump| jump.id)
    }

    pub fn take_nav(&mut self, nav: Nav, index: &ContentIndex) {
        match nav {
            Nav::Item(position) => self.visit(index.items[position].entry.id),
            Nav::Missing(words) => self.asks.push(Ask::Find(words)),
            Nav::Show(id) => self.press_note(id),
        }
    }

    pub fn place(&self) -> Option<Place> {
        (self.at.note.is_some() || self.at.view != View::Reader).then(|| Place {
            view: self.view(),
            ..self.at.clone()
        })
    }

    pub fn shows(&self, place: &Place) -> bool {
        self.at.view != View::Answer && self.at == *place || self.place().as_ref() == Some(place)
    }

    pub fn open_place(&mut self, campaign: Uuid, place: &Place) {
        self.follow_campaign(campaign);
        self.show_list(place.layout);
        self.leave_pane();
        self.at = place.clone();
        self.reveal = place.note;
        self.widened = None;
        if let Some(id) = place.note {
            self.visits
                .restore(self.campaign, id, place.passage.clone());
        }
        self.reader.show_passage(None, None);
    }

    /// Follows the notes that a file act took away or moved.
    pub fn follow_files(&mut self, lookup: &mut Lookup) {
        for went in std::mem::take(&mut self.files.went) {
            match went {
                Went::Gone(id, card) => {
                    let shown = self.row_selected(id);
                    if self.at.note == Some(id) {
                        self.at.note = None;
                        self.reveal = None;
                    }
                    let card = match card {
                        Some(SavedCard::Lookup(card)) => Some(card),
                        Some(SavedCard::World(card)) => {
                            self.card = Some(OpenCard::new(card));
                            self.card_shown = shown;
                            None
                        }
                        _ => {
                            self.deleted = self.deleted.or(shown.then_some(id));
                            None
                        }
                    };
                    lookup.creation_undone(id, card);
                }
                Went::Moved { from, to } if self.at.note == Some(from) => self.press_note(to),
                Went::Moved { .. } => {}
            }
        }
        if let Some(id) = self.files.show.take() {
            self.press_note(id);
        }
    }
}

/// New notes and the generated NPC.
impl WorldPage {
    pub fn place_for_new(
        &self,
        index: &ContentIndex,
        source: Option<Uuid>,
    ) -> Option<SuggestedPlace> {
        let id = match self.at.layout {
            Layout::Directory(Some(scope)) => scope.place,
            _ => source?,
        };
        SuggestedPlace::of(index, id)
    }

    pub fn press_new(&mut self, kind: &'static str, index: Option<&ContentIndex>) {
        if kind == "generate" {
            if let Some(index) = index {
                self.generate(index);
            }
            return;
        }
        let place = index.and_then(|index| self.place_for_new(index, self.at.note));
        let name = index.and_then(|index| self.search_name(index).map(str::to_owned));
        match name {
            Some(name) if kind == "note" => self.begin_named(&name, place),
            name => {
                self.begin_form(kind, "", place);
                let started = self.new_form().is_some_and(NewForm::started);
                if let (Some(name), Some(id), false) = (name, self.form, started) {
                    self.edit_form(id, |form| form.name = name);
                }
            }
        }
    }

    /// Opens the form of a kind that the DM left last, or a new one.
    fn begin_form(&mut self, kind: &'static str, name: &str, place: Option<SuggestedPlace>) {
        self.set_view(View::Reader);
        self.leave_pane();
        let kept = self
            .forms
            .iter_mut()
            .rev()
            .find(|form| form.kind == kind && (name.is_empty() || form.name == name));
        let id = match kept {
            Some(form) => {
                form.focus_name = true;
                form.id
            }
            None => {
                self.forms.push(NewForm::new(kind, name, place));
                self.forms[self.forms.len() - 1].id
            }
        };
        self.form = Some(id);
    }

    /// Starts a note with a name. Another draft with a name of its own stays.
    pub fn begin_named(&mut self, name: &str, place: Option<SuggestedPlace>) {
        self.begin_form("note", name, place);
    }

    pub fn new_form(&self) -> Option<&NewForm> {
        let id = self.form?;
        self.forms.iter().find(|form| form.id == id)
    }

    /// The other plain notes that the DM started.
    pub fn other_forms(&self) -> impl Iterator<Item = &NewForm> {
        let other = |form: &&NewForm| form.kind == "note" && Some(form.id) != self.form;
        self.forms.iter().filter(other)
    }

    pub fn continue_form(&mut self, id: Uuid) {
        self.close_form();
        if self.forms.iter().any(|form| form.id == id) {
            self.form = Some(id);
        }
    }

    pub fn edit_form(&mut self, id: Uuid, edit: impl FnOnce(&mut NewForm)) {
        if let Some(form) = self.forms.iter_mut().find(|form| form.id == id) {
            edit(form);
            self.drop_refusal();
        }
    }

    pub fn take_focus_new_name(&mut self) -> bool {
        let open = self.form;
        let form = self.forms.iter_mut().find(|form| Some(form.id) == open);
        form.is_some_and(|form| std::mem::take(&mut form.focus_name))
    }

    /// Closes the form. A form that the DM started stays as a draft.
    pub fn close_form(&mut self) {
        if let Some(id) = self.form.take()
            && let Some(at) = self.forms.iter().position(|form| form.id == id)
        {
            let form = self.forms.remove(at);
            if form.started() {
                self.forms.push(form);
            }
        }
        self.drop_refusal();
    }

    pub fn discard_form(&mut self, id: Uuid) {
        let Some(at) = self.forms.iter().position(|form| form.id == id) else {
            return;
        };
        let form = self.forms.remove(at);
        self.form = self.form.filter(|open| *open != id);
        let label = form.label().to_owned();
        let object = self.object(format_args!("form/{id}"));
        let NewForm {
            kind,
            name,
            note_type,
            place,
            ..
        } = form;
        self.acts.done(
            object,
            format!("Discarded the draft of “{label}”."),
            format!("Undo discard of {label}"),
            move |page| {
                page.set_view(View::Reader);
                page.leave_pane();
                page.forms.push(NewForm {
                    id,
                    note_type: note_type.clone(),
                    ..NewForm::new(kind, &name, place.clone())
                });
                page.form = Some(id);
                Ok(())
            },
        );
    }

    pub fn create(&mut self, id: Uuid, campaign: &Campaign, index: &ContentIndex) {
        let Some(at) = self.forms.iter().position(|form| form.id == id) else {
            return;
        };
        let form = &self.forms[at];
        if self.campaign != Some(campaign.id) || form.name.trim().is_empty() {
            return;
        }
        let (kind, place) = (form.world_type(), form.place.as_ref());
        match world::create_placed(campaign, Some(index), place, &form.name, &kind, "") {
            Ok(made) => {
                self.forms.remove(at);
                self.form = None;
                self.made(campaign, made, None);
            }
            Err(why) => self.acts.refuse(why),
        }
    }

    fn made(&mut self, campaign: &Campaign, made: MadeNote, card: Option<SavedCard>) {
        self.reload.add(Changed::note(campaign.id, &made.relative));
        let id = self.files.record(campaign, made, card);
        self.press_note(id);
        self.reader.focus_new_text(id);
    }

    pub fn card(&self) -> Option<&OpenCard<GeneratedCard>> {
        self.card.as_ref().filter(|_| self.card_shown)
    }

    pub fn has_generated(&self) -> bool {
        self.card.is_some()
    }

    pub fn held_npc(&self) -> Option<&str> {
        let card = self.card.as_ref()?;
        Some(card.current().npc.name.as_str())
    }

    /// The name of a card that the pane does not show.
    pub fn held_name(&self) -> Option<&str> {
        self.held_npc().filter(|_| !self.card_shown)
    }

    pub fn open_held(&mut self) {
        if self.card.is_some() {
            self.set_view(View::Reader);
            self.leave_pane();
            self.card_shown = true;
        }
    }

    pub fn show_generated(&mut self, card: OpenCard<GeneratedCard>) {
        self.follow_campaign(card.current().campaign);
        self.card = Some(card);
        self.open_held();
    }

    /// The page keeps its own NPC, and says where the one from Lookup is.
    pub fn refuse_lookup_npc(&mut self, name: &str) {
        self.open_held();
        let own = self.held_npc().unwrap_or(UNSAVED_NPC);
        let why = format!(
            "{name} is not saved. It is in Lookup. Save or discard {own} to show {name} here."
        );
        self.acts.refuse(why);
    }

    fn generate(&mut self, index: &ContentIndex) {
        if self.card.is_some() {
            self.open_held();
            self.acts
                .refuse("Save or discard this NPC to generate another.");
            return;
        }
        let tables = index.npc_tables();
        match crate::npc_generator::roll(&tables) {
            Ok(npc) => {
                let card = GeneratedCard {
                    campaign: self.campaign.unwrap_or_default(),
                    place: self.place_for_new(index, self.at.note).map(Arc::new),
                    npc,
                    problems: tables.problems,
                    sources: tables.sources,
                };
                self.card = Some(OpenCard::new(card));
                self.open_held();
            }
            Err(why) => self.acts.refuse(why),
        }
    }

    pub fn edit_card(&mut self, edit: impl FnOnce(&mut GeneratedCard)) {
        if let Some(card) = &mut self.card {
            edit(card.edit());
            self.drop_refusal();
        }
    }

    pub fn card_act(&mut self, act: CardAct, campaign: &Campaign, index: &ContentIndex) {
        let Some(open) = self.card.as_mut().filter(|_| self.card_shown) else {
            return;
        };
        let action = match act {
            CardAct::Again => Reroll::All,
            CardAct::Reroll(part) => Reroll::Part(part),
            CardAct::UndoReroll => {
                open.undo();
                return self.drop_refusal();
            }
            CardAct::Save => {
                let card = open.current().clone();
                let (npc, place) = (&card.npc, card.place.as_deref());
                let (kind, details) = (WorldType::NPC, npc.details());
                let name = &npc.name;
                match world::create_placed(campaign, Some(index), place, name, &kind, &details) {
                    Ok(made) => {
                        self.card = None;
                        self.card_shown = false;
                        self.made(campaign, made, Some(SavedCard::World(card)));
                    }
                    Err(why) => self.acts.refuse(why),
                }
                return;
            }
            CardAct::Discard => return self.discard_card(),
        };
        match open.reroll(action, index.npc_tables()) {
            Ok(()) => self.drop_refusal(),
            Err(why) => self.acts.refuse(why),
        }
    }

    fn discard_card(&mut self) {
        let Some(card) = self.card.take().map(OpenCard::into_current) else {
            return;
        };
        self.card_shown = false;
        let name = card.npc.name.clone();
        self.acts.done(
            self.object("npc"),
            format!("Discarded the draft of “{name}”."),
            format!("Undo discard of {name}"),
            move |page| {
                if let Some(other) = page.held_npc() {
                    return Err(format!("Save or discard {other} first."));
                }
                page.card = Some(OpenCard::new(card.clone()));
                page.open_held();
                Ok(())
            },
        );
    }
}

/// The notes that Splat cannot read.
impl WorldPage {
    pub fn press_repair(&mut self, campaign: &Campaign, path: &str) {
        self.follow_campaign(campaign.id);
        self.set_view(View::Reader);
        self.leave_pane();
        let kept = self.repairs.iter_mut().find(|repair| repair.path == path);
        if let Some(repair) = kept {
            repair.follow_disk(campaign);
        } else {
            match Repair::open(campaign, path) {
                Ok(repair) => self.repairs.push(repair),
                Err(OpenError::Words(why)) => return self.acts.refuse(why),
                Err(OpenError::Unread(fault)) => {
                    self.unread = Some(Unread {
                        fault,
                        generation: self.checks.as_ref().map_or(0, |(seen, _)| *seen),
                        again: false,
                    });
                    return;
                }
            }
        }
        self.repair = Some(path.to_owned());
    }

    pub fn open_repair(&self) -> Option<&Repair> {
        let path = self.repair.as_ref()?;
        self.repairs.iter().find(|repair| repair.path == *path)
    }

    fn open_repair_mut(&mut self) -> Option<&mut Repair> {
        let path = self.repair.as_ref()?;
        self.repairs.iter_mut().find(|repair| repair.path == *path)
    }

    /// Closes the editor. Unsaved words stay as a draft.
    pub fn close_repair(&mut self) {
        self.repair = None;
        self.repairs.retain(Repair::dirty);
    }

    pub fn edit_repair(&mut self, words: &str) {
        if let Some(repair) = self.open_repair_mut() {
            repair.set_text(words);
            let object = format!("repair/{}", repair.path);
            self.acts.changed(self.object(object));
        }
    }

    pub fn save_repair(&mut self, campaign: &Campaign) {
        let texts = self.reader.texts().clone();
        let Some(repair) = self.open_repair_mut() else {
            return;
        };
        let (id, object) = (repair.entry_id(), format!("repair/{}", repair.path));
        if !repair.save(&texts, campaign) {
            return;
        }
        self.acts.changed(self.object(object));
        self.close_repair();
        self.reload.add(Changed::Everything);
        self.at.note = id;
        if let Some(id) = id {
            let object = self.object(format_args!("{id}/repaired"));
            self.acts.say(object, "Note repaired.");
        }
    }

    /// Puts the file’s words back in the editor. Undo gives the draft back until the next edit.
    pub fn reload_repair(&mut self) {
        let Some(repair) = self.open_repair_mut() else {
            return;
        };
        let path = repair.path.clone();
        let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
        let (words, verb) = if repair.disk.is_some() {
            let words = "Reloaded from disk. Your draft is kept until you edit.".to_owned();
            (words, "reload")
        } else {
            (format!("Discarded the draft of “{name}”."), "discard of")
        };
        let draft = repair.reload();
        self.acts.done(
            self.object(format_args!("repair/{path}")),
            words,
            format!("Undo {verb} {name}"),
            move |page| {
                let open = page.repairs.iter_mut().find(|repair| repair.path == path);
                let repair = open.ok_or("Open the note first.")?;
                repair.set_text(&draft);
                Ok(())
            },
        );
    }

    pub fn unread(&self) -> Option<&Unread> {
        self.unread.as_ref()
    }

    pub fn unread_again(&mut self) {
        if let Some(unread) = &mut self.unread {
            unread.again = true;
            self.reload.add(Changed::Everything);
        }
    }

    pub fn close_unread(&mut self) {
        self.unread = None;
    }

    pub fn dirty(&self) -> bool {
        self.dirty_repairs().next().is_some()
    }

    pub fn dirty_repairs(&self) -> impl Iterator<Item = &str> {
        let dirty = self.repairs.iter().filter(|repair| repair.dirty());
        dirty.map(|repair| repair.path.as_str())
    }

    pub fn repair_open(&self, path: &str) -> bool {
        self.repair.as_deref() == Some(path)
            || self
                .unread
                .as_ref()
                .is_some_and(|unread| &*unread.fault.path == path)
    }

    /// The unreadable notes that match the search: path, cause and the whole words.
    pub fn broken_rows(&self) -> impl Iterator<Item = &(String, String, String)> {
        let search = self.at.search.to_lowercase();
        let found = move |path: &str| path.to_lowercase().contains(&search);
        self.broken.iter().filter(move |(path, ..)| found(path))
    }

    /// The repairs whose note can be read now, or is gone.
    pub fn draft_repairs(&self) -> Vec<String> {
        self.dirty_repairs()
            .filter(|&path| {
                self.repair.as_deref() != Some(path)
                    && !self.broken.iter().any(|(broken, ..)| broken == path)
            })
            .map(str::to_owned)
            .collect()
    }
}

/// Questions and their answers.
impl WorldPage {
    pub fn checks(&self) -> Option<&Checks> {
        self.checks.as_ref().map(|(_, checks)| &**checks)
    }

    /// The question of a line, when the DM can tick or answer it now.
    pub fn question(&self, index: &ContentIndex, found: &Found) -> Option<Tick> {
        let (at, line) = found.open_box.clone()?;
        let item = &index.items[found.page];
        let free = self.answers.matching(item.entry.id, at, &line).is_none();
        (free && world::edit::editable_text(item, index)).then_some(Tick {
            campaign: self.campaign?,
            note: item.entry.id,
            at,
            moved: false,
            line,
            answer: String::new(),
            question: found.words.clone(),
            note_name: index.shown_name(found.page),
        })
    }

    pub fn answer_for(&self, index: &ContentIndex, found: &Found) -> Option<&AnswerDraft> {
        let (at, line) = found.open_box.as_ref()?;
        let note = index.items[found.page].entry.id;
        self.answers.matching(note, *at, line)
    }

    /// The answer that the DM writes under its question in the note.
    pub fn inline_answer(&self, index: &ContentIndex, found: &Found) -> Option<&AnswerDraft> {
        self.answer_for(index, found)
            .filter(|draft| Some(draft.id) == self.answers.selected && self.answering_from_note())
    }

    pub fn answering_from_note(&self) -> bool {
        self.answers.from == Some(View::Reader)
    }

    pub fn answer(&self) -> Option<&AnswerDraft> {
        self.answers.current()
    }

    pub fn answer_count(&self) -> usize {
        self.answers.drafts.len()
    }

    /// The unfinished answers before and after the selected one.
    pub fn answer_neighbours(&self) -> Option<(Option<Uuid>, Option<Uuid>)> {
        let drafts = &self.answers.drafts;
        let at = self.answers.position(self.answers.selected?)?;
        let id = |at: usize| drafts.get(at).map(|draft| draft.id);
        (drafts.len() > 1).then(|| (at.checked_sub(1).and_then(id), id(at + 1)))
    }

    pub fn select_answer(&mut self, id: Uuid) {
        if self.at.view == View::Questions && self.answers.position(id).is_some() {
            self.answers.selected = Some(id);
        }
    }

    fn keep_answer(&mut self, tick: Tick) -> Uuid {
        let id = Uuid::new_v4();
        let _source = self.reader.texts().answer_source(tick.campaign, tick.note);
        self.answers.drafts.push(AnswerDraft {
            id,
            tick,
            moved: None,
            _source,
        });
        self.answers.selected = Some(id);
        id
    }

    pub fn start_answer(&mut self, tick: Tick) -> bool {
        let free = self
            .answers
            .matching(tick.note, tick.at, &tick.line)
            .is_none();
        if self.at.view == View::Answer || tick.reopening() || !free {
            return false;
        }
        self.acts.changed(tick.object());
        let id = self.keep_answer(tick);
        self.resume_answer(id)
    }

    /// Opens an answer to write: in its note when that is open, else in Questions.
    pub fn resume_answer(&mut self, id: Uuid) -> bool {
        let Some(at) = self.answers.position(id) else {
            return false;
        };
        if !matches!(self.at.view, View::Reader | View::Questions) {
            return false;
        }
        let note = self.answers.drafts[at].tick.note;
        let from = self.at.view;
        if from == View::Reader && self.at.note == Some(note) {
            self.leave_other_answer(id);
        } else {
            self.leave_other_answer(id);
            self.at.view = View::Answer;
            self.leave_pane();
        }
        self.at.resolved = false;
        self.answers.selected = Some(id);
        self.answers.from = Some(from);
        true
    }

    /// Resumes the answer of the task at `at` in a note’s text.
    pub fn resume_task(
        &mut self,
        index: &ContentIndex,
        note: Uuid,
        body: &str,
        at: usize,
        inline: bool,
    ) -> bool {
        if self.answers.drafts.is_empty() {
            return false;
        }
        let Some(position) = index.position(note) else {
            return false;
        };
        let entry = &index.items[position].entry;
        let prefix = entry.body.len() - world::edit::editor_body(&entry.body, &entry.name).len();
        let number = body[..at].bytes().filter(|byte| *byte == b'\n').count();
        let task = world::lines::lines(body, "", &Default::default())
            .into_iter()
            .filter_map(|task| task.open_box)
            .find(|(line, _)| *line == number);
        let number = number + entry.body[..prefix].lines().count();
        let draft = task.and_then(|(_, line)| self.answers.matching(note, number, &line));
        let Some(draft) = draft else {
            return false;
        };
        let (id, empty) = (draft.id, draft.tick.answer.is_empty());
        let writing = self.answers.from.is_some() && self.answers.selected == Some(id);
        if writing && (inline || empty) {
            return true;
        }
        self.open_view(View::Questions);
        self.resume_answer(id)
    }

    fn leave_answer(&mut self) {
        self.leave_other_answer(Uuid::nil());
    }

    /// Stops the writing. An empty answer goes, unless the DM resumes it.
    fn leave_other_answer(&mut self, resumed: Uuid) {
        if self.answers.from.take().is_some()
            && let Some(draft) = self.answers.current()
            && draft.tick.answer.is_empty()
            && draft.id != resumed
        {
            self.answers.remove(draft.id);
        }
    }

    fn writing(&mut self, id: Uuid) -> Option<&mut AnswerDraft> {
        self.answers.from?;
        self.answers.current_mut().filter(|draft| draft.id == id)
    }

    pub fn edit_answer(&mut self, id: Uuid, words: &str) {
        if let Some(draft) = self.writing(id) {
            words.clone_into(&mut draft.tick.answer);
        }
    }

    pub fn close_answer(&mut self, id: Uuid) {
        if self.writing(id).is_some()
            && let Some(from) = self.answers.from
        {
            self.set_view(from);
        }
    }

    fn end_answer(&mut self, id: Uuid) -> Option<AnswerDraft> {
        let from = self.answers.from.take();
        let draft = self.answers.remove(id);
        self.at.view = from.unwrap_or(self.at.view);
        draft
    }

    pub fn discard_answer(&mut self, id: Uuid) {
        if self.writing(id).is_none() {
            return;
        }
        let Some(AnswerDraft { tick, .. }) = self.end_answer(id) else {
            return;
        };
        self.acts.done(
            tick.object(),
            format!("Discarded the draft of “{}”.", tick.question),
            format!("Undo discard of {}", tick.question),
            move |page| {
                if page
                    .answers
                    .matching(tick.note, tick.at, &tick.line)
                    .is_some()
                {
                    return Err("This question has another answer. Discard that one first.".into());
                }
                let id = page.keep_answer(tick.clone());
                page.resume_answer(id);
                Ok(())
            },
        );
    }

    /// Writes the answer in the note. `moved` is the line that the DM chose for a question that
    /// went to another line.
    pub fn save_answer(&mut self, id: Uuid, moved: Option<usize>) {
        let Some(draft) = self.writing(id) else {
            return;
        };
        if moved.is_some() && moved != draft.moved {
            return;
        }
        let mut tick = draft.tick.clone();
        tick.answer = tick.answer.trim().to_owned();
        if let Some(at) = moved {
            (tick.at, tick.moved) = (at, true);
        }
        if tick.answer.is_empty() {
            return;
        }
        if self.decide(tick.clone()) {
            self.end_answer(id);
        } else if let Some(at) = self.question_place(&tick)
            && let Some(draft) = self.writing(id)
        {
            draft.moved = Some(at).filter(|at| *at != draft.tick.at);
        }
    }

    fn question_place(&self, tick: &Tick) -> Option<usize> {
        let (index, campaign) = (self.reader.index.as_ref()?, self.reader.campaign.as_ref()?);
        let path = &index.items[index.position(tick.note)?].entry.path;
        unique_task(&read_note(&campaign.path, path).ok()?, &tick.line)
    }

    /// Ticks, answers or opens a question again in its note.
    pub fn decide(&mut self, tick: Tick) -> bool {
        if let Err(why) = self.write_tick(&tick, true) {
            self.acts.refuse(why);
            return false;
        }
        let (done, verb) = match (tick.reopening(), tick.answer.is_empty()) {
            (true, _) => ("Reopened", "reopen"),
            (false, true) => ("Ticked", "tick"),
            (false, false) => ("Answered", "answer"),
        };
        let what = format!("“{}” in {}", tick.question, tick.note_name);
        let undone = tick.clone();
        self.acts.done(
            tick.object(),
            format!("{done} {what}."),
            format!("Undo {verb} {what}"),
            move |page| page.write_tick(&undone, false),
        );
        self.ticks.retain(|other| other.object() != tick.object());
        self.ticks.push(tick);
        true
    }

    fn write_tick(&mut self, tick: &Tick, done: bool) -> Result<(), String> {
        let (Some(campaign), Some(index)) = (&self.reader.campaign, &self.reader.index) else {
            return Err("The campaign’s notes are still loading.".into());
        };
        if campaign.id != tick.campaign {
            return Err("This tick belongs to another campaign. Nothing was changed.".into());
        }
        let at = index
            .position(tick.note)
            .ok_or("Splat cannot find the note for this question. Reload and try again.")?;
        let item = &index.items[at];
        if !world::edit::editable_text(item, index) {
            let name = &item.entry.name;
            return Err(format!(
                "Check the copies of {name} first. Nothing was written."
            ));
        }
        let place = (tick.at, tick.moved);
        let (line, answer) = (&tick.line, &tick.answer);
        self.reader
            .write_question(campaign, item, place, line, answer, done)?;
        self.reload.add(index.changed_note(tick.note));
        Ok(())
    }

    /// The rows above the notes: the questions and the suggestions, while there are any.
    pub fn check_rows(&self) -> Vec<(View, &'static str, String)> {
        let Some(checks) = self.checks() else {
            return Vec::new();
        };
        let (open, resolved) = (checks.questions.len(), checks.resolved.len());
        let mut rows = Vec::new();
        if open + resolved > 0 || self.view() == View::Questions || self.answer().is_some() {
            let detail = format!("{open} open · {resolved} resolved");
            rows.push((View::Questions, "Questions", detail));
        }
        let problems = checks.problems();
        if problems > 0 || self.at.view == View::Problems {
            let detail = design::count(problems, "suggestion", "suggestions");
            rows.push((View::Problems, PROBLEMS_TITLE, detail));
        }
        rows
    }
}

/// The list of notes.
impl WorldPage {
    pub fn header_counts(index: &ContentIndex) -> (Option<String>, Option<String>, Option<String>) {
        let broken = index.broken_world.len();
        let faults = index.note_faults();
        let count = faults.notes() + broken;
        let fixing = faults.listed().len();
        (
            (count > 0).then(|| design::count(count, "note", "notes")),
            (fixing > 0).then(|| design::count(fixing, "note needs fixing", "notes need fixing")),
            (broken > 0)
                .then(|| format!("{} cannot be read", design::count(broken, "note", "notes"))),
        )
    }

    /// Whether the campaign has nothing to show yet.
    pub fn is_empty(&mut self, index: &ContentIndex) -> bool {
        self.at.view != View::Canvases
            && index.broken_world.is_empty()
            && index.world_checks().requests().is_empty()
            && matches!(
                self.at.layout,
                Layout::Places | Layout::Types | Layout::Directory(None)
            )
            && self.at.search.trim().is_empty()
            && self.at.filter.is_empty()
            && self.form.is_none()
            && self.card.is_none()
            && self.unread.is_none()
            && self.answers.drafts.is_empty()
            && self.acts.is_empty()
            && self.files.acts.is_empty()
            && self.groups(index).is_empty()
    }

    fn list_view(&mut self) -> &mut ListView {
        self.lists
            .entry(self.campaign.unwrap_or_default())
            .or_default()
    }

    /// The groups of the list. They stay until the search or a note’s place in them changes.
    pub fn groups(&mut self, index: &ContentIndex) -> Arc<WorldGroups> {
        let search = self.at.search.trim().to_lowercase();
        let (layout, filter) = (self.at.layout, &self.at.filter);
        let generation = index.generation();
        if let Some(kept) = &mut self.groups
            && kept.layout == layout
            && kept.search == search
            && kept.filter == *filter
        {
            let plain = search.is_empty() && filter.is_empty();
            if kept.generation == generation
                || (plain && stable_groups(layout, index, kept.generation))
            {
                kept.generation = generation;
                return kept.groups.clone();
            }
        }
        let groups = Arc::new(groups_of(layout, index, &search, filter));
        let named = |&(at, _): &(usize, usize)| index.items[at].name_match(&search).is_some();
        let can_name_note = world::files::valid_note_name(&search)
            && filter.is_empty()
            && !index.has_file_named(&search)
            && !crate::lookup::filters::Query::parse(&search).filtered()
            && !groups.values().flatten().any(named);
        self.groups = Some(GroupsKept {
            layout,
            filter: filter.clone(),
            generation,
            can_name_note,
            groups: groups.clone(),
            search,
        });
        groups
    }

    /// The search words, when they can name a new note.
    pub fn search_name(&mut self, index: &ContentIndex) -> Option<&str> {
        if self.at.search.trim().is_empty() {
            return None;
        }
        self.groups(index);
        let free = self.groups.as_ref()?.can_name_note;
        free.then_some(self.at.search.trim())
    }

    pub fn show_outline(&mut self) {
        let layout = self.list_view().outline;
        self.show_list(layout);
    }

    pub fn show_journal(&mut self, index: &ContentIndex) {
        let layout = self.list_view().stories.unwrap_or(Layout::Storylines);
        self.show_stories(layout, index);
    }

    pub fn show_stories(&mut self, layout: Layout, index: &ContentIndex) {
        self.show_list(layout);
        if self.at.note.is_none() && matches!(self.pane(index), Pane::Empty) {
            let groups = self.groups(index);
            if let Some(&(at, _)) = groups.values().flatten().next() {
                self.press_note(index.items[at].entry.id);
            }
        }
    }

    /// Changes the layout. The outline, the directory and the stories each keep their search.
    pub fn show_list(&mut self, layout: Layout) {
        let scope = |layout| match layout {
            Layout::Types => Layout::Places,
            Layout::Directory(_) => Layout::Directory(None),
            other => other,
        };
        let (from, to) = (scope(self.at.layout), scope(layout));
        if from != to {
            let search = std::mem::take(&mut self.at.search);
            let filter = std::mem::take(&mut self.at.filter);
            let searches = &mut self.list_view().searches;
            searches.insert(from, (search, filter));
            (self.at.search, self.at.filter) = searches.remove(&to).unwrap_or_default();
            self.widened = None;
        }
        self.at.layout = layout;
        match layout {
            Layout::Places | Layout::Types => self.list_view().outline = layout,
            Layout::Storylines | Layout::Reminders => self.list_view().stories = Some(layout),
            Layout::Directory(_) => {}
        }
        self.set_view(View::Reader);
    }

    pub fn set_filter(&mut self, filter: Filter) {
        self.at.filter = filter;
        self.widened = None;
    }

    /// Shows the open note in the list, without the search that hides it.
    pub fn show_in_list(&mut self) {
        self.at.list_visit += 1;
        if matches!(self.at.layout, Layout::Storylines | Layout::Reminders) {
            self.show_outline();
        }
        self.at.search.clear();
        if matches!(self.at.layout, Layout::Directory(Some(_))) {
            self.show_list(Layout::Directory(None));
        }
        self.reveal = self.at.note;
    }

    /// The note to scroll to. Its group and places open, and the filter widens to hold it.
    pub fn take_reveal(&mut self, index: &ContentIndex) -> Option<Uuid> {
        let id = self.reveal?;
        let position = index.position(id)?;
        self.reveal = None;
        if self.at.note != Some(id) {
            return None;
        }
        if let Some(facets) = index.world_facets_of(position)
            && !self.at.filter.matches(facets)
        {
            self.at.filter = self.at.filter.widened_to(facets);
            self.widened = Some(index.items[position].entry.name.clone());
        }
        let tree = self.tree_shown();
        let key = match self.at.layout {
            Layout::Storylines => world::stories::group(&index.items[position]),
            Layout::Directory(_) => directory_key(),
            _ if tree && on_tree(index, position) => places_key(),
            _ if tree => unplaced_key(),
            _ => index.world_group_key(position),
        };
        self.set_folded(&key, true);
        if tree && !self.list_view().closed_places.is_empty() {
            let mut child = id;
            while !index.in_place_loop(child)
                && let Some(parent) = index.place_of(child)
            {
                child = index.items[parent].entry.id;
                self.set_place_open(child, true);
            }
        }
        Some(id)
    }

    pub fn folded(&self, key: &GroupKey) -> bool {
        let view = self.campaign.and_then(|id| self.lists.get(&id));
        self.at.search.trim().is_empty() && view.is_some_and(|view| view.folded.contains(key))
    }

    pub fn set_folded(&mut self, key: &GroupKey, open: bool) {
        if self.at.search.trim().is_empty() {
            let folded = &mut self.list_view().folded;
            let changed = if open {
                folded.remove(key)
            } else {
                folded.insert(key.clone())
            };
            self.folds += u64::from(changed);
        }
    }

    pub fn place_open(&self, id: Uuid) -> bool {
        let view = self.campaign.and_then(|id| self.lists.get(&id));
        view.is_none_or(|view| !view.closed_places.contains(&id))
    }

    pub fn set_place_open(&mut self, id: Uuid, open: bool) {
        let closed = &mut self.list_view().closed_places;
        let changed = if open {
            closed.remove(&id)
        } else {
            closed.insert(id)
        };
        self.folds += u64::from(changed);
    }

    /// Whether the list shows the places as a tree.
    pub fn tree_shown(&self) -> bool {
        self.at.layout == Layout::Places
            && self.at.search.trim().is_empty()
            && self.at.filter.is_empty()
    }

    pub fn in_place_tree(&self, index: &ContentIndex, position: usize) -> bool {
        self.tree_shown() && on_tree(index, position)
    }

    /// Whether the group shows its heading.
    pub fn has_heading(&self, groups: &WorldGroups, key: &GroupKey) -> bool {
        match self.at.layout {
            Layout::Directory(_) => false,
            Layout::Places => groups.len() > 1 || *key != places_key(),
            _ => true,
        }
    }

    pub fn list_row(&self, index: &ContentIndex, position: usize) -> ListRow {
        let mut row = list_row(index, position);
        if self.at.layout == Layout::Places
            && !self.tree_shown()
            && let Some(parent) = index.place_of(index.items[position].entry.id)
        {
            let place = index.shown_name(parent);
            for line in [&mut row.detail, &mut row.kept] {
                *line = joined([place.as_str(), line.as_str()]);
            }
        }
        row
    }
}

fn joined<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    let parts = parts.into_iter().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(" · ")
}

fn list_row(index: &ContentIndex, position: usize) -> ListRow {
    let item = &index.items[position];
    let entry = &item.entry;
    let file = entry.path.rsplit('/').next().unwrap_or(&entry.path);
    let duplicate = index.duplicate_world.contains_key(&entry.path);
    let name = if duplicate { file } else { &entry.name }.to_owned();
    let status = world::status(entry);
    if let Some(fault) = index.note_faults().of_note(position) {
        let words = format!("{} {}", icons::WARN, fault.words());
        return ListRow {
            name,
            detail: words.clone(),
            kept: words,
        };
    }
    if index.shares_name(position) {
        return ListRow {
            name,
            detail: joined([&*entry.path, status]),
            kept: entry.path.clone(),
        };
    }
    let detail = if world::stories::is_story(item) {
        let target = index.stories.targets(position).next();
        let target = target.map(|at| index.shown_name(at));
        joined([status, target.as_deref().unwrap_or_default()])
    } else if entry.kind == "world" {
        joined([&*world::date_words(entry).unwrap_or_default(), status])
    } else {
        String::new()
    };
    ListRow {
        name,
        detail,
        kept: String::new(),
    }
}

fn on_tree(index: &ContentIndex, at: usize) -> bool {
    let entry = &index.items[at].entry;
    world::world_type(entry) == WorldType::LOCATION
        || index.place_of(entry.id).is_some()
        || index.has_contents(entry.id)
}

/// Whether the changes since `generation` leave each note in its group.
fn stable_groups(layout: Layout, index: &ContentIndex, generation: u64) -> bool {
    let story = |&at: &usize| world::stories::is_story(&index.items[at]);
    let stories = matches!(layout, Layout::Storylines | Layout::Reminders);
    index
        .changed_since(generation)
        .is_some_and(|changed| !stories || !changed.iter().any(story))
}

fn groups_of(layout: Layout, index: &ContentIndex, search: &str, filter: &Filter) -> WorldGroups {
    let plain = search.is_empty() && filter.is_empty();
    let found = |filter: &Filter| {
        let groups = index.world_groups_filtered(search, filter);
        groups.into_values().flatten().map(|(at, _)| at)
    };
    let mut groups = WorldGroups::new();
    match layout {
        Layout::Storylines => {
            let mut stories = Filter::default();
            stories.toggle(Facet::WorldType, "Storyline");
            for at in found(&stories) {
                let item = &index.items[at];
                let kept = |facets| filter.matches(facets);
                if world::stories::is_story(item) && index.world_facets_of(at).is_some_and(kept) {
                    let group = groups.entry(world::stories::group(item)).or_default();
                    group.push((at, 0));
                }
            }
        }
        Layout::Reminders => {
            let mut add = |at: usize| {
                let item = &index.items[at];
                if item.is_private() && world::is_world(item) {
                    let group = groups.entry(index.world_group_key(at)).or_default();
                    group.push((at, 0));
                }
            };
            if plain {
                index.stories.places().for_each(add);
            } else {
                found(filter)
                    .filter(|&at| index.stories.at(at).next().is_some())
                    .for_each(&mut add);
            }
        }
        Layout::Directory(scope) => {
            let contents = scope.map(|scope| index.contents(scope.place, scope.nested));
            let mut rows: Vec<_> = match &contents {
                Some(set) if plain => set.iter().map(|&at| (at, 0)).collect(),
                _ => found(filter)
                    .filter(|at| contents.as_ref().is_none_or(|set| set.contains(at)))
                    .map(|at| (at, 0))
                    .collect(),
            };
            if !rows.is_empty() {
                rows.sort_unstable_by(|&(a, _), &(b, _)| index.compare_items(a, b));
                groups.insert(directory_key(), rows);
            }
        }
        Layout::Places if plain => {
            let (mut tree, mut unplaced): (Vec<_>, Vec<_>) =
                found(filter).partition(|&at| on_tree(index, at));
            if !unplaced.is_empty() {
                index.sort_positions(&mut unplaced);
                let rows = unplaced.into_iter().map(|at| (at, 0)).collect();
                groups.insert(unplaced_key(), rows);
            }
            if !tree.is_empty() {
                index.sort_positions(&mut tree);
                groups.insert(places_key(), index.location_tree(&tree));
            }
        }
        Layout::Places | Layout::Types => return index.world_groups_filtered(search, filter),
    }
    groups
}
