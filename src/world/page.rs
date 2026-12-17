//! The World page: what is true in this world. One list of notes and entries, and the Reader.
use crate::world::{Nav, Reader, checks::decide_file, file_fault::FileFault};
use crate::{
    design::{
        self, icons,
        outcome::{Done, FaultMessage, Messages, Notice, PaneFrame, Verb},
    },
    lookup::{ContentIndex, WorldGroups},
    npc_generator::{OpenCard, Reroll},
    persistence::Campaign,
};
use splat::content::creature_filter::Filter;
use std::sync::Arc;
use uuid::Uuid;

/// More rows than this in one check are counted, not shown.
pub const CHECK_ROWS: usize = 40;
/// The line above the World card while Lookup holds a second unsaved NPC (round 26 FB8).
pub fn kept_in_lookup(lookup: &str, card: &str) -> String {
    format!("{lookup} is not saved. It is in Lookup. Save or discard {card} to show {lookup} here.")
}

/// The advice page's row and title: what to check, not what is broken (round 26 FF3, FH1).
pub const PROBLEMS_TITLE: &str = "Things to check";

/// What the Things to check page lists, in the words of its sections.
pub const PROBLEMS_INTRO: &str = "These lists show notes with a date outside an event, a link to no note, no summary, no links, or a name or sentence on two notes. Choose a note to check it.";
pub use crate::world::UNSAVED_NPC;

/// What the page's error slot holds.
#[derive(Clone)]
enum PageError {
    Words(String),
    /// A note that the system will not read, so its repair could not open.
    Unread(Unread),
}

/// The pane names the file, the recovery and, in Technical details, the system's words.
#[derive(Clone)]
struct Unread {
    fault: FileFault,
    /// The index load the pane was last shown under, to tell a later load apart.
    seen: Option<u64>,
    /// Try again asked for a new load; when it comes, the note opens again.
    again: bool,
}

impl From<String> for PageError {
    fn from(words: String) -> Self {
        Self::Words(words)
    }
}

/// A generated NPC with the table facts its card shows.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Held {
    place: Option<Arc<crate::world::SuggestedPlace>>,
    npc: crate::npc_generator::Generated,
    problems: Vec<crate::npc_generator::TableProblem>,
    sources: Vec<String>,
}

impl crate::npc_generator::Card for Held {
    fn npc_mut(&mut self) -> &mut crate::npc_generator::Generated {
        &mut self.npc
    }

    fn set_tables(&mut self, tables: crate::npc_generator::Tables) {
        self.sources = tables.sources;
        self.problems = tables.problems;
    }
}

impl Held {
    fn path(&self, index: &ContentIndex) -> String {
        crate::world::new_entry_path(Some(index), &self.npc.name, &crate::world::WorldType::NPC)
    }
}

/// The indexed path can change when a name or the campaign's folders change.
struct CardError {
    name: String,
    path: String,
    words: String,
}

/// The page's generated NPC. One value, so a held NPC and a discarded one are never both there,
/// and its card and its row never both show. Only [`HeldNpc::step`] moves it.
#[derive(Clone, Debug, Default)]
enum HeldNpc {
    #[default]
    None,
    /// An unsaved NPC (a held draft), and its card is the view. Only Save NPC and Discard end it.
    Card(OpenCard<Held>),
    /// An unsaved NPC whose card is not the view: one row above the view names it.
    Row(OpenCard<Held>),
    /// The NPC that Discard let go, for one `Undo discard`.
    Discarded(Held),
}

/// A move of the page's generated NPC.
#[derive(Debug)]
enum HeldMove {
    /// A new NPC (Generate NPC, Again, Lookup's NPC): its card is the view, and it replaces a
    /// discarded NPC's Undo.
    Rolled(OpenCard<Held>),
    /// `Show` on the row, the rail's link, Lookup's link, Generate NPC while one is held.
    Show,
    /// Another view takes the pane. A held NPC keeps its row and a discard keeps its Undo.
    Leave,
    /// The card's Save wrote the NPC.
    Saved,
    /// The card's Discard.
    Discard,
    /// `Undo discard`: the same NPC, with its table facts, on its card again.
    UndoDiscard,
    /// Another campaign: the page starts again.
    Drop,
}

impl HeldNpc {
    /// The one function that moves the held NPC.
    fn step(self, act: HeldMove) -> Self {
        use HeldMove as M;
        match (self, act) {
            (_, M::Rolled(card)) | (Self::Row(card), M::Show) => Self::Card(card),
            (_, M::Drop) | (Self::Card(_), M::Saved) => Self::None,
            (Self::Discarded(held), M::UndoDiscard) => Self::Card(OpenCard::new(held)),
            (Self::Card(card), M::Leave) => Self::Row(card),
            (Self::Card(card), M::Discard) => Self::Discarded(card.into_current()),
            (state, M::Show | M::Leave | M::Saved | M::Discard | M::UndoDiscard) => state,
        }
    }

    /// The unsaved NPC, on its card or in its row.
    fn held(&self) -> Option<&Held> {
        match self {
            Self::Card(card) | Self::Row(card) => Some(card.current()),
            Self::None | Self::Discarded(_) => None,
        }
    }

    /// The unsaved NPC while its card is the view.
    fn card(&self) -> Option<&Held> {
        match self {
            Self::Card(card) => Some(card.current()),
            _ => None,
        }
    }

    fn card_mut(&mut self) -> Option<&mut OpenCard<Held>> {
        match self {
            Self::Card(held) => Some(held),
            _ => None,
        }
    }

    /// The unsaved NPC while its row names it.
    fn row(&self) -> Option<&Held> {
        match self {
            Self::Row(card) => Some(card.current()),
            _ => None,
        }
    }
}

/// A repair and the NPC card keep separate results.
struct PageKept(crate::world::PageResult);

#[derive(Clone, Debug, PartialEq, Eq)]
enum PageSlot {
    Repair,
    Npc,
}

design::results::result_scope!(PageSlot, ());

impl design::results::Kept for PageKept {
    type Owner = PageSlot;
    const ENDS: design::results::Ends = design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> PageSlot {
        match self.0 {
            crate::world::PageResult::Discarded(_) => PageSlot::Npc,
            crate::world::PageResult::Repaired => PageSlot::Repair,
        }
    }
}

/// One ticked question: its note and the line that holds its box, in its campaign.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TickOwner {
    campaign: Uuid,
    note: Uuid,
    at: usize,
}

design::results::result_scope!(TickOwner, campaign: Uuid);

/// A tick's result lives while its note holds the ticked line where the tick wrote it (the
/// check of the notes after each load, `disk_changed`), until its Undo, or a new tick of that
/// line.
impl design::results::Kept for Tick {
    type Owner = TickOwner;
    const ENDS: design::results::Ends = design::results::Ends::UNDO_WHILE_FILES_MATCH;
    fn owner(&self) -> TickOwner {
        TickOwner {
            campaign: self.campaign,
            note: self.note,
            at: self.at,
        }
    }
}

impl crate::world::OfCampaign for Tick {
    const REFUSED: &'static str = "This tick belongs to another campaign. Nothing was changed.";
    fn campaign(&self) -> Uuid {
        self.campaign
    }
}

/// An answer draft or completed tick, tied to the note and the line that holds its box.
#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Tick {
    campaign: Uuid,
    note: Uuid,
    /// Last known path for a completed tick when a partial index omits its note.
    /// An answer draft resolves the current path at the write.
    #[serde(skip)]
    path: String,
    /// The body line that holds the box, and that line before the tick.
    at: usize,
    #[serde(skip)]
    reconnected: bool,
    line: String,
    answer: String,
    /// The question's words, and the name of the note that holds it: the result says
    /// `“<question>” ticked in <note>.` and its Undo `Undo tick “<question>” in <note>`.
    question: String,
    note_name: String,
}

/// One visit to the answer editor. Even reopening the same question starts a new visit.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AnswerId(Uuid);

impl AnswerId {
    pub fn field(self) -> Uuid {
        self.0
    }
}

pub struct AnswerDraft {
    id: AnswerId,
    tick: Tick,
    pub moved: Option<usize>,
    /// None while the draft is parked, including after recovery.
    from: Option<View>,
    _source: crate::world::texts::AnswerSource,
}

/// A changed question at the same line must not inherit the earlier answer.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Question(Uuid, String, usize);

#[derive(Clone)]
pub struct AnswerTarget(Question, AnswerId);

/// The selected answer normally has its own slot. If the other slot is
/// unreadable, keep all the answers together in the writable one.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum SavedAnswers<T> {
    One(T),
    All { answers: Vec<T> },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AnswerSlots {
    Both,
    Selected,
    Parked,
}

#[derive(Default)]
struct Answers {
    drafts: std::collections::BTreeMap<Question, AnswerDraft>,
    selected: Option<Question>,
    /// Where the parked answers were saved. None after a membership change.
    saved: Option<AnswerSlots>,
    active: splat_content::recovery::Checkpoint<AnswerId>,
}

impl Answers {
    fn current(&self) -> Option<&AnswerDraft> {
        self.drafts.get(self.selected.as_ref()?)
    }

    fn open(&mut self, tick: Tick, from: Option<View>, texts: &crate::world::texts::Texts) {
        let key = tick.question_key();
        self.drafts
            .insert(key.clone(), AnswerDraft::new(tick, from, texts));
        self.select(key);
    }

    fn select(&mut self, key: Question) {
        self.selected = Some(key);
        self.saved = None;
    }

    fn remove(&mut self) -> Option<AnswerDraft> {
        let key = self.selected.take()?;
        let draft = self.drafts.remove(&key);
        self.selected = self.drafts.keys().next().cloned();
        self.saved = None;
        draft
    }

    fn recover(
        &mut self,
        editor: &splat_content::recovery::Editor,
        drafts: &mut splat_content::recovery::Drafts,
        campaign: Uuid,
        texts: &crate::world::texts::Texts,
    ) {
        use splat_content::recovery::Kind;
        // Keep the original slot for the selected draft, including a lone
        // answer from a previous session. Recovery opens no editor.
        let (active, answer) = drafts.claim::<SavedAnswers<Tick>>(editor, Kind::WORLD_ANSWER);
        let (kept, parked) = drafts.claim::<Vec<Tick>>(editor, Kind::WORLD_ANSWERS_KEPT);
        let selected = match answer {
            None => Vec::new(),
            Some(SavedAnswers::One(tick)) => vec![tick],
            Some(SavedAnswers::All { answers }) => answers,
        };
        for tick in parked.into_iter().flatten().chain(selected) {
            if tick.campaign == campaign && !self.drafts.contains_key(&tick.question_key()) {
                self.open(tick, None, texts);
            }
        }
        let slots = match (active.can_write(drafts), kept.can_write(drafts)) {
            (true, true) => AnswerSlots::Both,
            (true, false) => AnswerSlots::Selected,
            (false, true) => AnswerSlots::Parked,
            (false, false) => return,
        };
        let save_set = self.saved.replace(slots) != Some(slots);
        let selected = self
            .selected
            .as_ref()
            .and_then(|key| self.drafts.get(key))
            .filter(|draft| !draft.tick.answer.is_empty());
        let mut capture_selected = |active, drafts: &mut _| {
            self.active
                .capture(active, drafts, selected.map(|draft| draft.id), || {
                    selected.map(|draft| &draft.tick)
                });
        };
        if !save_set {
            if slots == AnswerSlots::Both {
                capture_selected(active, drafts);
            } else {
                active.unchanged(drafts);
            }
            kept.unchanged(drafts);
            return;
        }
        // Restore in this order so the selected answer is last.
        let mut answers: Vec<_> = self
            .drafts
            .iter()
            .filter(|(key, _)| Some(*key) != self.selected.as_ref())
            .map(|(_, draft)| &draft.tick)
            .collect();
        if slots == AnswerSlots::Both {
            capture_selected(active, drafts);
            kept.changes(drafts, !answers.is_empty(), || answers);
        } else {
            answers.extend(selected.map(|draft| &draft.tick));
            if slots == AnswerSlots::Selected {
                active.changes(drafts, !answers.is_empty(), || SavedAnswers::All {
                    answers,
                });
            } else {
                kept.changes(drafts, !answers.is_empty(), || answers);
            }
        }
    }
}

impl AnswerDraft {
    fn new(tick: Tick, from: Option<View>, texts: &crate::world::texts::Texts) -> Self {
        Self {
            id: AnswerId(Uuid::new_v4()),
            moved: None,
            _source: texts.answer_source(tick.campaign, tick.note),
            tick,
            from,
        }
    }

    pub fn id(&self) -> AnswerId {
        self.id
    }

    pub fn target(&self) -> AnswerTarget {
        AnswerTarget(self.tick.question_key(), self.id)
    }

    pub fn words(&self) -> (&str, &str, &str) {
        (&self.tick.note_name, &self.tick.question, &self.tick.answer)
    }
}

pub enum AnswerAction<'a> {
    Edit(&'a str),
    Leave,
    Discard(&'a str),
    Save(&'a ContentIndex, &'a Campaign),
    Reconnect(&'a ContentIndex, &'a Campaign, usize),
}

struct DiscardedAnswer(Tick);

impl design::results::Kept for DiscardedAnswer {
    type Owner = TickOwner;
    const ENDS: design::results::Ends = design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> TickOwner {
        design::results::Kept::owner(&self.0)
    }
}

impl Tick {
    fn question_key(&self) -> Question {
        Question(self.note, self.line.clone(), self.at)
    }

    pub fn reopening(&self) -> bool {
        crate::world::checks::reopening(&self.line)
    }
}

/// Independently paged lists in one note. A window resize changes the number of
/// rows on a page, so history stores row offsets rather than page numbers.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ConnectionPages([usize; Connection::ALL.len()]);

impl Connection {
    pub const ALL: [Connection; 8] = [
        Self::Linked,
        Self::Relationships,
        Self::Here,
        Self::Residents,
        Self::Members,
        Self::History,
        Self::From,
        Self::Also,
    ];
}

impl std::ops::Index<Connection> for ConnectionPages {
    type Output = usize;
    fn index(&self, section: Connection) -> &Self::Output {
        &self.0[section as usize]
    }
}

impl std::ops::IndexMut<Connection> for ConnectionPages {
    fn index_mut(&mut self, section: Connection) -> &mut Self::Output {
        &mut self.0[section as usize]
    }
}

/// What the page's larger part shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Reader,
    Canvases,
    Questions,
    Answer,
    Problems,
}

/// One opening of one draft. Two notes can have the same name, type and place.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct NewId {
    visit: Uuid,
    kind: &'static str,
}

impl NewId {
    pub fn field(self) -> Uuid {
        self.visit
    }

    pub fn kind(self) -> &'static str {
        self.kind
    }
}

struct OpenNew {
    id: NewId,
    form: NewForm,
    focus_name: bool,
}

impl OpenNew {
    fn open(kind: &'static str, form: NewForm) -> Self {
        Self {
            id: NewId {
                visit: Uuid::new_v4(),
                kind,
            },
            form,
            focus_name: true,
        }
    }
}

pub enum NewAction<'a> {
    Name(&'a str),
    Type(&'a str),
    Place(crate::world::SuggestedPlace),
    ClearPlace,
    Continue(&'a str),
    Leave,
    Discard(&'a str, &'a str),
    Create(&'a Campaign, &'a ContentIndex),
}

/// Each choice of New keeps its own fields while another form or card is open.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct NewForm {
    name: String,
    note_type: String,
    place: Option<crate::world::SuggestedPlace>,
}

impl NewForm {
    fn started(&self) -> bool {
        !self.name.is_empty()
            || !self.note_type.is_empty()
            || self.place.as_ref().is_some_and(|place| place.chosen)
    }
}

#[derive(Clone, PartialEq, Eq)]
struct FormSlot {
    campaign: Uuid,
    kind: &'static str,
    // Missing links can open several independent note drafts, even with the same name.
    note: Option<design::memo::Revision>,
}
design::results::result_scope!(FormSlot, campaign: Uuid);

struct DiscardedForm(FormSlot, NewForm);

impl design::results::Kept for DiscardedForm {
    type Owner = FormSlot;
    const ENDS: design::results::Ends = design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> FormSlot {
        self.0.clone()
    }
}

pub struct WorldPage {
    draft_editor: splat_content::recovery::Editor,
    search: String,
    selected: Option<Uuid>,
    pub reader: Reader,
    /// World and Lookup share one result for each newly made note.
    pub creations: crate::world::creation::Creations,
    pub files: crate::world::files::Files,
    /// What only the app can do, for it to take after the page draws.
    pub ask_lookup: Option<String>,
    /// The files the page wrote, for the content index to take in (`Lookup::files_written`).
    pub reload: crate::lookup::Changed,
    new: Option<OpenNew>,
    kept_forms: std::collections::BTreeMap<String, NewForm>,
    discarded_forms: design::Results<FormSlot, DiscardedForm>,
    form_rows: design::results::FooterIndex<Uuid>,
    repair: Option<crate::world::repair::Repair>,
    kept_repairs: Vec<crate::world::repair::Repair>,
    campaign: Option<Uuid>,
    /// The generated NPC: held on its card or in its row, or discarded with an Undo.
    held: HeldNpc,
    /// A refused Save belongs to this card and its proposed file, not its rolled traits.
    card_error: Option<CardError>,
    /// Generate NPC found an existing draft. Clear this on the next card change.
    kept_generated: bool,
    /// The page's result (`Note repaired.` or the NPC's discard), with its order.
    results: design::Results<PageSlot, PageKept>,
    error: Option<PageError>,
    repaired: Option<Uuid>,
    /// Lookup's link found this page holding an unsaved NPC, so Lookup kept its own.
    lookup_kept: bool,
    /// The NPC Lookup holds now, refreshed by the app each frame while `lookup_kept`.
    pub lookup_npc: Option<String>,
    view: View,
    /// The checks for one load of the index.
    checks: Option<(u64, Arc<crate::world::checks::Checks>)>,
    /// Check rows with nothing left that stay in the list (FE4): a row whose page was open when
    /// its last item went. Leaving the page keeps it, so no press moves the list; the next check
    /// of the notes (a new index) ends it.
    kept_empty: Vec<View>,
    /// Repair causes are read and parsed only when the index generation changes.
    broken_details: std::collections::BTreeMap<String, BrokenDetail>,
    /// Ticked questions with a live `Undo tick`.
    ticks: design::Results<TickOwner, Tick>,
    tick_rows: design::results::FooterIndex<(Uuid, Option<Uuid>)>,
    answer_rows: design::results::FooterIndex<(Uuid, Option<Uuid>)>,
    discarded_answers: design::Results<TickOwner, DiscardedAnswer>,
    answers: Answers,
    pub show_resolved: bool,
    pub question_page: (usize, usize),
    pub question_search: String,
    /// Each section remembers its own first visible entry for this visit.
    pub connection_start: ConnectionPages,
    pub problem_pages: crate::world::checks::ProblemPages,
    /// Why the last tick, or its Undo, wrote nothing.
    tick_error: Option<(Uuid, String)>,
    /// The list's groups for one load of the index, one set of search words and one filter. A
    /// frame with none of them changed reads no note (`groups`).
    groups: Option<GroupsKept>,
    /// How this window shows each campaign's list: its folded groups and its filter, by the
    /// campaign's id. Not saved: a new window starts with every group open and no filter.
    lists: std::collections::HashMap<Uuid, ListView>,
    /// A note opened by any way into the list (a press, Open in World, New, a link, Back): the
    /// list shows its row once the index contains it (`take_reveal`).
    reveal: Option<Uuid>,
    /// Show in list is a visit, even though the same note stays open.
    list_visit: u64,
    /// A deliberate jump gets a separate caret and scroll position, even within one note.
    passage: PassageVisit,
    visits: crate::world::passage::Visits<PassageVisit>,
}

/// Keep the original destination after the reader consumes its jump.
type PassageVisit = Option<Arc<Jump>>;

#[derive(Debug, PartialEq)]
struct Jump {
    id: u64,
    target: crate::world::Passage,
}

/// One visit in the window's history. Changing the filter updates this visit in place.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub note: Option<Uuid>,
    list_visit: u64,
    passage: PassageVisit,
    view: View,
    layout: Layout,
    search: String,
    filter: Filter,
    resolved: bool,
    question_page: (usize, usize),
    question_search: String,
    connection_start: ConnectionPages,
}

impl Place {
    /// The visit’s title in the window history. A checks view can still have a note selected.
    pub fn title(&self, index: &ContentIndex) -> Option<String> {
        match self.view {
            View::Canvases => Some("Canvases".into()),
            View::Questions | View::Answer => Some("Questions".into()),
            View::Problems => Some(PROBLEMS_TITLE.into()),
            View::Reader => Some(index.shown_name(index.position(self.note?)?)),
        }
    }

    pub fn passage_detail(&self, index: &ContentIndex) -> Option<String> {
        use crate::world::Passage;
        if self.view != View::Reader {
            return None;
        }
        Some(match &self.passage.as_ref()?.target {
            Passage::Heading(words) => words.clone(),
            Passage::Match { line, column, .. } => format!("Line {line} · character {column}"),
            Passage::Section { index, words } => format!("Section {} · {words}", index + 1),
            Passage::Excerpt(source, term) => {
                let lines = &index.items[index.position(self.note?)?].lines;
                let mut detail = format!("Line {}", source.number + 1);
                if let Ok(at) =
                    lines.binary_search_by_key(&source.number, |line| line.source.number)
                    && lines[at].source == *source
                {
                    let words =
                        lines[at].snippet(term.as_slice(), crate::matching::MATCH_LINE_WIDTH);
                    detail.push_str(&format!(" · {words}"));
                }
                detail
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

fn places_key() -> (u8, String) {
    (1, "Places".into())
}

fn unplaced_key() -> (u8, String) {
    (2, "No place".into())
}

fn directory_key() -> (u8, String) {
    (4, "Directory".into())
}

fn on_tree(index: &ContentIndex, at: usize) -> bool {
    let entry = &index.items[at].entry;
    crate::world::world_type(entry) == crate::world::WorldType::LOCATION
        || index.place_of(entry.id).is_some()
        || index.has_contents(entry.id)
}

impl Layout {
    fn search_scope(self) -> Self {
        match self {
            Self::Types => Self::Places,
            Self::Directory(_) => Self::Directory(None),
            other => other,
        }
    }

    pub fn stories(self) -> bool {
        matches!(self, Self::Storylines | Self::Reminders)
    }

    /// The ordinary World list can update a row in place. A story edit may move the
    /// row to another status or change the set of people and places with reminders.
    pub fn stable_groups(self, index: &ContentIndex, generation: u64) -> bool {
        index.changed_since(generation).is_some_and(|changed| {
            !self.stories()
                || !changed
                    .iter()
                    .any(|&at| crate::world::stories::is_story(&index.items[at]))
        })
    }

    fn groups(self, index: &ContentIndex, search: &str, filter: &Filter) -> WorldGroups {
        let mut groups = WorldGroups::new();
        if self == Self::Storylines {
            let mut stories = Filter::default();
            stories.toggle(
                splat::content::creature_filter::Facet::WorldType,
                "Storyline",
            );
            let matches = index.world_groups_filtered(search, &stories);
            for (at, _) in matches.into_values().flatten() {
                let item = &index.items[at];
                if crate::world::stories::is_story(item)
                    && index.world_facets_of(at).is_some_and(|f| filter.matches(f))
                {
                    groups
                        .entry(crate::world::stories::group(item))
                        .or_default()
                        .push((at, 0));
                }
            }
            return groups;
        }
        if self == Self::Reminders {
            let add = |at: usize| {
                let item = &index.items[at];
                if item.is_private() && crate::world::is_world(item) {
                    groups
                        .entry(index.world_group_key(at))
                        .or_default()
                        .push((at, 0));
                }
            };
            if search.is_empty() && filter.is_empty() {
                index.stories.places().for_each(add);
            } else {
                index
                    .world_groups_filtered(search, filter)
                    .into_values()
                    .flatten()
                    .map(|(at, _)| at)
                    .filter(|&at| index.stories.at(at).next().is_some())
                    .for_each(add);
            }
            return groups;
        }
        if let Self::Directory(scope) = self {
            let contents = scope.map(|scope| index.contents(scope.place, scope.nested));
            let mut rows: Vec<_> = match &contents {
                Some(set) if search.is_empty() && filter.is_empty() => {
                    set.iter().copied().map(|at| (at, 0)).collect()
                }
                _ => index
                    .world_groups_filtered(search, filter)
                    .into_values()
                    .flatten()
                    .filter(|(at, _)| contents.as_ref().is_none_or(|set| set.contains(at)))
                    .map(|(at, _)| (at, 0))
                    .collect(),
            };
            if !rows.is_empty() {
                rows.sort_unstable_by(|&(a, _), &(b, _)| index.compare_items(a, b));
                groups.insert(directory_key(), rows);
            }
            return groups;
        }
        let mut groups = index.world_groups_filtered(search, filter);
        if self == Self::Places && search.is_empty() && filter.is_empty() {
            let (mut tree, mut unplaced): (Vec<usize>, Vec<usize>) = groups
                .into_values()
                .flatten()
                .map(|(at, _)| at)
                .partition(|&at| on_tree(index, at));
            groups = WorldGroups::new();
            if !unplaced.is_empty() {
                index.sort_positions(&mut unplaced);
                groups.insert(
                    unplaced_key(),
                    unplaced.into_iter().map(|at| (at, 0)).collect(),
                );
            }
            if !tree.is_empty() {
                index.sort_positions(&mut tree);
                groups.insert(places_key(), index.location_tree(&tree));
            }
        }
        groups
    }
}

/// How the window shows one campaign's World list.
#[derive(Clone, Default)]
struct ListView {
    layout: Layout,
    /// Outline and Directory share the notes, but keep separate queries.
    /// The journal and its places do too.
    searches: std::collections::HashMap<Layout, (String, Filter)>,
    outline: Layout,
    stories: Option<Layout>,
    /// The groups the DM folded, by their key in `WorldGroups`.
    folded: std::collections::BTreeSet<(u8, String)>,
    closed_places: std::collections::HashSet<Uuid>,
    /// Branches to update in the virtual list, including ancestors opened by a reveal.
    branch_changes: Vec<Uuid>,
    /// Counts the changes of `folded`, so a list's rows know a fold without a copy of it.
    folds: u64,
    filter: Filter,
    /// The note the filter last let in to show it (`take_reveal`), named under the bar until
    /// the DM changes the filter.
    widened: Option<String>,
}

#[cfg(test)]
thread_local! {
    /// Searches of the notes for the list's groups (`WorldPage::groups`), for a check.
    static GROUP_SEARCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The list's groups, and the index load and search words they were found for.
struct GroupsKept {
    layout: Layout,
    generation: u64,
    search: String,
    filter: Filter,
    can_name_note: bool,
    groups: Arc<WorldGroups>,
}

/// One unreadable note's row words.
struct BrokenDetail {
    /// The row's second line.
    cause: String,
    /// The whole sentence, on hover.
    hover: String,
}

/// For a test without a window (`world::Reader`'s default).
#[cfg(test)]
impl Default for WorldPage {
    fn default() -> Self {
        Self::with_world_notes(&Default::default())
    }
}

impl WorldPage {
    pub fn with_world_notes(notes: &crate::world::texts::WorldNotes) -> Self {
        Self {
            draft_editor: Default::default(),
            search: Default::default(),
            selected: None,
            reader: notes.reader(),
            creations: Default::default(),
            files: Default::default(),
            ask_lookup: None,
            reload: Default::default(),
            new: None,
            kept_forms: Default::default(),
            discarded_forms: Default::default(),
            repair: None,
            kept_repairs: Default::default(),
            campaign: None,
            held: Default::default(),
            card_error: None,
            kept_generated: false,
            results: Default::default(),
            error: None,
            repaired: None,
            lookup_kept: false,
            lookup_npc: None,
            view: Default::default(),
            checks: None,
            kept_empty: Default::default(),
            broken_details: Default::default(),
            ticks: Default::default(),
            tick_rows: Default::default(),
            form_rows: Default::default(),
            answer_rows: Default::default(),
            discarded_answers: Default::default(),
            answers: Answers::default(),
            show_resolved: false,
            question_page: (0, 0),
            question_search: String::new(),
            connection_start: Default::default(),
            problem_pages: Default::default(),
            tick_error: None,
            groups: None,
            lists: Default::default(),
            reveal: None,
            list_visit: 0,
            passage: None,
            visits: Default::default(),
        }
    }

    /// Restoring never creates a note or saves a repair. A held NPC stays in its row
    /// when the DM was also working on a new note.
    pub fn recover(
        &mut self,
        drafts: &mut splat_content::recovery::Drafts,
        campaign: &Campaign,
        index: Option<&ContentIndex>,
    ) {
        use std::collections::BTreeMap;
        if drafts.campaign() != Some(campaign.id) {
            return;
        }
        self.set_campaign(campaign.id);
        self.reader.recover(
            drafts,
            splat_content::recovery::Kind::WORLD_READER,
            campaign,
            index,
        );
        self.reader.recover_texts(drafts, campaign);
        let (npc, npc_work) =
            drafts.claim::<Held>(&self.draft_editor, splat_content::recovery::Kind::WORLD_NPC);
        if let Some(held) = npc_work
            && !self.has_generated()
        {
            self.move_held(HeldMove::Rolled(OpenCard::new(held)));
            self.leave_card();
        }
        npc.changes(drafts, self.has_generated(), || self.held.held());

        self.answers
            .recover(&self.draft_editor, drafts, campaign.id, self.reader.texts());

        let (kept, kept_work) = drafts.claim(
            &self.draft_editor,
            splat_content::recovery::Kind::WORLD_NEW_KEPT,
        );
        if let Some(forms) = kept_work
            && self.kept_forms.is_empty()
        {
            self.kept_forms = forms;
        }
        kept.changes(drafts, !self.kept_forms.is_empty(), || &self.kept_forms);
        let (place, place_work) = drafts.claim(
            &self.draft_editor,
            splat_content::recovery::Kind::WORLD_NEW_PLACE,
        );
        let (new_note, new_note_work) = drafts.claim::<(Option<String>, String, String)>(
            &self.draft_editor,
            splat_content::recovery::Kind::WORLD_NEW,
        );
        if let Some((kind, name, note_type)) = new_note_work
            && self.new.as_ref().is_none_or(|open| !open.form.started())
        {
            // An older draft can have no kind, or a Type hidden by switching
            // to a different kind. Open Note whenever it needs both fields.
            let kind = crate::world::BUILTINS
                .iter()
                .find(|entry| note_type.is_empty() && Some(entry.key) == kind.as_deref())
                .map_or("note", |entry| entry.key);
            let form = NewForm {
                name,
                note_type,
                place: place_work,
            };
            self.new = Some(OpenNew {
                focus_name: false,
                ..OpenNew::open(kind, form)
            });
        }
        let creating = self.new.as_ref().filter(|open| open.form.started());
        new_note.changes(drafts, creating.is_some(), || {
            creating.map(|open| (Some(open.id.kind), &open.form.name, &open.form.note_type))
        });
        let current = creating.and_then(|open| open.form.place.as_ref());
        place.changes(drafts, current.is_some(), || current);

        let (repair, repair_work) = drafts.claim::<BTreeMap<String, (String, String)>>(
            &self.draft_editor,
            splat_content::recovery::Kind::WORLD_REPAIRS,
        );
        if let Some(mut repairs) = repair_work {
            for open in self.repair.iter_mut().chain(&mut self.kept_repairs) {
                if let Some(words) = repairs.remove(&open.path)
                    && !open.dirty()
                {
                    *open = crate::world::repair::Repair::from_draft(
                        campaign,
                        open.path.clone(),
                        words,
                    );
                }
            }
            self.kept_repairs
                .extend(repairs.into_iter().map(|(path, words)| {
                    crate::world::repair::Repair::from_draft(campaign, path, words)
                }));
        }
        let repairs: BTreeMap<_, _> = self
            .repair
            .iter()
            .chain(&self.kept_repairs)
            .filter_map(crate::world::repair::Repair::snapshot)
            .collect();
        repair.changes(drafts, !repairs.is_empty(), || repairs);
    }

    /// All file reads and repair parsing stay behind this generation check.
    fn refresh_checks(
        &mut self,
        index: &ContentIndex,
        mut read: impl FnMut(&str) -> Option<Result<String, FileFault>>,
    ) {
        if self
            .checks
            .as_ref()
            .is_some_and(|(generation, _)| *generation == index.generation())
        {
            return;
        }
        // Made with the index on its own thread: taking them here costs nothing.
        self.checks = Some((index.generation(), Arc::clone(index.world_checks())));
        self.kept_empty.clear();
        // A tick's Undo lives while its note holds the ticked line where the tick wrote it.
        self.ticks.disk_changed(|tick| {
            if self.campaign != Some(tick.campaign) {
                return true;
            }
            if let Some(at) = index.position(tick.note) {
                tick.path.clone_from(&index.items[at].entry.path);
            }
            read(&tick.path).is_none_or(|read| match read {
                Ok(text) => decide_file(&text, tick.at, &tick.line, &tick.answer, false).is_some(),
                Err(fault) => !matches!(
                    fault.kind,
                    crate::world::file_fault::Kind::Gone | crate::world::file_fault::Kind::NotText
                ),
            })
        });
        self.broken_details = index
            .broken_world
            .iter()
            .map(|(path, problem)| {
                let detail = match read(path) {
                    // The system's words stay out of the list; the repair pane keeps them.
                    Some(Err(fault)) => BrokenDetail {
                        cause: fault.cause().to_owned(),
                        hover: fault.headline(),
                    },
                    text => BrokenDetail {
                        cause: text
                            .and_then(Result::ok)
                            .and_then(|text| {
                                crate::content_workspace::repair_problem(path, &text).0
                            })
                            .unwrap_or_else(|| problem.clone()),
                        hover: problem.clone(),
                    },
                };
                (path.clone(), detail)
            })
            .collect();
    }

    pub fn dirty(&self) -> bool {
        self.dirty_repairs().next().is_some()
    }

    /// A recovered repair can still need attention after its file stops appearing as broken.
    pub fn dirty_repairs(&self) -> impl Iterator<Item = &str> {
        self.repair
            .iter()
            .chain(&self.kept_repairs)
            .filter(|repair| repair.dirty())
            .map(|repair| repair.path.as_str())
    }

    pub fn keep_repair(&mut self) {
        if let Some(repair) = self.repair.take() {
            self.kept_repairs.push(repair);
        }
    }

    /// A campaign change is blocked while a draft or a generated NPC is unsaved, so these
    /// belong to the campaign that was open.
    fn set_campaign(&mut self, id: Uuid) {
        if self.campaign != Some(id) {
            self.campaign = Some(id);
            self.files.switch();
            self.cancel_new();
            self.kept_forms.clear();
            self.error = None;
            self.answers = Answers::default();
            self.set_view(View::Reader);
            self.show_resolved = false;
            self.question_page = (0, 0);
            self.question_search.clear();
            self.connection_start = ConnectionPages::default();
            self.problem_pages = Default::default();
            self.search.clear();
            self.selected = None;
            self.reveal = None;
            self.repair = None;
            self.kept_repairs.clear();
            // Typed Log lines are kept, by campaign; the switch guard counts them as unsaved.
            self.reader.keep_log_lines();
            self.move_held(HeldMove::Drop);
            // The ticks' store keeps them: each shows only in its own campaign (`TickOwner`), and
            // a campaign change is none of a tick's end events.
            self.tick_error = None;
        }
    }

    pub fn reveal(&mut self, campaign: Uuid, id: Uuid) {
        self.set_campaign(campaign);
        self.open_note(id);
    }

    /// Opens a note in the reader. A held NPC goes to its row above the reader.
    fn open_note(&mut self, id: Uuid) {
        if self.selected != Some(id) {
            self.connection_start = ConnectionPages::default();
            self.passage = self.visits.resume(self.campaign, id);
        }
        self.selected = Some(id);
        self.reveal = Some(id);
        self.open_view(View::Reader);
    }

    /// A new view takes the whole pane. Keep unfinished work for a return visit.
    fn open_view(&mut self, view: View) {
        self.set_view(view);
        self.keep_repair();
        self.hide_new();
        self.leave_card();
        self.error = None;
    }

    /// Another view takes the pane (`HeldMove::Leave`).
    fn leave_card(&mut self) {
        self.move_held(HeldMove::Leave);
    }

    fn move_held(&mut self, act: HeldMove) {
        self.kept_generated = false;
        self.held = std::mem::take(&mut self.held).step(act);
        if !self.has_generated() {
            self.card_error = None;
        }
    }

    /// An unsaved generated NPC, which Lookup's link must not replace.
    pub fn has_generated(&self) -> bool {
        self.held.held().is_some()
    }

    /// The name of the unsaved generated NPC, for the app's list of unsaved work.
    pub fn held_npc(&self) -> Option<&str> {
        self.held.held().map(|held| held.npc.name.as_str())
    }

    /// The rail's link to the held NPC: its card becomes the view.
    pub fn open_held(&mut self) {
        self.show_held();
    }

    /// Lookup's link kept Lookup's NPC because this page holds its own. The page opens on
    /// its own card.
    pub fn lookup_kept(&mut self) {
        self.lookup_kept = true;
        self.show_held();
    }

    /// The held NPC's card becomes the view again.
    fn show_held(&mut self) {
        if self.held.held().is_some() {
            self.set_view(View::Reader);
            self.keep_repair();
            self.hide_new();
            self.error = None;
            self.move_held(HeldMove::Show);
        }
    }

    /// Whether the app should tell this page which NPC Lookup holds.
    pub fn wants_lookup_npc(&self) -> bool {
        self.lookup_kept
    }

    /// The NPC Lookup holds now. When Lookup lets it go, the reason line goes too.
    pub fn set_lookup_npc(&mut self, name: Option<String>) {
        self.lookup_kept &= name.is_some();
        self.lookup_npc = name;
    }

    /// Lookup's generated NPC, with the full help for using the campaign's own names.
    pub fn show_generated(&mut self, card: OpenCard<crate::lookup::GeneratedCard>) {
        self.set_campaign(card.current().campaign);
        self.set_view(View::Reader);
        self.keep_repair();
        self.hide_new();
        self.error = None;
        self.lookup_kept = false;
        self.hold_card(card);
    }

    fn hold_card(&mut self, card: OpenCard<crate::lookup::GeneratedCard>) {
        self.move_held(HeldMove::Rolled(card.map(|card| Held {
            place: card.place,
            npc: card.npc,
            problems: card.problems,
            sources: card.sources,
        })));
    }

    pub fn open_repair(&mut self, campaign: &Campaign, path: &str) {
        self.set_campaign(campaign.id);
        self.set_view(View::Reader);
        self.keep_repair();
        let loaded = if let Some(at) = self.kept_repairs.iter().position(|r| r.path == path) {
            Ok(self.kept_repairs.remove(at))
        } else {
            crate::world::repair::Repair::open(campaign, path)
        };
        match loaded {
            Ok(repair) => {
                self.repair = Some(repair);
                self.error = None;
                self.hide_new();
                self.leave_card();
            }
            Err(crate::world::repair::OpenError::Words(error)) => self.error = Some(error.into()),
            Err(crate::world::repair::OpenError::Unread(fault)) => {
                // The pane is about this file now, as an opened repair would be.
                self.error = Some(PageError::Unread(Unread {
                    fault,
                    seen: None,
                    again: false,
                }));
                self.hide_new();
                self.leave_card();
            }
        }
    }

    /// An explicit Directory scope remains the parent when the newly made note opens.
    pub fn place_for_new(
        &self,
        index: &ContentIndex,
        source: Option<Uuid>,
    ) -> Option<crate::world::SuggestedPlace> {
        let id = match self.layout() {
            Layout::Directory(Some(scope)) => scope.place,
            _ => source?,
        };
        crate::world::SuggestedPlace::of(index, id)
    }

    /// Opening a form keeps a held NPC in its row. Generate NPC shows the held
    /// NPC's card, where Reroll rolls another.
    fn begin_new(&mut self, kind: &'static str, index: Option<&ContentIndex>) {
        if kind == "generate" && self.held.held().is_some() {
            self.show_held();
            self.kept_generated = true;
            return;
        }
        self.set_view(View::Reader);
        self.error = None;
        self.keep_repair();
        self.hide_new();
        if kind != "generate" {
            let form = self.kept_forms.remove(kind).unwrap_or_else(|| NewForm {
                place: index.and_then(|index| self.place_for_new(index, self.selected)),
                ..NewForm::default()
            });
            self.new = Some(OpenNew::open(kind, form));
            self.leave_card();
        } else if let Some(index) = index {
            self.roll(index);
        }
    }

    /// Only a fresh generation chooses a place. Rerolls keep the card's place.
    fn roll(&mut self, index: &ContentIndex) {
        let tables = index.npc_tables();
        match crate::npc_generator::roll(&tables) {
            Ok(npc) => {
                let place = self.place_for_new(index, self.selected).map(Arc::new);
                self.move_held(HeldMove::Rolled(OpenCard::new(Held {
                    place,
                    npc,
                    problems: tables.problems,
                    sources: tables.sources,
                })));
            }
            Err(error) => self.error = Some(error.into()),
        }
    }

    /// Whether the held NPC's card is the view.
    fn card_shown(&self) -> bool {
        self.held.card().is_some()
    }

    /// The page's result, while its own state holds: the discarded NPC while no NPC is held,
    /// `Note repaired.` while the repaired note is open.
    fn page_messages<'f>(
        &self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, crate::world::FooterAct>,
        open: Option<Uuid>,
    ) {
        for (owner, visible) in [
            (PageSlot::Npc, matches!(self.held, HeldNpc::Discarded(_))),
            (PageSlot::Repair, open.is_some() && self.repaired == open),
        ] {
            if visible && let Some(shown) = self.results.get(&owner) {
                messages.kept(shown.outcome(frame, |kept| kept.0.outcome()));
            }
        }
    }

    /// `Undo discard`: the same NPC, with its table facts, on its card again.
    fn undo_discard(&mut self) {
        if matches!(self.held, HeldNpc::Discarded(_)) {
            self.move_held(HeldMove::UndoDiscard);
            self.show_held();
        }
    }

    /// Tick the question at this place in Open questions: one character of its note, at the
    /// line its box was drawn from, as read. A changed line, or an open edit form of the note,
    /// writes nothing and says why in the pane's footer.
    pub fn question(
        &self,
        index: &ContentIndex,
        found: &crate::world::checks::Found,
    ) -> Option<Tick> {
        let (at, line) = found.open_box.clone()?;
        let item = &index.items[found.page];
        let campaign = self.campaign?;
        let tick = Tick {
            campaign,
            note: item.entry.id,
            path: String::new(),
            at,
            reconnected: false,
            line,
            answer: String::new(),
            question: found.words.clone(),
            note_name: index.shown_name(found.page),
        };
        (self.can_tick(&tick) && crate::world::edit::editable_text(item, index)).then_some(tick)
    }

    /// Recheck at dispatch. A checkbox drawn before Answer opened must not bypass its draft.
    fn can_tick(&self, tick: &Tick) -> bool {
        self.campaign == Some(tick.campaign)
            && self
                .matching_answer(tick.note, tick.at, &tick.line)
                .is_none()
    }

    pub fn start_answer(&mut self, tick: Tick) -> bool {
        if self.view == View::Answer || tick.reopening() || !self.can_tick(&tick) {
            return false;
        }
        self.discarded_answers
            .owner_changed(&design::results::Kept::owner(&tick));
        let from = self.begin_answer(tick.note);
        self.answers.open(tick, Some(from), self.reader.texts());
        true
    }

    /// Open a note's own question in place. Questions opened from the list
    /// keep its search and paging until the editor closes.
    fn begin_answer(&mut self, note: Uuid) -> View {
        let from = self.view;
        if from == View::Reader && self.selected == Some(note) {
            self.leave_answer();
        } else {
            self.open_view(View::Answer);
        }
        self.show_resolved = false;
        from
    }

    fn draft_for(
        &self,
        index: &ContentIndex,
        found: &crate::world::checks::Found,
    ) -> Option<&AnswerDraft> {
        let (at, line) = found.open_box.as_ref()?;
        self.matching_answer(index.items[found.page].entry.id, *at, line)
    }

    fn matching_answer(&self, note: Uuid, at: usize, line: &str) -> Option<&AnswerDraft> {
        let key = |at| Question(note, line.to_owned(), at);
        self.answers.drafts.get(&key(at)).or_else(|| {
            let mut same = self.answers.drafts.range(key(0)..=key(usize::MAX));
            let (_, draft) = same.next()?;
            same.next().is_none().then_some(draft)
        })
    }

    pub fn answer_count(&self) -> usize {
        self.answers.drafts.len()
    }

    /// The editor reports the byte of a live task in its own text. Its line
    /// numbers omit the title and front matter used by the question index.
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
        let prefix =
            entry.body.len() - crate::world::edit::editor_body(&entry.body, &entry.name).len();
        let number = body[..at].bytes().filter(|b| *b == b'\n').count();
        let Some((_, line)) = crate::world::lines::lines(body, "", &Default::default())
            .into_iter()
            .filter_map(|task| task.open_box)
            .find(|(n, _)| *n == number)
        else {
            return false;
        };
        let Some(draft) =
            self.matching_answer(note, number + entry.body[..prefix].lines().count(), &line)
        else {
            return false;
        };
        if draft.from.is_some() && (inline || draft.tick.answer.is_empty()) {
            return true;
        }
        let target = draft.target();
        self.open_view(View::Questions);
        self.resume_answer(&target)
    }

    pub fn answer_for(
        &self,
        index: &ContentIndex,
        found: &crate::world::checks::Found,
    ) -> Option<AnswerTarget> {
        self.draft_for(index, found).map(AnswerDraft::target)
    }

    pub fn inline_answer(
        &self,
        index: &ContentIndex,
        found: &crate::world::checks::Found,
    ) -> Option<&AnswerDraft> {
        self.draft_for(index, found)
            .filter(|draft| self.view == View::Reader && draft.from == Some(View::Reader))
    }

    /// Also reachable when a question is no longer in the index, for example
    /// after an outside editor removed the source line.
    pub fn answer_neighbours(&self) -> Option<(Option<AnswerTarget>, Option<AnswerTarget>)> {
        use std::ops::Bound::{Excluded, Unbounded};
        let current = self.answers.selected.as_ref()?;
        let drafts = &self.answers.drafts;
        let previous = drafts
            .range(..current)
            .next_back()
            .map(|(_, draft)| draft.target());
        let next = drafts
            .range((Excluded(current), Unbounded))
            .next()
            .map(|(_, draft)| draft.target());
        (drafts.len() > 1).then_some((previous, next))
    }

    fn parked_answer(&self, target: &AnswerTarget) -> Option<&AnswerDraft> {
        self.answers
            .drafts
            .get(&target.0)
            .filter(|draft| draft.id == target.1 && draft.from.is_none())
    }

    pub fn select_answer(&mut self, target: &AnswerTarget) -> bool {
        if self.view != View::Questions || self.parked_answer(target).is_none() {
            return false;
        }
        self.answers.select(target.0.clone());
        true
    }

    pub fn resume_answer(&mut self, target: &AnswerTarget) -> bool {
        if !matches!(self.view, View::Reader | View::Questions) {
            return false;
        }
        let Some(draft) = self.parked_answer(target) else {
            return false;
        };
        let from = self.begin_answer(draft.tick.note);
        let Some(draft) = self.answers.drafts.get_mut(&target.0) else {
            return false;
        };
        draft.id = AnswerId(Uuid::new_v4());
        draft.from = Some(from);
        self.answers.select(target.0.clone());
        true
    }

    pub fn answer(&self) -> Option<&AnswerDraft> {
        self.answers.current()
    }

    pub fn answering_from_note(&self) -> bool {
        self.answer()
            .is_some_and(|draft| draft.from == Some(View::Reader))
            && self.selected.is_some()
    }

    /// Leaving releases a blank field. A written answer stays in the pager
    /// but callbacks from its former editor can no longer change it.
    fn leave_answer(&mut self) {
        if let Some(key) = self.answers.selected.as_ref()
            && let Some(draft) = self.answers.drafts.get_mut(key)
            && draft.from.take().is_some()
            && draft.tick.answer.is_empty()
        {
            self.answers.remove();
        }
    }

    fn set_view(&mut self, view: View) {
        self.leave_answer();
        self.view = view;
    }

    pub fn answer_action(&mut self, id: AnswerId, action: AnswerAction<'_>) {
        let Some(key) = self.answers.selected.as_ref() else {
            return;
        };
        let Some(draft) = self
            .answers
            .drafts
            .get_mut(key)
            .filter(|draft| draft.id == id)
        else {
            return;
        };
        let Some(from) = draft.from else { return };
        match action {
            AnswerAction::Edit(words) => {
                words.clone_into(&mut draft.tick.answer);
                self.answers.active = Default::default();
                if self.answers.saved != Some(AnswerSlots::Both) {
                    self.answers.saved = None;
                }
            }
            AnswerAction::Leave => self.set_view(from),
            AnswerAction::Discard(words) => {
                if draft.tick.answer == words {
                    self.discarded_answers
                        .record(DiscardedAnswer(draft.tick.clone()));
                    self.cancel_answer();
                }
            }
            AnswerAction::Save(index, campaign) | AnswerAction::Reconnect(index, campaign, _) => {
                let mut tick = draft.tick.clone();
                if let AnswerAction::Reconnect(_, _, at) = action {
                    if draft.moved != Some(at) {
                        return;
                    }
                    tick.at = at;
                    tick.reconnected = true;
                }
                tick.answer = tick.answer.trim().to_owned();
                if !tick.answer.is_empty() && self.commit_tick(index, campaign, tick) {
                    self.cancel_answer();
                }
            }
        }
    }

    fn cancel_answer(&mut self) {
        if let Some(from) = self.answers.remove().and_then(|draft| draft.from) {
            self.set_view(from);
        }
    }

    pub fn decide(&mut self, index: &ContentIndex, campaign: &Campaign, tick: Tick) -> bool {
        self.can_tick(&tick) && self.commit_tick(index, campaign, tick)
    }

    fn commit_tick(&mut self, index: &ContentIndex, campaign: &Campaign, mut tick: Tick) -> bool {
        match Self::write_tick(&self.reader, campaign, index, &tick, true) {
            Ok(path) => tick.path = path.to_owned(),
            Err(error) => {
                if !tick.answer.is_empty()
                    && let Some(at) = index.position(tick.note)
                    && let Some(draft) = self
                        .answers
                        .selected
                        .as_ref()
                        .and_then(|key| self.answers.drafts.get_mut(key))
                {
                    draft.moved = crate::world::file_fault::read_note(
                        &campaign.path,
                        &index.items[at].entry.path,
                    )
                    .ok()
                    .and_then(|file| crate::world::checks::unique_task(&file, &tick.line))
                    .filter(|at| *at != draft.tick.at);
                }
                self.tick_error = Some((tick.note, error));
                return false;
            }
        }
        self.tick_error = None;
        self.reload.add(index.changed_note(tick.note));
        self.discarded_answers
            .owner_changed(&design::results::Kept::owner(&tick));
        self.ticks.record(tick);
        true
    }

    /// Undo still checks the whole line that the action wrote.
    fn untick(
        &mut self,
        index: &ContentIndex,
        campaign: &Campaign,
        ticket: crate::design::results::Ticket,
    ) {
        let reader = &self.reader;
        let result = self.ticks.undo_by(ticket, |tick| {
            Self::write_tick(reader, campaign, index, tick, false)
                .map_err(|error| (tick.note, error))
        });
        match result {
            Ok(_) => {
                self.tick_error = None;
                self.reload.add(crate::lookup::Changed::Everything);
            }
            Err(crate::design::results::ByTicket::Failed(error)) => self.tick_error = Some(error),
            Err(crate::design::results::ByTicket::Gone) => {}
        }
    }

    /// Set one question's box in its note through the World's one write path, which writes
    /// only when the file still holds what this act read.
    fn write_tick<'a>(
        reader: &Reader,
        campaign: &Campaign,
        index: &'a ContentIndex,
        tick: &Tick,
        done: bool,
    ) -> Result<&'a str, String> {
        let campaign = crate::world::owned(tick, campaign)?.campaign();
        let at = index
            .position(tick.note)
            .ok_or("Splat cannot find the note for this question. Reload and try again.")?;
        let item = &index.items[at];
        let name = &item.entry.name;
        if reader.editing(item.entry.id, campaign)
            || reader.edited_elsewhere.contains(&item.entry.id)
        {
            return Err(format!("Save or discard your edit of {name} first."));
        }
        if !crate::world::edit::editable_text(item, index) {
            return Err(format!(
                "Check the copies of {name} first. Nothing was written."
            ));
        }
        reader.write_question(
            campaign,
            item,
            (tick.at, tick.reconnected),
            &tick.line,
            &tick.answer,
            done,
        )?;
        Ok(&item.entry.path)
    }

    /// Open questions' footer: each tick's result with its Undo, newest first (`Done` with
    /// `Verb::Tick`: one verb for the result and its Undo), then why the last tick wrote nothing.
    fn questions_messages<'f>(
        &self,
        frame: &'f PaneFrame,
        messages: &mut Messages<'f, crate::world::FooterAct>,
        campaign: &Campaign,
        note: Option<Uuid>,
    ) {
        let key = (campaign.id, note);
        if self.view != View::Answer {
            let rows = self
                .answer_rows
                .get(self.discarded_answers.revision(), key, || {
                    self.discarded_answers
                        .positions(&campaign.id)
                        .filter_map(|(at, shown)| {
                            note.is_none_or(|id| id == shown.value().0.note)
                                .then_some(at)
                        })
                        .collect()
                });
            for shown in self.discarded_answers.visible(frame, &rows) {
                messages.kept(shown.outcome(frame, |answer| {
                    crate::world::discarded_outcome(
                        &answer.0.question,
                        crate::world::FooterAct::UndoAnswerDraft,
                    )
                }));
            }
        }
        let rows = self.tick_rows.get(self.ticks.revision(), key, || {
            self.ticks
                .positions(&campaign.id)
                .filter_map(|(at, shown)| {
                    note.is_none_or(|id| id == shown.value().note).then_some(at)
                })
                .collect()
        });
        for shown in self.ticks.visible(frame, &rows) {
            messages.kept(shown.outcome(frame, |tick| {
                Done::new(
                    if tick.reopening() {
                        Verb::Reopen
                    } else if tick.answer.is_empty() {
                        Verb::Tick
                    } else {
                        Verb::Answer
                    },
                    format!("\u{201c}{}\u{201d}", tick.question),
                )
                .within(tick.note_name.clone())
                .undo(crate::world::FooterAct::Untick)
                .into()
            }));
        }
        if let Some((owner, error)) = &self.tick_error
            && note.is_none_or(|note| note == *owner)
        {
            messages.outcome(FaultMessage::new(&crate::world::ReaderFault::Action(
                error.clone(),
            )));
        }
    }
}

/// One row of the list of notes, as any view draws it.
#[derive(PartialEq)]
pub struct ListRow {
    pub position: usize,
    pub id: Uuid,
    /// The row's title: the note's name, or its file's name when two notes share it.
    pub name: String,
    /// The second line (a fault, a date and status, a file), or empty for a one-line row.
    pub detail: String,
    /// The part of `detail` that stays beside a search's match line: the fault, or the file
    /// that tells two notes of one name apart. Empty for none.
    pub kept: String,
    /// The short form of a fault's words, when the whole does not fit.
    pub narrow: Option<String>,
    /// Its depth under its group: one `S` step each.
    pub depth: usize,
    /// The note's path, on hover.
    pub path: String,
}

/// One group of the list: its kind (3 is a folder), its title and its rows.
pub struct ListGroup {
    pub show_heading: bool,
    /// The group's identity, for its fold (`WorldPage::set_folded`).
    pub key: (u8, String),
    pub folder: bool,
    pub title: String,
    /// How many notes it holds, also while it is folded.
    pub count: usize,
    /// Places keeps its entire tree so folding a branch never rebuilds unrelated rows.
    /// Other layouts leave out the rows of folded groups.
    pub rows: Vec<ListRow>,
}

/// What the page's larger part shows now, in the order `show` decides it.
pub enum Pane {
    Canvases,
    Repair,
    Unread,
    /// A creation form, the held NPC's card, or the page's error in place of the body.
    Creation,
    Checks(View),
    /// The note at this place in the index.
    Note(usize),
    /// No note open.
    Empty,
}

/// A press in the held NPC's card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardAct {
    Save,
    Again,
    /// `Undo reroll`: the card before its last roll.
    UndoReroll,
    /// One part rolled again; the others stay.
    Reroll(crate::npc_generator::Part),
    Discard,
}

/// The held NPC's card as data.
pub struct CardView {
    pub kept_generated: bool,
    pub npc: crate::npc_generator::Generated,
    pub problems: Vec<crate::npc_generator::TableProblem>,
    pub sources: Vec<String>,
    pub destination: Result<String, String>,
    /// `<name> is not saved. It is in Lookup. …`, while Lookup keeps its own NPC.
    pub kept_in_lookup: Option<String>,
    /// The card offers `Undo reroll`.
    pub can_undo_reroll: bool,
}

/// The unreadable note's pane as data.
pub struct UnreadView {
    pub path: String,
    pub file: String,
    /// The fault and its recovery, the words of its message.
    pub words: String,
    /// The system's own words, in Technical details.
    pub system: String,
}

/// The page's view of the World, for the GPUI page, and its acts.
impl WorldPage {
    /// The list's search words.
    pub fn search(&self) -> &str {
        &self.search
    }

    pub fn set_search(&mut self, words: &str) {
        words.clone_into(&mut self.search);
    }

    /// The page belongs to this campaign: a new one starts the page again (`set_campaign`), and
    /// a reason line about Lookup's NPC ends with the NPC it explains.
    pub fn follow_campaign(&mut self, campaign: Uuid) {
        self.set_campaign(campaign);
        if self.held.held().is_none() {
            self.lookup_kept = false;
            self.lookup_npc = None;
        }
    }

    /// The checks of the notes, read once per load of the index; `campaign` is the folder the
    /// repairs read from.
    pub fn refresh(&mut self, index: &ContentIndex, campaign: &Campaign) {
        if let Some(error) = &mut self.card_error
            && let Some(held) = self.held.held()
            && (held.npc.name != error.name
                || self
                    .checks
                    .as_ref()
                    .is_none_or(|(seen, _)| *seen != index.generation()))
        {
            if held.path(index) == error.path {
                error.name.clone_from(&held.npc.name);
            } else {
                self.card_error = None;
            }
        }
        self.refresh_checks(index, |path| {
            crate::library::note_path(&campaign.path, path)
                .ok()
                .map(|file| {
                    std::fs::read_to_string(file).map_err(|error| FileFault::read(path, &error))
                })
        });
    }

    /// The header's count words: `3 notes`, `2 notes need fixing`, `1 note cannot be read`,
    /// each when it is not zero.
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

    /// The list's groups for the search words: found again only when the index loads again or
    /// the words change.
    pub fn groups(&mut self, index: &ContentIndex) -> Arc<WorldGroups> {
        let search = self.search.trim().to_lowercase();
        let generation = index.generation();
        let layout = self.layout();
        let filter = self.filter();
        match &mut self.groups {
            Some(kept)
                if kept.layout == layout
                    && kept.generation == generation
                    && kept.search == search
                    && kept.filter == filter =>
            {
                kept.groups.clone()
            }
            // A patch keeps every note's group and place in it (`ContentIndex::follow_step`):
            // with no words and no filter, the groups stay as they were.
            Some(kept)
                if kept.layout == layout
                    && search.is_empty()
                    && filter.is_empty()
                    && kept.search.is_empty()
                    && kept.filter.is_empty()
                    && layout.stable_groups(index, kept.generation) =>
            {
                kept.generation = generation;
                kept.groups.clone()
            }
            _ => {
                #[cfg(test)]
                GROUP_SEARCHES.with(|count| count.set(count.get() + 1));
                let groups = Arc::new(layout.groups(index, &search, &filter));
                // A mention in prose should not force the DM to type the name
                // again. Check the matching rows once when the query changes.
                let can_name_note = crate::world::valid_note_name(&search)
                    && !index.has_file_named(&search)
                    && filter.is_empty()
                    && !crate::lookup::filters::Query::parse(&search).filtered()
                    && !groups
                        .values()
                        .flatten()
                        .any(|&(at, _)| index.items[at].name_match(&search).is_some());
                self.groups = Some(GroupsKept {
                    layout,
                    generation,
                    search,
                    filter,
                    can_name_note,
                    groups: groups.clone(),
                });
                groups
            }
        }
    }

    pub fn layout(&self) -> Layout {
        self.list_view()
            .map_or(Layout::default(), |view| view.layout)
    }

    pub fn show_outline(&mut self) {
        self.show_list(self.list_view().map_or(Layout::Places, |view| view.outline));
    }

    /// A canvas uses the space of both columns. Leave the list, its search and
    /// the selected note together so a return to the list restores all three.
    pub fn show_canvases(&mut self) {
        self.open_view(View::Canvases);
    }

    pub fn show_journal(&mut self, index: &ContentIndex) {
        let layout = self
            .list_view()
            .and_then(|v| v.stories)
            .unwrap_or(Layout::Storylines);
        self.show_stories(layout, index);
    }

    pub fn show_stories(&mut self, layout: Layout, index: &ContentIndex) {
        self.show_list(layout);
        if self.selected.is_none() && matches!(self.pane(index), Pane::Empty) {
            let groups = self.groups(index);
            if let Some(&(at, _)) = groups.values().flatten().next() {
                self.open_note(index.items[at].entry.id);
            }
        }
    }

    pub fn show_list(&mut self, layout: Layout) {
        if let Some(campaign) = self.campaign {
            let view = self.lists.entry(campaign).or_default();
            let from = view.layout.search_scope();
            let to = layout.search_scope();
            if from != to {
                view.searches.insert(
                    from,
                    (
                        std::mem::take(&mut self.search),
                        std::mem::take(&mut view.filter),
                    ),
                );
                (self.search, view.filter) = view.searches.remove(&to).unwrap_or_default();
                view.widened = None;
            }
            view.layout = layout;
            match layout {
                Layout::Places | Layout::Types => view.outline = layout,
                Layout::Storylines | Layout::Reminders => view.stories = Some(layout),
                _ => {}
            }
        }
        self.set_view(View::Reader);
    }

    pub fn place(&self) -> Option<Place> {
        (self.selected.is_some() || self.view != View::Reader).then(|| Place {
            note: self.selected,
            list_visit: self.list_visit,
            passage: self.passage.clone(),
            view: self.view(),
            layout: self.layout(),
            search: self.search.clone(),
            filter: self.filter(),
            resolved: self.show_resolved,
            question_page: self.question_page,
            question_search: self.question_search.clone(),
            connection_start: self.connection_start,
        })
    }

    pub fn shows(&self, place: &Place) -> bool {
        self.selected == place.note
            && self.list_visit == place.list_visit
            && self.passage == place.passage
            && self.view() == place.view
            && self.layout() == place.layout
            && self.search == place.search
            && self.show_resolved == place.resolved
            && self.question_page == place.question_page
            && self.question_search == place.question_search
            && self.connection_start == place.connection_start
            && self.list_view().map_or_else(
                || place.filter.is_empty(),
                |view| view.filter == place.filter,
            )
    }

    pub fn open_place(&mut self, campaign: Uuid, place: &Place) {
        self.set_campaign(campaign);
        self.list_visit = place.list_visit;
        self.show_list(place.layout);
        self.set_filter(place.filter.clone());
        self.search.clone_from(&place.search);
        self.show_resolved = place.resolved;
        self.question_page = place.question_page;
        self.question_search.clone_from(&place.question_search);
        if let Some(id) = place.note {
            self.reveal(campaign, id);
        } else {
            self.selected = None;
        }
        self.connection_start = place.connection_start;
        self.passage = place.passage.clone();
        if let Some(id) = place.note {
            self.visits
                .restore(self.campaign, id, place.passage.clone());
        }
        self.reader.show_passage(None, None);
        if place.view != View::Reader {
            self.open_view(place.view);
        }
    }

    /// The open campaign's list view in this window.
    fn list_view(&self) -> Option<&ListView> {
        self.lists.get(&self.campaign?)
    }

    fn list_view_mut(&mut self) -> Option<&mut ListView> {
        Some(self.lists.entry(self.campaign?).or_default())
    }

    /// The list's filter in the open campaign.
    pub fn filter(&self) -> Filter {
        self.list_view()
            .map(|view| view.filter.clone())
            .unwrap_or_default()
    }

    /// The DM changed the list's filter.
    pub fn set_filter(&mut self, filter: Filter) {
        if let Some(view) = self.list_view_mut() {
            view.filter = filter;
            view.widened = None;
        }
    }

    /// The note the filter last let in to show it, for a word under the bar.
    pub fn widened(&self) -> Option<&str> {
        self.list_view()?.widened.as_deref()
    }

    /// Clear the search and location scope only on request. Back restores both.
    pub fn show_in_list(&mut self) {
        self.list_visit += 1;
        if self.layout().stories() {
            self.show_outline();
        }
        self.search.clear();
        if matches!(self.layout(), Layout::Directory(Some(_))) {
            self.show_list(Layout::Directory(None));
        }
        self.reveal = self.selected;
    }

    /// The one way a note's row comes into the list after any way in opened it: when the filter
    /// hides the note, each fact it fails takes the note's own values too (or goes, for a fact
    /// the note lacks), and the page says so; its group opens. The list then brings the row
    /// into view. A new note can still be waiting for its first index.
    pub fn take_reveal(&mut self, index: &ContentIndex) -> Option<Uuid> {
        let id = self.reveal?;
        let position = index.position(id)?;
        self.reveal = None;
        if self.selected != Some(id) {
            return None;
        }
        let filter = self.filter();
        if let Some(facets) = index.world_facets_of(position)
            && !filter.matches(facets)
        {
            let name = index.items[position].entry.name.clone();
            let widened = filter.widened_to(facets);
            if let Some(view) = self.list_view_mut() {
                view.filter = widened;
                view.widened = Some(name);
            }
        }
        let key = if self.layout() == Layout::Storylines {
            crate::world::stories::group(&index.items[position])
        } else if self.tree_shown() {
            if on_tree(index, position) {
                places_key()
            } else {
                unplaced_key()
            }
        } else if matches!(self.layout(), Layout::Directory(_)) {
            directory_key()
        } else {
            index.world_group_key(position)
        };
        if self.folded(&key) {
            self.set_folded(&key, true);
        }
        if self.tree_shown()
            && self
                .list_view()
                .is_some_and(|v| !v.closed_places.is_empty())
        {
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

    /// Whether the group `key` is folded. While a search has words every group shows its
    /// matches, and no group folds.
    pub fn folded(&self, key: &(u8, String)) -> bool {
        self.search.trim().is_empty()
            && self
                .list_view()
                .is_some_and(|view| view.folded.contains(key))
    }

    /// The group `key` folds (`open` false) or opens. A search shows every group open, so it
    /// does nothing then.
    pub fn set_folded(&mut self, key: &(u8, String), open: bool) {
        if !self.search.trim().is_empty() {
            return;
        }
        if let Some(view) = self.list_view_mut() {
            let changed = if open {
                view.folded.remove(key)
            } else {
                view.folded.insert(key.clone())
            };
            view.folds += u64::from(changed);
        }
    }

    /// A count of the open campaign's fold changes: a list whose rows were made at another count
    /// folds or opens the changed groups only (`group_rows`).
    pub fn fold_count(&self) -> u64 {
        self.list_view().map_or(0, |view| view.folds)
    }

    /// Only notes in the Places tree share a fold column. No place is a flat group.
    pub fn in_place_tree(&self, index: &ContentIndex, position: usize) -> bool {
        self.tree_shown() && on_tree(index, position)
    }

    pub fn tree_shown(&self) -> bool {
        self.layout() == Layout::Places
            && self.search.trim().is_empty()
            && self.list_view().is_none_or(|view| view.filter.is_empty())
    }

    pub fn place_open(&self, id: Uuid) -> bool {
        self.list_view()
            .is_none_or(|v| !v.closed_places.contains(&id))
    }

    pub fn set_place_open(&mut self, id: Uuid, open: bool) {
        if let Some(view) = self.list_view_mut() {
            let changed = if open {
                view.closed_places.remove(&id)
            } else {
                view.closed_places.insert(id)
            };
            if changed {
                view.branch_changes.push(id);
            }
        }
    }

    pub fn take_branch_changes(&mut self) -> Vec<Uuid> {
        self.list_view_mut()
            .map(|view| std::mem::take(&mut view.branch_changes))
            .unwrap_or_default()
    }

    fn list_rows(&self, index: &ContentIndex, rows: &[(usize, usize)]) -> Vec<ListRow> {
        let show_parent = self.layout() == Layout::Places && !self.tree_shown();
        rows.iter()
            .map(|&(position, depth)| {
                let mut row = list_row(index, position, depth);
                if show_parent && let Some(parent) = index.place_of(row.id) {
                    let place = index.shown_name(parent);
                    for line in [&mut row.detail, &mut row.kept] {
                        *line = if line.is_empty() {
                            place.clone()
                        } else {
                            format!("{place} · {line}")
                        };
                    }
                }
                row
            })
            .collect()
    }

    /// The rows of the group `key` for the search and filter, as `list_groups` makes them.
    pub fn group_rows(&mut self, index: &ContentIndex, key: &(u8, String)) -> Vec<ListRow> {
        let groups = self.groups(index);
        groups
            .get(key)
            .map_or_else(Vec::new, |rows| self.list_rows(index, rows))
    }

    /// The page has nothing at all: no note, no search, no form, no NPC and no error.
    pub fn is_empty(&mut self, index: &ContentIndex) -> bool {
        self.view != View::Canvases
            && index.broken_world.is_empty()
            // A Session can request the campaign's first World note.
            && index.world_checks().requests().is_empty()
            && !self.campaign.is_some_and(|id| self.files.has_result(id))
            && !self
                .campaign
                .is_some_and(|id| self.discarded_forms.newest_first(&id).next().is_some())
            && !self.layout().stories()
            && !matches!(self.layout(), Layout::Directory(Some(_)))
            && self.groups(index).is_empty()
            && self.search.trim().is_empty()
            && self.filter().is_empty()
            && self.new.is_none()
            && matches!(self.held, HeldNpc::None)
            && self.answers.drafts.is_empty()
            && self.error.is_none()
    }

    /// The list's groups and rows for the search words.
    pub fn list_groups(&mut self, index: &ContentIndex) -> Vec<ListGroup> {
        let groups = self.groups(index);
        // Only a visible heading can fold. A previously folded group might
        // become the sole tree after a deletion, with no heading to reopen it.
        let show_heading = match self.layout() {
            Layout::Directory(_) => false,
            Layout::Places if groups.len() == 1 => !groups.contains_key(&places_key()),
            _ => true,
        };
        groups
            .iter()
            .map(|(key, rows)| ListGroup {
                show_heading,
                key: key.clone(),
                folder: key.0 == 3,
                title: key.1.clone(),
                count: rows.len(),
                rows: if show_heading && !self.tree_shown() && self.folded(key) {
                    Vec::new()
                } else {
                    self.list_rows(index, rows)
                },
            })
            .collect()
    }

    /// Whether the note's row is the chosen one: the reader shows it, and nothing else holds
    /// the pane.
    pub fn row_selected(&self, id: Uuid) -> bool {
        self.view == View::Reader
            && self.repair.is_none()
            && self.new.is_none()
            && !self.card_shown()
            && self.error.is_none()
            && self.selected == Some(id)
    }

    /// A press on a note's row, or on a link to it in the header's menu.
    pub fn press_note(&mut self, id: Uuid) {
        self.open_note(id);
    }

    pub fn has_name_draft(&self, id: Uuid) -> bool {
        self.campaign
            .is_some_and(|campaign| self.reader.has_name_draft(campaign, id))
    }

    /// The two rows of checks above the notes (Open questions, Things to check): each view,
    /// title, detail and whether it is open. A row with nothing left stays while its page is
    /// open, and until the notes are checked again.
    pub fn check_rows_shown(&mut self) -> Vec<(View, &'static str, String, bool)> {
        let Some((_, checks)) = &self.checks else {
            return Vec::new();
        };
        let rows = [
            (
                View::Questions,
                "Questions",
                format!(
                    "{} open · {} resolved",
                    checks.questions.len(),
                    checks.resolved.len()
                ),
                checks.questions.len() + checks.resolved.len(),
            ),
            (
                View::Problems,
                PROBLEMS_TITLE,
                design::count(checks.problems(), "suggestion", "suggestions"),
                checks.problems(),
            ),
        ];
        let mut shown = Vec::new();
        for (view, title, detail, count) in rows {
            let open = self.view() == view;
            if count == 0 && open && !self.kept_empty.contains(&view) {
                self.kept_empty.push(view);
            }
            let kept = self.kept_empty.contains(&view);
            let detail = match (count, view) {
                (0, View::Questions) => "No open questions".to_owned(),
                (0, _) => "No suggestions".to_owned(),
                _ => detail,
            };
            if count > 0 || kept || (view == View::Questions && self.answer().is_some()) {
                shown.push((view, title, detail, open));
            }
        }
        shown
    }

    /// A press on a check row: its page becomes the view.
    pub fn press_check_row(&mut self, view: View) {
        self.open_view(view);
    }

    /// The notes that cannot be read and match the search: path, row words and hover words, and
    /// whether its repair is open.
    pub fn broken_rows(&self, index: &ContentIndex) -> Vec<(String, String, String, bool)> {
        let search = self.search.to_lowercase();
        index
            .broken_world
            .iter()
            .filter(|(path, _)| path.to_lowercase().contains(&search))
            .map(|(path, problem)| {
                let detail = self.broken_details.get(path);
                let open = self.repair.as_ref().is_some_and(|r| r.path == *path)
                    || matches!(
                        &self.error,
                        Some(PageError::Unread(unread)) if unread.fault.path == path.as_str()
                    );
                (
                    path.clone(),
                    detail.map_or(problem.clone(), |detail| detail.cause.clone()),
                    detail.map_or(problem.clone(), |detail| detail.hover.clone()),
                    open,
                )
            })
            .collect()
    }

    /// Whether the repair of the note at `path`, or its unreadable pane, is open.
    pub fn repair_open(&self, path: &str) -> bool {
        self.repair.as_ref().is_some_and(|r| r.path == path)
            || matches!(
                &self.error,
                Some(PageError::Unread(unread)) if unread.fault.path == path
            )
    }

    /// The paths of repairs with unsaved changes whose note no longer needs one.
    pub fn draft_repairs(&self, index: &ContentIndex) -> Vec<String> {
        self.kept_repairs
            .iter()
            .filter(|r| r.dirty() && !index.broken_world.iter().any(|(path, _)| path == &r.path))
            .map(|r| r.path.clone())
            .collect()
    }

    /// What the page's larger part shows.
    pub fn pane(&self, index: &ContentIndex) -> Pane {
        if self.view == View::Canvases {
            Pane::Canvases
        } else if self.repair.is_some() {
            Pane::Repair
        } else if matches!(self.error, Some(PageError::Unread(..))) {
            Pane::Unread
        } else if self.new.is_some() || self.card_shown() || self.error.is_some() {
            Pane::Creation
        } else if self.view != View::Reader {
            Pane::Checks(self.view)
        } else {
            match self.selected.and_then(|id| index.position(id)) {
                Some(at) => Pane::Note(at),
                None => Pane::Empty,
            }
        }
    }

    /// The held NPC's name, while its card is not the view: its row above the view.
    pub fn held_name(&self) -> Option<&str> {
        self.held.row().map(|held| held.npc.name.as_str())
    }

    /// `Show` on the held NPC's row.
    pub fn press_show_held(&mut self) {
        self.show_held();
    }

    /// A missing link can suggest a name, never replace a draft.
    pub fn new_from_link(&mut self, name: &str, index: &ContentIndex) {
        self.begin_named(name, index, None);
    }

    pub fn begin_named(
        &mut self,
        name: &str,
        index: &ContentIndex,
        place: Option<crate::world::SuggestedPlace>,
    ) {
        self.begin_new("note", Some(index));
        if self.new_fields().0 == name {
            return;
        }
        let matching = self
            .kept_forms
            .iter()
            .find(|(key, form)| key.starts_with("note:") && form.name == name)
            .map(|(key, _)| key.to_owned());
        let next = matching
            .and_then(|key| self.kept_forms.remove(&key))
            .unwrap_or_else(|| NewForm {
                name: name.to_owned(),
                place,
                ..NewForm::default()
            });
        self.switch_form(next);
    }

    /// Keep the kind chosen by New or Undo and give the restored fields a fresh visit.
    /// Named suggestions can have independent drafts, even when names collide.
    fn switch_form(&mut self, next: NewForm) {
        let Some(open) = &mut self.new else { return };
        let next = OpenNew::open(open.id.kind, next);
        let prior = std::mem::replace(open, next);
        if prior.form.started() {
            let mut key = format!("note:{}", prior.form.name);
            while self.kept_forms.contains_key(&key) {
                key.push(':');
            }
            self.kept_forms.insert(key, prior.form);
        }
        self.error = None;
    }

    pub fn other_notes(&self) -> impl Iterator<Item = (&str, &str)> {
        self.kept_forms
            .iter()
            .filter(|(key, _)| key.starts_with("note:"))
            .map(|(key, form)| {
                (
                    key.as_str(),
                    if form.name.is_empty() {
                        &form.note_type
                    } else {
                        &form.name
                    }
                    .as_str(),
                )
            })
    }

    fn continue_note(&mut self, key: &str) {
        if self.new_kind() == Some("note")
            && key.starts_with("note:")
            && let Some(form) = self.kept_forms.remove(key)
        {
            self.switch_form(form);
        }
    }

    /// Search operators and filter values are never note titles.
    pub fn search_name(&mut self, index: &ContentIndex) -> Option<&str> {
        if self.search.trim().is_empty() {
            return None;
        }
        self.groups(index);
        self.groups
            .as_ref()?
            .can_name_note
            .then_some(self.search.trim())
    }

    /// A choice of New (`note`, a built-in type, or `generate`).
    pub fn press_new(&mut self, kind: &'static str, index: Option<&ContentIndex>) {
        if kind != "generate"
            && let Some(index) = index
            && let Some(name) = self.search_name(index).map(str::to_owned)
        {
            if kind == "note" {
                self.begin_named(&name, index, self.place_for_new(index, self.selected));
            } else {
                self.begin_new(kind, Some(index));
                if self.new.as_ref().is_some_and(|open| !open.form.started()) {
                    self.set_new_name(&name);
                }
            }
            return;
        }
        self.begin_new(kind, index);
    }

    /// The creation form's kind, while one is open.
    pub fn new_kind(&self) -> Option<&'static str> {
        self.new.as_ref().map(|open| open.id.kind)
    }

    pub fn new_id(&self) -> Option<NewId> {
        self.new.as_ref().map(|open| open.id)
    }

    /// All callbacks, including Enter and Escape, act on the form they came from.
    pub fn new_action(&mut self, id: NewId, action: NewAction<'_>) {
        let Some(open) = self.new.as_mut().filter(|open| open.id == id) else {
            return;
        };
        match action {
            NewAction::Name(words) => self.set_new_name(words),
            NewAction::Type(words) if open.id.kind == "note" => self.set_note_type(words),
            NewAction::Place(place) => {
                open.form.place = Some(place);
                self.end_discard();
                self.error = None;
            }
            NewAction::ClearPlace => {
                open.form.place = None;
                self.end_discard();
                self.error = None;
            }
            NewAction::Continue(key) => self.continue_note(key),
            NewAction::Leave => self.leave_new(),
            NewAction::Discard(name, note_type)
                if open.form.name == name && open.form.note_type == note_type =>
            {
                self.discard_new()
            }
            NewAction::Create(campaign, index) if self.campaign == Some(campaign.id) => {
                self.create(campaign, index)
            }
            NewAction::Type(_) | NewAction::Discard(..) | NewAction::Create(..) => {}
        }
    }

    pub fn new_started(&self) -> bool {
        self.new.as_ref().is_some_and(|open| open.form.started())
    }

    pub fn proposed_place(&self) -> Option<&str> {
        self.proposal().map(|place| place.name.as_str())
    }

    pub fn proposal(&self) -> Option<&crate::world::SuggestedPlace> {
        if let Some(held) = self.held.card() {
            return held.place.as_deref();
        }
        let open = self.new.as_ref()?;
        if open.id.kind == "note" && open.form.note_type.trim().is_empty() {
            return None;
        }
        open.form.place.as_ref()
    }

    pub fn set_card_place(&mut self, place: Option<crate::world::SuggestedPlace>) {
        if let Some(held) = self.held.card_mut() {
            held.edit().place = place.map(Arc::new);
            self.card_error = None;
        }
    }

    /// The form's Name and Type words.
    pub fn new_fields(&self) -> (&str, &str) {
        self.new.as_ref().map_or(("", ""), |open| {
            (open.form.name.as_str(), open.form.note_type.as_str())
        })
    }

    fn set_new_name(&mut self, words: &str) {
        if let Some(open) = &mut self.new
            && words != open.form.name
        {
            words.clone_into(&mut open.form.name);
            self.end_discard();
            self.error = None;
        }
    }

    fn set_note_type(&mut self, words: &str) {
        if let Some(open) = &mut self.new
            && words != open.form.note_type
        {
            words.clone_into(&mut open.form.note_type);
            self.end_discard();
            self.error = None;
        }
    }

    /// Whether the New form's Name asked for the keyboard (the form just opened), once.
    pub fn take_focus_new_name(&mut self) -> bool {
        self.new
            .as_mut()
            .is_some_and(|open| std::mem::take(&mut open.focus_name))
    }

    fn hide_new(&mut self) {
        if let Some(open) = self.new.take()
            && open.form.started()
        {
            self.kept_forms.insert(open.id.kind.to_owned(), open.form);
        }
    }

    /// Escape puts the form away, preserving this kind's unfinished name and type.
    fn leave_new(&mut self) {
        self.error = None;
        self.hide_new();
    }

    fn end_discard(&mut self) {
        if let (Some(campaign), Some(kind)) = (self.campaign, self.new_kind()) {
            self.discarded_forms.owner_changed(&FormSlot {
                campaign,
                kind,
                note: None,
            });
        }
    }

    fn discard_new(&mut self) {
        if let (Some(campaign), Some(open)) = (self.campaign, &mut self.new)
            && open.form.started()
        {
            let form = std::mem::take(&mut open.form);
            let slot = FormSlot {
                campaign,
                kind: open.id.kind,
                note: (open.id.kind == "note").then(|| self.discarded_forms.revision()),
            };
            self.discarded_forms.record(DiscardedForm(slot, form));
            self.cancel_new();
        }
    }

    /// Only successful creation, explicit discard or a campaign switch can drop the form.
    fn cancel_new(&mut self) {
        let Some(open) = self.new.take() else { return };
        self.error = None;
        if open.id.kind == "note" {
            let next = self.other_notes().next().map(|(key, _)| key.to_owned());
            if let Some(next) = next
                && let Some(form) = self.kept_forms.remove(&next)
            {
                self.kept_forms.insert("note".to_owned(), form);
            }
        }
    }

    pub fn new_type(&self) -> Option<crate::world::WorldType> {
        let open = self.new.as_ref()?;
        Some(crate::world::WorldType::from_words(match open.id.kind {
            "note" => &open.form.note_type,
            other => other,
        }))
    }

    fn create(&mut self, campaign: &Campaign, index: &ContentIndex) {
        let (Some(open), Some(kind)) = (&self.new, self.new_type()) else {
            return;
        };
        if open.form.name.trim().is_empty() {
            return;
        }
        match crate::world::create_placed(
            campaign,
            Some(index),
            open.form.place.as_ref(),
            &open.form.name,
            &kind,
            "",
        ) {
            Ok(made) => {
                self.end_discard();
                self.cancel_new();
                self.made(campaign, made, None);
            }
            Err(error) => self.error = Some(error.into()),
        }
    }

    /// Open the new note after its own form or card has ended.
    fn made(
        &mut self,
        campaign: &Campaign,
        made: crate::world::MadeNote,
        card: Option<crate::world::creation::SavedCard>,
    ) {
        self.reload
            .add(crate::lookup::Changed::note(campaign.id, &made.relative));
        let id = self.creations.record(campaign, made, card);
        self.open_note(id);
        self.reader.focus_new_text(id);
    }

    /// Return the deleted selection so the list can open its nearest note.
    pub fn follow_creation_undo(
        &mut self,
        active: Option<&Campaign>,
        lookup: &mut crate::lookup::Lookup,
        mut other_draft: impl FnMut(&crate::world::creation::Target) -> bool,
    ) -> Option<Uuid> {
        use crate::world::creation::SavedCard;
        let index = lookup.index();
        let lookup_parent = lookup.generated_place().cloned();
        let blocked = |target: &crate::world::creation::Target| {
            self.repair
                .iter()
                .chain(&self.kept_repairs)
                .filter_map(crate::world::repair::Repair::snapshot)
                .any(|(path, (_, words))| target.source(path, words))
                || self.answers.drafts.values().any(|draft| {
                    let tick = &draft.tick;
                    !tick.answer.is_empty()
                        && target.in_entry(index.as_deref(), tick.note, &tick.answer)
                })
                || self
                    .kept_forms
                    .values()
                    .chain(self.new.iter().map(|open| &open.form))
                    .filter(|form| form.started())
                    .filter_map(|form| form.place.as_ref())
                    .chain(self.held.held().and_then(|card| card.place.as_deref()))
                    .chain(lookup_parent.as_ref())
                    .any(|place| place.uses(target))
                || other_draft(target)
        };
        if self.files.checking() {
            use crate::world::files::Change;
            let changed = self.files.poll(
                active,
                &mut self.reader,
                &mut lookup.reader,
                index.as_deref(),
                blocked,
            );
            match changed {
                Some(Change::Deleted(id)) => {
                    let selected = self.row_selected(id);
                    if let Some(campaign) = active {
                        self.creations.changed(campaign.id, id);
                    }
                    if self.selected == Some(id) {
                        self.selected = None;
                        self.reveal = None;
                    }
                    lookup.creation_undone(id, None);
                    return selected.then_some(id);
                }
                Some(Change::Renamed { from, to }) => {
                    if let Some(campaign) = active {
                        self.creations.changed(campaign.id, from);
                    }
                    if self.selected == Some(from) {
                        self.open_note(to);
                    }
                    lookup.files_written(self.reader.take_written_files());
                }
                Some(Change::Restored(id, path)) => {
                    self.open_note(id);
                    if let Some(campaign) = active {
                        lookup.files_written(crate::lookup::Changed::note(campaign.id, &path));
                    }
                }
                None if !self.files.checking() => lookup.check_files(),
                None => {}
            }
            return None;
        }
        // A discard still owns its Undo. Check the slot at commit, even if
        // a different reader pressed Undo before the new card was rolled.
        let lookup_busy = lookup.generated().is_some() || lookup.discarded_name().is_some();
        let undone = self.creations.poll(
            active,
            [&mut self.reader, &mut lookup.reader],
            index.as_deref(),
            blocked,
            |card| {
                let host = match card {
                    SavedCard::World(_) if !matches!(self.held, HeldNpc::None) => "World",
                    SavedCard::Lookup(_) if lookup_busy => "Lookup",
                    _ => return Ok(()),
                };
                Err(format!("{host} has another NPC. Save it first. If you discarded it, undo the discard before saving."))
            },
        );
        let (id, card) = undone?;
        let open = self.selected == Some(id);
        if open {
            self.selected = None;
            self.reveal = None;
        }
        let lookup_card = match card {
            Some(SavedCard::Lookup(card)) => Some(card),
            Some(SavedCard::World(card)) => {
                self.hold_card(OpenCard::new(card));
                if !open || self.new.is_some() || self.repair.is_some() || self.view != View::Reader
                {
                    self.leave_card();
                }
                None
            }
            _ => None,
        };
        lookup.creation_undone(id, lookup_card);
        None
    }

    /// The held NPC's card, while it is the view.
    pub fn card(&self, index: &ContentIndex) -> Option<CardView> {
        let held = self.held.card()?;
        let npc = &held.npc;
        Some(CardView {
            kept_generated: self.kept_generated,
            npc: npc.clone(),
            problems: held.problems.clone(),
            sources: held.sources.clone(),
            destination: match self
                .card_error
                .as_ref()
                .filter(|error| crate::world::entry_name_error(&error.words))
            {
                Some(error) => Err(error.words.clone()),
                None => crate::world::npc_destination(Some(index), &npc.name),
            },
            kept_in_lookup: self
                .lookup_npc
                .as_ref()
                .filter(|_| self.lookup_kept)
                .map(|name| kept_in_lookup(name, &npc.name)),
            can_undo_reroll: matches!(&self.held, HeldNpc::Card(card) if card.can_undo()),
        })
    }

    /// The DM's own name for the held NPC, before Save.
    pub fn set_generated_name(&mut self, words: &str) {
        if let Some(held) = self.held.card_mut() {
            self.kept_generated = false;
            held.edit().npc.rename(words);
        }
    }

    pub fn set_generated_attribute(&mut self, index: usize, words: &str) {
        if let Some(held) = self.held.card_mut() {
            self.kept_generated = false;
            held.edit().npc.edit_attribute(index, words);
        }
    }

    /// A partial and a full roll use the same card and the same Undo.
    fn reroll(&mut self, action: Reroll, index: &ContentIndex) {
        if let Some(card) = self.held.card_mut() {
            self.error = card
                .reroll(action, index.npc_tables())
                .err()
                .map(Into::into);
        }
    }

    /// A press in the held NPC's card.
    pub fn card_act(&mut self, act: CardAct, campaign: &Campaign, index: &ContentIndex) {
        let Some(held) = self.held.card() else {
            return;
        };
        let npc = &held.npc;
        self.kept_generated = false;
        match act {
            CardAct::Save => match crate::world::create_placed(
                campaign,
                Some(index),
                held.place.as_deref(),
                &npc.name,
                &crate::world::WorldType::NPC,
                &npc.details(),
            ) {
                Ok(made) => {
                    let card =
                        crate::world::creation::SavedCard::World(crate::lookup::GeneratedCard {
                            campaign: campaign.id,
                            place: held.place.clone(),
                            npc: npc.clone(),
                            problems: held.problems.clone(),
                            sources: held.sources.clone(),
                        });
                    self.move_held(HeldMove::Saved);
                    self.made(campaign, made, Some(card));
                }
                Err(words) => {
                    self.error = None;
                    self.card_error = Some(CardError {
                        name: npc.name.clone(),
                        path: held.path(index),
                        words,
                    });
                }
            },
            CardAct::Again => self.reroll(Reroll::All, index),
            CardAct::Reroll(part) => self.reroll(Reroll::Part(part), index),
            CardAct::UndoReroll => {
                if self.held.card_mut().is_some_and(OpenCard::undo) {
                    self.error = None;
                }
            }
            CardAct::Discard => {
                self.results
                    .record(PageKept(crate::world::PageResult::Discarded(
                        npc.name.clone(),
                    )));
                self.move_held(HeldMove::Discard);
                self.error = None;
            }
        }
    }

    /// The page's error words, and whether they stand under a form (in its footer) or in place
    /// of the body (with Cancel).
    pub fn error_words(&self) -> Option<(&str, bool)> {
        match &self.error {
            Some(PageError::Words(words)) => Some((words, self.new.is_some() || self.card_shown())),
            None if self.card_shown() => self
                .card_error
                .as_ref()
                .map(|error| (error.words.as_str(), true)),
            _ => None,
        }
    }

    /// The error's Cancel.
    pub fn cancel_error(&mut self) {
        self.error = None;
    }

    /// The unreadable note's pane. A later load that no longer lists the file ends it, and a
    /// fixed note opens; after Try again, a file still listed opens again.
    pub fn unread_view(&mut self, index: &ContentIndex, campaign: &Campaign) -> Option<UnreadView> {
        let Some(PageError::Unread(unread)) = &mut self.error else {
            return None;
        };
        let generation = index.generation();
        if unread.seen.is_some_and(|seen| seen != generation) {
            let listed = index
                .broken_world
                .iter()
                .any(|(path, _)| unread.fault.path == path.as_str());
            if !listed || unread.again {
                let path = unread.fault.path.to_string();
                self.error = None;
                if listed {
                    self.open_repair(campaign, &path);
                } else if let Some(item) = index.items.iter().find(|item| item.entry.path == path) {
                    self.open_note(item.entry.id);
                }
                return None;
            }
        }
        unread.seen = Some(generation);
        let fault = &unread.fault;
        Some(UnreadView {
            path: fault.path.to_string(),
            file: fault
                .path
                .rsplit('/')
                .next()
                .unwrap_or(&fault.path)
                .to_owned(),
            words: format!(
                "{} {}",
                fault.pane_headline(),
                fault.recovery_with_try_again()
            ),
            system: fault.system.clone(),
        })
    }

    /// The unreadable pane's `Try again`: the folder is read again first.
    pub fn unread_again(&mut self) {
        if let Some(PageError::Unread(unread)) = &mut self.error {
            unread.again = true;
            self.reload.add(crate::lookup::Changed::Everything);
        }
    }

    /// The open repair, for its view.
    pub fn repair_mut(&mut self) -> Option<&mut crate::world::repair::Repair> {
        self.repair.as_mut()
    }

    /// The open repair was saved: the repaired note opens with `Note repaired.`.
    pub fn repair_saved(&mut self, campaign: &Campaign) {
        let Some(repair) = self.repair.take() else {
            return;
        };
        self.set_view(View::Reader);
        self.selected = repair.entry_id();
        self.repaired = self.selected;
        self.results
            .record(PageKept(crate::world::PageResult::Repaired));
        // The repair is the newer result. A change result kept from before the note broke has
        // nothing left to undo, and would hide `Note repaired.`. Another note's rename keeps its
        // Undo.
        self.reader.clear_notice();
        if let Some(id) = repair.entry_id() {
            self.reader.end_name_change_of(campaign, id);
        }
        self.reload.add(crate::lookup::Changed::Everything);
    }

    /// A press on a repair row (the list's `Cannot be read` and `Repair drafts`).
    pub fn press_repair(&mut self, campaign: &Campaign, path: &str) {
        self.open_repair(campaign, path);
    }

    /// The checks of the notes, for the checks view.
    pub fn checks(&self) -> Option<&crate::world::checks::Checks> {
        self.checks.as_ref().map(|(_, checks)| &**checks)
    }

    /// A press in a checks view: a page opens at its heading, or a question is ticked.
    pub fn press_open(&mut self, index: &ContentIndex, page: usize, heading: Option<String>) {
        self.open_passage(
            index.items[page].entry.id,
            heading.map(crate::world::Passage::Heading),
        );
    }

    pub fn open_passage(&mut self, id: Uuid, target: Option<crate::world::Passage>) {
        self.reader.show_passage(Some(id), target);
        self.visit(id);
    }

    fn visit(&mut self, id: Uuid) {
        self.open_note(id);
        if let Some(target) = self.reader.requested_passage() {
            self.passage = self.visits.jump(self.campaign, id, |id| {
                Some(Arc::new(Jump {
                    id,
                    target: target.clone(),
                }))
            });
        }
    }

    pub fn passage(&self) -> u64 {
        self.passage.as_ref().map_or(0, |jump| jump.id)
    }

    /// The footer of the open pane, as plain lines: the reader's for the note at `item`, the
    /// page's result, the ticks of Open questions, then the trackers' history (`more`).
    pub fn footer_plain(
        &mut self,
        frame: &PaneFrame,
        item: Option<(&crate::lookup::Item, Option<String>)>,
        index: &ContentIndex,
        campaign: &Campaign,
        more: impl for<'f> FnOnce(&'f PaneFrame, &mut Messages<'f, crate::world::FooterAct>),
    ) -> Vec<design::outcome::plain::PlainLine<crate::world::FooterAct>> {
        let (item, run_problem) = item
            .map(|(item, problem)| (Some(item), problem))
            .unwrap_or_default();
        let mut messages = Messages::new();
        self.files.messages(
            frame,
            &mut messages,
            index,
            campaign,
            item.map(|item| item.entry.id),
        );
        let rows = self.form_rows.positions(&self.discarded_forms, campaign.id);
        for shown in self.discarded_forms.visible(frame, &rows) {
            messages.kept(shown.outcome(frame, |dropped| {
                let form = &dropped.1;
                let label = if form.name.trim().is_empty() {
                    "New note"
                } else {
                    &form.name
                };
                crate::world::discarded_outcome(label, crate::world::FooterAct::UndoNewForm)
            }));
        }
        match (item, self.view()) {
            (_, View::Questions) => {
                self.page_messages(frame, &mut messages, None);
                self.questions_messages(frame, &mut messages, campaign, None)
            }
            (Some(item), _) => {
                self.creations
                    .messages(frame, &mut messages, item, index, &self.reader);
                self.reader.footer(
                    frame,
                    &mut messages,
                    item,
                    index,
                    Some(campaign),
                    (run_problem, self.creations.checking()),
                );
                self.page_messages(frame, &mut messages, Some(item.entry.id));
                self.questions_messages(frame, &mut messages, campaign, Some(item.entry.id));
            }
            (None, _) => {
                self.page_messages(frame, &mut messages, None);
                self.reader
                    .gone_log_messages(frame, &mut messages, Some(campaign.id));
                self.reader
                    .waiting_messages(frame, &mut messages, index, campaign, None);
            }
        }
        more(frame, &mut messages);
        messages.into_plain()
    }

    /// The creation pane's footer shows Lookup's held NPC and the last save error.
    pub fn creation_footer(
        &self,
    ) -> Vec<design::outcome::plain::PlainLine<crate::world::FooterAct>> {
        let mut messages: Messages<'_, crate::world::FooterAct> = Messages::new();
        if let Some(Held { npc, .. }) = self.held.card()
            && let Some(name) = self.lookup_npc.as_ref().filter(|_| self.lookup_kept)
        {
            messages.outcome(Notice::new(crate::world::said(&kept_in_lookup(
                name, &npc.name,
            ))));
        }
        if let Some((error, true)) = self.error_words()
            && !(self.card_shown() && crate::world::entry_name_error(error))
        {
            messages.outcome(FaultMessage::new(&crate::world::ReaderFault::Action(
                error.to_owned(),
            )));
        }
        messages.into_plain()
    }

    /// A footer press in the page's panes: the page's result and ticks are taken here, the
    /// trackers' by `trackers`, the reader's by the reader.
    pub fn footer_press_plain(
        &mut self,
        press: design::outcome::Press<crate::world::FooterAct>,
        index: &ContentIndex,
        campaign: &Campaign,
        trackers: &mut dyn crate::world::TrackerUi,
        lookup: &crate::world::Reader,
    ) -> Option<crate::world::model::Effect> {
        let open = self.selected.filter(|_| self.view == View::Reader);
        match press.id {
            crate::world::FooterAct::MoreLinkingFiles(offset) => {
                self.files.show_links(campaign.id, offset);
                None
            }
            crate::world::FooterAct::OpenLinkingFile(id) => {
                if let Some(at) = index.position(id) {
                    self.press_open(index, at, None);
                }
                None
            }
            crate::world::FooterAct::UndoAnswerDraft => {
                if self.view != View::Answer
                    && let Some(ticket) = press.ticket
                    && let Ok((DiscardedAnswer(answer), ())) =
                        self.discarded_answers.undo_by(ticket, |draft| {
                            (draft.0.campaign == campaign.id).then_some(()).ok_or(())
                        })
                {
                    self.start_answer(answer);
                }
                None
            }
            crate::world::FooterAct::UndoNewForm => {
                if let Some(ticket) = press.ticket
                    && let Ok((DiscardedForm(slot, form), ())) =
                        self.discarded_forms.undo_by(ticket, |dropped| {
                            (dropped.0.campaign == campaign.id).then_some(()).ok_or(())
                        })
                {
                    self.begin_new(slot.kind, Some(index));
                    self.switch_form(form);
                }
                None
            }
            crate::world::FooterAct::Page => {
                if let Some(ticket) = press.ticket
                    && self
                        .results
                        .undo_by(ticket, |kept| match kept.0 {
                            crate::world::PageResult::Discarded(_) => Ok(()),
                            crate::world::PageResult::Repaired => Err(()),
                        })
                        .is_ok()
                {
                    self.undo_discard();
                }
                None
            }
            crate::world::FooterAct::Trackers => {
                trackers.undo_remove(press.ticket);
                None
            }
            crate::world::FooterAct::Untick => {
                if let Some(ticket) = press.ticket {
                    self.untick(index, campaign, ticket);
                }
                None
            }
            _ => {
                let (nav, effect) = self
                    .reader
                    .footer_press(press, open, campaign, Some(lookup));
                if let Some(nav) = nav {
                    self.take_nav(nav, index);
                }
                effect
            }
        }
    }

    /// What a reader's press asks of the page: another note, Lookup for a missing one, or a
    /// new load of the notes.
    pub fn take_nav(&mut self, nav: Nav, index: &ContentIndex) {
        match nav {
            Nav::Item(position) => self.visit(index.items[position].entry.id),
            Nav::Missing(words) => self.ask_lookup = Some(words),
            Nav::Return { changed, show } => {
                self.reload.add(index.changed_note(changed));
                self.open_note(if index.position(show).is_some() {
                    show
                } else {
                    changed
                });
            }
            Nav::Renamed(id) => {
                self.reload.add(self.reader.take_written_files());
                self.open_note(id);
            }
            Nav::Reload(id) => {
                self.reload.add(index.changed_note(id));
                self.selected = Some(id);
                self.reveal = Some(id);
            }
        }
    }

    /// The selected note, for a check.
    pub fn selected(&self) -> Option<Uuid> {
        self.selected
    }

    /// Answer shares its tab and history entry with Open questions.
    pub fn view(&self) -> View {
        match self.view {
            View::Answer => View::Questions,
            view => view,
        }
    }
}

/// One row of the list: the note's name or file, its fault, dates or status.
pub fn list_row(index: &ContentIndex, position: usize, depth: usize) -> ListRow {
    let entry = &index.items[position].entry;
    let duplicate = index.duplicate_world.contains_key(&entry.path);
    let name = if duplicate {
        std::path::Path::new(&entry.path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    } else {
        entry.name.clone()
    };
    let fault = index.note_faults().of_note(position);
    let narrow = fault
        .and_then(crate::world::NoteFault::narrow_words)
        .map(|words| format!("{} {words}", icons::WARN));
    let shared = index.shares_name(position);
    let kept = if let Some(fault) = fault {
        format!("{} {}", icons::WARN, fault.words())
    } else if shared {
        entry.path.clone()
    } else {
        String::new()
    };
    let detail = if fault.is_some() {
        kept.clone()
    } else if shared {
        match crate::world::status(entry) {
            "" => kept.clone(),
            status => format!("{kept} · {status}"),
        }
    } else if crate::world::stories::is_story(&index.items[position]) {
        let status = crate::world::status(entry);
        let target = index
            .stories
            .targets(position)
            .next()
            .map(|at| index.shown_name(at));
        [Some(status), target.as_deref()]
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    } else if entry.kind == "world" {
        [
            crate::world::date_words(entry),
            Some(crate::world::status(entry).to_owned()),
        ]
        .into_iter()
        .flatten()
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
    } else {
        String::new()
    };
    ListRow {
        position,
        id: entry.id,
        name,
        detail,
        kept,
        narrow,
        depth,
        path: entry.path.clone(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

    fn note(path: &str, name: &str, kind: &str, body: &str) -> String {
        format!(
            "---\nsplat_schema: 2\nsplat_id: {}\nsplat_kind: world\nsplat_name: {name}\nsplat_type: {kind}\n---\n\n# {name}\n\n{body}",
            splat::character::stable_id(path)
        )
    }

    /// A campaign with an open question, a problem and a note that cannot be read.
    fn held_npc_campaign(dir: &std::path::Path) -> (Campaign, Arc<ContentIndex>) {
        let campaign = Campaign::local(Uuid::new_v4(), "Held", dir);
        for (path, text) in [
            (
                "NPCs/Rook.md",
                note(
                    "NPCs/Rook.md",
                    "Rook",
                    "npc",
                    "Rook keeps the gate.\n\n- [ ] Who pays Rook?\n",
                ),
            ),
            ("Lore/Bells.md", note("Lore/Bells.md", "Bells", "lore", "")),
            (
                "Broken.md",
                "---\nsplat_schema: 2\nsplat_id: [\n---\n".into(),
            ),
        ] {
            let file = dir.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let index = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
        (campaign, index)
    }

    #[test]
    fn an_unreadable_answer_slot_keeps_the_other_answers_after_restart() {
        use splat_content::recovery::{Drafts, Editor, Kind};
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::new_v4(), "Watch", dir.path());
        let file = dir.path().join("Watch.md");
        let original = "- [ ] Who is there?\n- [ ] Where are they?\n";
        std::fs::write(&file, original).unwrap();
        let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let mut page = WorldPage::default();
        page.follow_campaign(campaign.id);
        page.refresh(&index, &campaign);
        let mut questions = page.checks().unwrap().questions.iter();
        let mut first = page.question(&index, questions.next().unwrap()).unwrap();
        first.answer = "Rook".into();
        let second = page.question(&index, questions.next().unwrap()).unwrap();
        let item = &index.items[index.position(first.note).unwrap()];

        for blocked_active in [true, false] {
            let mut drafts = Drafts::new(Some(campaign.id));
            let editor = Editor::default();
            let active = drafts.claim::<Tick>(&editor, Kind::WORLD_ANSWER).0;
            let parked = drafts
                .claim::<Vec<Tick>>(&editor, Kind::WORLD_ANSWERS_KEPT)
                .0;
            if blocked_active {
                active.update(&mut drafts, "unreadable");
                parked.update(&mut drafts, [&first]);
            } else {
                active.update(&mut drafts, &first);
                parked.update(&mut drafts, "unreadable");
            }
            drafts.restart();
            let mut page = WorldPage::default();
            page.recover(&mut drafts, &campaign, Some(&index));
            assert!(drafts.invalid());
            assert_eq!(page.answer().unwrap().words().2, "Rook");
            // Another checkpoint must not lose the original answer when the
            // valid slot has to hold more than one draft.
            assert!(page.start_answer(second.clone()));
            let visit = page.answer().unwrap().id();
            page.answer_action(visit, AnswerAction::Edit("At the gate"));
            page.recover(&mut drafts, &campaign, Some(&index));
            page.answer_action(visit, AnswerAction::Edit("At the east gate"));
            page.recover(&mut drafts, &campaign, Some(&index));
            drafts.restart();
            let notes = crate::world::texts::WorldNotes::default();
            let mut page = WorldPage::with_world_notes(&notes);
            page.recover(&mut drafts, &campaign, Some(&index));
            assert!(drafts.invalid());
            assert_eq!(page.answer().unwrap().words().2, "At the east gate");
            page.cancel_answer();
            assert_eq!(page.answer().unwrap().words().2, "Rook");
            let mut lookup = notes.reader();
            assert!(
                lookup
                    .make_type(&campaign, item, &crate::world::WorldType::NPC)
                    .is_none()
            );
            assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
            page.cancel_answer();
            page.recover(&mut drafts, &campaign, Some(&index));
            assert_eq!(
                drafts.keys("world-answer").len(),
                1,
                "only the unreadable slot remains"
            );
            drafts.restart();
            let blocked = if blocked_active {
                Kind::WORLD_ANSWER
            } else {
                Kind::WORLD_ANSWERS_KEPT
            };
            assert_eq!(
                drafts.claim::<String>(&editor, blocked).1.as_deref(),
                Some("unreadable")
            );
        }
        let mut drafts = Drafts::new(Some(campaign.id));
        drop(questions);
        page.start_answer(first);
        page.answer_action(page.answer().unwrap().id(), AnswerAction::Leave);
        page.start_answer(second);
        let visit = page.answer().unwrap().id();
        page.answer_action(visit, AnswerAction::Edit("At the gate"));
        for _ in 0..3 {
            page.recover(&mut drafts, &campaign, Some(&index));
            drafts.finish();
        }
        page.answer_action(visit, AnswerAction::Edit("At the east gate"));
        page.recover(&mut drafts, &campaign, Some(&index));
        let counts =
            [Kind::WORLD_ANSWER, Kind::WORLD_ANSWERS_KEPT].map(|kind| drafts.encodings(kind));
        assert_eq!(
            counts,
            [2, 1],
            "only an edited answer needs another encoding"
        );
    }

    /// A campaign change keeps typed Log words, by their campaign: the switch guard counts
    /// them, and a reader of another campaign never shows them.
    #[test]
    fn a_campaign_change_keeps_typed_log_words() {
        let mut page = WorldPage::default();
        let first = Uuid::new_v4();
        page.set_campaign(first);
        let id = Uuid::new_v4();
        page.reader.open_log(first, id, "Hob", "Words I typed.");
        page.begin_new("note", None);
        page.set_new_name("The keep");
        page.set_note_type("Castle");
        page.set_campaign(Uuid::new_v4());
        assert_eq!(
            page.new_kind(),
            None,
            "a new entry belongs to its original campaign"
        );
        assert_eq!(page.new_fields(), ("", ""));
        assert!(!page.take_focus_new_name());
        assert!(page.reader.has_unsaved_edits());
        assert_eq!(page.reader.unsaved_edits(), vec![(id, "Hob".to_owned())]);
        // A world entry's text with unsaved words counts too, named once though both readers
        // share it: by the reader where the DM wrote it.
        let dir = tempfile::tempdir().unwrap();
        let (campaign, index) = held_npc_campaign(dir.path());
        let rook = splat::character::stable_id("NPCs/Rook.md");
        let item = &index.items[index.position(rook).unwrap()];
        let notes = crate::world::texts::WorldNotes::default();
        let world = WorldPage::with_world_notes(&notes);
        let mut lookup = notes.reader();
        lookup.compact = true;
        assert!(!world.reader.has_unsaved_edits());
        let texts = world.reader.texts().clone();
        let words = texts
            .view(&campaign, item, crate::world::texts::Place::Lookup)
            .unwrap()
            .words;
        texts.edited(
            campaign.id,
            rook,
            crate::world::texts::Place::Lookup,
            &format!("{words}Typed in Lookup.\n"),
        );
        assert!(world.reader.has_unsaved_edits() && lookup.has_unsaved_edits());
        assert_eq!(lookup.unsaved_edits(), vec![(rook, "Rook".to_owned())]);
        assert!(world.reader.unsaved_edits().is_empty(), "named once");
        world.reader.texts().save_pending();
        assert!(!world.reader.has_unsaved_edits(), "saved");

        // If a different writer got there first, recovery preserves both versions.
        let path = dir.path().join("NPCs/Rook.md");
        let original = std::fs::read_to_string(&path).unwrap();
        let outside = format!("{original}Outside words.\n");
        std::fs::write(&path, &outside).unwrap();
        let place = crate::world::texts::Place::Lookup;
        texts.edited(campaign.id, rook, place, "My words.");
        texts.save_pending();
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
        texts.recover(&mut drafts, &campaign);
        // The file became writable again. If this process dies before the first
        // retry, the next one must still have the draft.
        std::fs::write(&path, &original).unwrap();
        drafts.restart();
        Reader::default().texts().recover(&mut drafts, &campaign);
        std::fs::write(&path, &outside).unwrap();
        drafts.restart();
        let restored = Reader::default();
        let texts = restored.texts();
        texts.recover(&mut drafts, &campaign);
        let view = texts.view(&campaign, item, place).unwrap();
        assert!(matches!(
            view.state,
            crate::world::texts::TextState::Conflict { .. }
        ));
        assert_eq!(&*view.words, "My words.");
        assert_eq!(std::fs::read_to_string(path).unwrap(), outside);
        texts.reload(campaign.id, rook).unwrap();
        texts.recover(&mut drafts, &campaign);
        assert!(drafts.is_empty());
    }

    fn held(page: &WorldPage) -> Option<String> {
        page.held_npc().map(str::to_owned)
    }

    fn npc_files(dir: &std::path::Path) -> Vec<String> {
        let mut files: Vec<_> = std::fs::read_dir(dir.join("NPCs"))
            .unwrap()
            .map(|file| file.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|file| file != "Rook.md")
            .collect();
        files.sort();
        files
    }

    /// The held NPC's row shows above another view, and its card is not the view: what the
    /// page's caller reads (`WorldPage::card`), not only `HeldNpc`'s state.
    fn row_shown(page: &WorldPage, index: &ContentIndex, npc: &str) -> bool {
        page.held_name() == Some(npc) && page.card(index).is_none()
    }

    /// The pane's footer words and Undo labels, with no note open.
    fn footer(page: &mut WorldPage, index: &ContentIndex, campaign: &Campaign) -> Vec<String> {
        page.footer_plain(&PaneFrame::new(), None, index, campaign, |_, _| ())
            .into_iter()
            .flat_map(|line| {
                std::iter::once(line.words.clone()).chain(line.undo.map(|undo| undo.label))
            })
            .collect()
    }

    #[test]
    fn new_notes_keep_the_directory_scope_and_the_parked_form() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Bellhaven.md"),
            note(
                "Bellhaven.md",
                "Bellhaven",
                "location",
                "Meet at Lantern Guild.",
            ),
        )
        .unwrap();
        let (campaign, mut index) = held_npc_campaign(dir.path());
        let harbor = index
            .items
            .iter()
            .find(|item| item.entry.name == "Bellhaven")
            .unwrap()
            .entry
            .id;
        let mut page = WorldPage::default();
        page.reveal(campaign.id, harbor);
        page.show_list(Layout::Directory(Some(Scope {
            place: harbor,
            nested: false,
        })));
        for name in ["Beacon Hall", "Fog Market"] {
            page.press_new("location", Some(&index));
            assert_eq!(page.proposed_place(), Some("Bellhaven"));
            page.set_new_name(name);
            page.create(&campaign, &index);
            index = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
            let made = page.selected().unwrap();
            assert_eq!(index.items[index.position(made).unwrap()].entry.name, name);
            assert_eq!(index.place_of(made), index.position(harbor));
        }
        page.press_new("note", Some(&index));
        page.set_new_name("Old Watch");
        page.set_note_type("faction");
        page.leave_new();
        page.set_search("  Lantern Guild  ");
        page.show_list(Layout::Places);
        page.set_search("  Lantern Guild  ");
        assert!(
            !page.groups(&index).is_empty(),
            "the location mentions the guild"
        );
        assert_eq!(page.search_name(&index), Some("Lantern Guild"));
        page.show_list(Layout::Directory(Some(Scope {
            place: harbor,
            nested: false,
        })));
        page.press_new("note", Some(&index));
        assert_eq!(page.new_fields(), ("Lantern Guild", ""));
        page.set_note_type("organization");
        assert_eq!(page.proposed_place(), Some("Bellhaven"));
        page.continue_note("note:Old Watch");
        assert_eq!(page.new_fields(), ("Old Watch", "faction"));
        page.set_search("type:npc Nerava");
        page.press_new("npc", Some(&index));
        assert_eq!(page.new_fields(), ("", ""));
        page.new_from_link("Inland", &index);
        page.set_note_type("location");
        assert_eq!(page.proposed_place(), None, "a repair needs its own source");
    }

    /// AD1/SD1/FD1: an unsaved generated NPC is a held draft. Every path to another view keeps
    /// it in one row above that view, Show brings its card back, and Save writes it once.
    /// Each path's failure is collected, so one fault build names every path it breaks.
    #[test]
    fn iter15_d_ad1_every_path_keeps_a_held_npc() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Harbor.md"),
            note("Harbor.md", "Harbor", "location", ""),
        )
        .unwrap();
        let (campaign, index) = held_npc_campaign(dir.path());
        assert_eq!(index.broken_world.len(), 1, "the fixture has a repair");
        let id_of = |name: &str| {
            index
                .items
                .iter()
                .find(|item| item.entry.name == name)
                .unwrap()
                .entry
                .id
        };
        let (rook, bells) = (id_of("Rook"), id_of("Bells"));
        let mut page = WorldPage::default();
        page.follow_campaign(campaign.id);
        page.refresh(&index, &campaign);
        page.press_note(id_of("Harbor"));
        page.press_new("generate", Some(&index));
        let npc = held(&page).expect("the generator rolled an NPC");
        let rolled = page.held.card().cloned().unwrap();
        assert!(page.card(&index).is_some(), "the card shows");

        // The card, answer, repair and creation form all have separate drafts.
        let mut drafts = splat_content::recovery::Drafts::new(Some(campaign.id));
        let rook_path = dir.path().join("NPCs/Rook.md");
        let original = std::fs::read(&rook_path).unwrap();
        let question = page.checks().unwrap().questions.iter().next().unwrap();
        let tick = page.question(&index, question).unwrap();
        assert!(page.start_answer(tick.clone()));
        let stale = page.answer().unwrap().id();
        page.answer_action(stale, AnswerAction::Leave);
        assert!(page.start_answer(tick.clone()));
        let current = page.answer().unwrap().id();
        page.answer_action(current, AnswerAction::Edit("  The ferryman"));
        page.answer_action(stale, AnswerAction::Edit("From the previous editor"));
        page.answer_action(stale, AnswerAction::Save(&index, &campaign));
        page.answer_action(stale, AnswerAction::Leave);
        assert_eq!(page.view, View::Answer);
        assert!(!page.decide(&index, &campaign, tick));
        assert_eq!(std::fs::read(&rook_path).unwrap(), original);
        page.open_repair(&campaign, "Broken.md");
        page.repair_mut()
            .unwrap()
            .set_text("---\nsplat_name: [unfinished");
        page.press_new("location", Some(&index));
        page.set_new_name("Mill Crossing");
        page.recover(&mut drafts, &campaign, Some(&index));
        let outside = "Repaired by hand.\n";
        std::fs::write(dir.path().join("Broken.md"), outside).unwrap();
        drafts.restart();
        page = WorldPage::default();
        page.recover(&mut drafts, &campaign, Some(&index));
        assert_eq!(page.new_fields(), ("Mill Crossing", ""));
        assert_eq!(page.new_kind(), Some("location"));
        assert_eq!(page.proposed_place(), Some("Harbor"));
        page.cancel_new();
        assert_eq!(
            page.answer().map(AnswerDraft::words),
            Some(("Rook", "Who pays Rook?", "  The ferryman"))
        );
        assert_eq!(std::fs::read(&rook_path).unwrap(), original);
        let target = page.answer().unwrap().target();
        page.resume_answer(&target);
        page.cancel_answer();
        page.open_repair(&campaign, "Broken.md");
        let repair = page.repair_mut().unwrap();
        let view = repair.view(&campaign);
        assert_eq!(view.text, "---\nsplat_name: [unfinished");
        assert_eq!(view.disk.as_deref(), Some(outside));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("Broken.md")).unwrap(),
            outside
        );
        repair.press_discard();
        page.recover(&mut drafts, &campaign, Some(&index));
        drafts.restart();
        page = WorldPage::default();
        page.recover(&mut drafts, &campaign, Some(&index));
        assert!(!page.dirty() && page.new_kind().is_none());
        assert!(page.answers.drafts.is_empty());
        page.open_held();
        assert_eq!(page.card(&index).unwrap().npc, rolled.npc);
        assert_eq!(page.proposed_place(), Some("Harbor"));
        page.refresh(&index, &campaign);

        type Path<'a> = (&'a str, Box<dyn Fn(&mut WorldPage) -> bool + 'a>);
        let paths: Vec<Path> = vec![
            (
                "AD1-problems",
                Box::new(|page| {
                    let listed = page.check_rows_shown().iter().any(|(view, title, ..)| {
                        *view == View::Problems && *title == PROBLEMS_TITLE
                    });
                    page.press_check_row(View::Problems);
                    listed && matches!(page.pane(&index), Pane::Checks(View::Problems))
                }),
            ),
            (
                "AD1-questions",
                Box::new(|page| {
                    page.press_check_row(View::Questions);
                    matches!(page.pane(&index), Pane::Checks(View::Questions))
                        && page.checks().is_some_and(|checks| {
                            checks.questions.iter().any(|q| q.words == "Who pays Rook?")
                        })
                }),
            ),
            (
                "AD1-reveal",
                Box::new(|page| {
                    page.reveal(campaign.id, rook);
                    page.selected() == Some(rook)
                        && matches!(page.pane(&index), Pane::Note(at) if index.items[at].entry.id == rook)
                }),
            ),
            (
                "AD1-repair-opens",
                Box::new(|page| {
                    page.open_repair(&campaign, "Broken.md");
                    matches!(page.pane(&index), Pane::Repair)
                }),
            ),
            (
                "AD1-repair-ends-on-another-note",
                Box::new(|page| {
                    page.open_repair(&campaign, "Broken.md");
                    let opened = page.repair.is_some();
                    page.press_note(bells);
                    opened && page.repair.is_none() && page.selected() == Some(bells)
                }),
            ),
            (
                "AD1-new-note",
                Box::new(|page| {
                    page.press_new("note", Some(&index));
                    let form = page.new_kind() == Some("note")
                        && matches!(page.pane(&index), Pane::Creation);
                    page.cancel_new();
                    form && page.new_kind().is_none()
                }),
            ),
            (
                "AD1-new-npc-saved",
                Box::new(|page| {
                    page.press_new("npc", Some(&index));
                    let form = page.new_kind() == Some("npc");
                    page.set_new_name("Tam");
                    page.create(&campaign, &index);
                    // The New form's save writes only its own note.
                    form && page.new_kind().is_none() && npc_files(dir.path()) == ["Tam.md"]
                }),
            ),
        ];
        let mut failed = Vec::new();
        for (id, path) in &paths {
            let reached = path(&mut page);
            let kept = held(&page).as_deref() == Some(npc.as_str());
            let shown = row_shown(&page, &index, &npc);
            if !(reached && kept && shown) {
                failed.push(format!("{id}: reached {reached}, kept {kept}, row {shown}"));
                // Hold the same NPC again so the next path starts from the same state.
                page.held = HeldNpc::Card(OpenCard::new(rolled.clone()));
                continue;
            }
            page.press_show_held();
            if page.card(&index).is_none() {
                failed.push(format!("{id}: Show did not bring the card back"));
            }
        }
        // Lookup's link and Generate NPC open the held card, never a new NPC.
        for (id, open) in [
            (
                "AD1-lookup-link",
                WorldPage::lookup_kept as fn(&mut WorldPage),
            ),
            ("AD1-generate-again", |page: &mut WorldPage| {
                page.press_new("generate", None)
            }),
        ] {
            page.press_check_row(View::Problems);
            open(&mut page);
            if page.card(&index).map(|card| card.npc.name) != Some(npc.clone()) {
                failed.push(format!("{id}: the held card is not shown"));
            }
        }
        assert!(failed.is_empty(), "{failed:#?}");

        page.card_act(CardAct::Save, &campaign, &index);
        page.recover(&mut drafts, &campaign, Some(&index));
        assert!(drafts.is_empty(), "Save ends the recovered NPC");
        let mut expected = vec![format!("{npc}.md"), "Tam.md".to_owned()];
        expected.sort();
        assert_eq!(
            npc_files(dir.path()),
            expected,
            "AD1-saved: the held NPC saves to one file, beside the New form's note"
        );
        assert!(held(&page).is_none(), "no row after the save");

        // Saving a card or a storyline must leave the other forms alone.
        page.press_note(id_of("Harbor"));
        page.press_new("note", Some(&index));
        page.set_note_type("Guild");
        page.press_new("storyline", Some(&index));
        assert_eq!(page.new_fields(), ("", ""));
        page.set_new_name("The lost ferry");
        page.new_action(page.new_id().unwrap(), NewAction::ClearPlace);
        page.recover(&mut drafts, &campaign, Some(&index));
        drafts.restart();
        page = WorldPage::default();
        page.recover(&mut drafts, &campaign, Some(&index));
        assert_eq!(page.new_kind(), Some("storyline"));
        assert_eq!(page.proposed_place(), None);
        page.press_note(id_of("Harbor"));
        page.press_new("generate", Some(&index));
        page.set_generated_name("Harbor pilot");
        page.card_act(CardAct::Save, &campaign, &index);
        assert!(!page.has_generated());
        page.press_note(id_of("Harbor"));
        page.press_new("storyline", Some(&index));
        assert_eq!(page.new_fields(), ("The lost ferry", ""));
        assert_eq!(page.proposed_place(), None);
        page.create(&campaign, &index);
        assert!(page.new_kind().is_none());
        // A frame with the previous index can draw before the new note arrives.
        let story = page.selected().unwrap();
        assert_eq!(page.take_reveal(&index), None);
        let fresh = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert_eq!(page.take_reveal(&fresh), Some(story));
        assert_eq!(page.take_reveal(&fresh), None);

        page.recover(&mut drafts, &campaign, Some(&index));
        drafts.restart();
        page = WorldPage::default();
        page.recover(&mut drafts, &campaign, Some(&index));
        page.press_new("note", Some(&index));
        assert_eq!(page.new_fields(), ("", "Guild"));
        assert_eq!(page.proposed_place(), Some("Harbor"));
        page.cancel_new();
        page.recover(&mut drafts, &campaign, Some(&index));
        assert!(drafts.is_empty());

        // A new built-in has its own slot whether it is the open or the held form.
        for (kind, name) in [("organization", "The watch"), ("event", "The parade")] {
            page.press_new(kind, Some(&index));
            assert_eq!(page.new_fields(), ("", ""));
            page.set_new_name(name);
            page.recover(&mut drafts, &campaign, Some(&index));
            drafts.restart();
            page = WorldPage::default();
            page.recover(&mut drafts, &campaign, Some(&index));
            assert_eq!(page.new_kind(), Some(kind));
            assert_eq!(page.new_fields(), (name, ""));
        }
        page.cancel_new();
        page.press_new("organization", Some(&index));
        assert_eq!(page.new_fields(), ("The watch", ""));
        page.cancel_new();
        page.recover(&mut drafts, &campaign, Some(&index));
        assert!(drafts.is_empty());

        // A second link opens its own name. Both unfinished forms survive a
        // restart, including a type the DM supplied before leaving the first.
        page.new_from_link("Court", &index);
        let court = page.new_id().unwrap();
        page.new_action(court, NewAction::Type("Guild"));
        page.new_action(court, NewAction::Leave);
        page.new_from_link("Tower", &index);
        page.new_action(court, NewAction::Name("Old name"));
        page.new_action(court, NewAction::Create(&campaign, &index));
        page.new_action(court, NewAction::Leave);
        assert_eq!(page.new_fields(), ("Tower", ""));
        page.recover(&mut drafts, &campaign, Some(&index));
        drafts.restart();
        page = WorldPage::default();
        page.recover(&mut drafts, &campaign, Some(&index));
        assert_eq!(page.new_fields(), ("Tower", ""));
        page.new_from_link("Court", &index);
        assert_eq!(page.new_fields(), ("Court", "Guild"));
        page.cancel_new();
        page.press_new("note", Some(&index));
        assert_eq!(page.new_fields(), ("Tower", ""));

        // Edit a second draft, then Undo the first discard. Both drafts survive.
        page.new_from_link("Court", &index);
        page.set_note_type("Guild");
        page.discard_new();
        page.press_new("note", Some(&index));
        assert_eq!(page.new_fields(), ("Tower", ""));
        page.set_note_type("Landmark");
        page.leave_new();
        let undo = design::outcome::UndoStep::of(Verb::Discard, "Court").label();
        let press = page
            .footer_plain(&PaneFrame::new(), None, &index, &campaign, |_, _| ())
            .iter()
            .find_map(|line| {
                line.undo
                    .as_ref()
                    .filter(|u| u.label == undo)
                    .and(line.press_undo())
            })
            .expect("editing Tower keeps Court’s Undo");
        page.footer_press_plain(
            press,
            &index,
            &campaign,
            &mut crate::tracker_reader::Reader(&mut Default::default()),
            &crate::world::Reader::default(),
        );
        assert_eq!(page.new_fields(), ("Court", "Guild"));
        page.discard_new();
        page.press_new("note", Some(&index));
        assert_eq!(page.new_fields(), ("Tower", "Landmark"));
        page.discard_new();
        assert!(footer(&mut page, &index, &campaign).contains(&undo));
        page.recover(&mut drafts, &campaign, Some(&index));
        assert!(drafts.is_empty());

        // A later selection or a change of campaign supersedes a pending reveal.
        page.press_note(story);
        assert_eq!(page.take_reveal(&index), None);
        page.press_note(rook);
        assert_eq!(page.take_reveal(&fresh), Some(rook));
        assert_eq!(page.take_reveal(&fresh), None);
        page.press_note(story);
        page.show_stories(Layout::Storylines, &index);
        assert_eq!(
            page.selected(),
            Some(story),
            "a view change keeps the note pending"
        );
        assert_eq!(page.take_reveal(&fresh), Some(story));
        assert_eq!(page.take_reveal(&fresh), None);
        page.press_note(story);
        page.follow_campaign(Uuid::new_v4());
        assert_eq!(page.take_reveal(&fresh), None);
    }

    /// Every move of the held NPC from every state: the one table of `HeldNpc::step`.
    #[test]
    fn the_held_npc_moves_by_one_table() {
        let named = |name: &str| Held {
            place: None,
            npc: crate::npc_generator::Generated {
                name: name.to_owned(),
                attributes: Default::default(),
            },
            problems: Vec::new(),
            sources: Vec::new(),
        };
        // A state as words: its kind and its NPC's name.
        let words = |state: &HeldNpc| match state {
            HeldNpc::None => "none".to_owned(),
            HeldNpc::Card(card) => format!("card {}", card.current().npc.name),
            HeldNpc::Row(held) => format!("row {}", held.current().npc.name),
            HeldNpc::Discarded(held) => format!("discarded {}", held.npc.name),
        };
        let act = |name: &str| match name {
            "rolled B" => HeldMove::Rolled(OpenCard::new(named("B"))),
            "show" => HeldMove::Show,
            "leave" => HeldMove::Leave,
            "saved" => HeldMove::Saved,
            "discard" => HeldMove::Discard,
            "undo discard" => HeldMove::UndoDiscard,
            _ => HeldMove::Drop,
        };
        let acts = [
            "rolled B",
            "show",
            "leave",
            "saved",
            "discard",
            "undo discard",
            "drop",
        ];
        // Each state, and its next state after each act, in the order of `acts`.
        let table = [
            (HeldNpc::None, "card B, none, none, none, none, none, none"),
            (
                HeldNpc::Card(OpenCard::new(named("A"))),
                "card B, card A, row A, none, discarded A, card A, none",
            ),
            (
                HeldNpc::Row(OpenCard::new(named("A"))),
                "card B, card A, row A, row A, row A, row A, none",
            ),
            (
                HeldNpc::Discarded(named("A")),
                "card B, discarded A, discarded A, discarded A, discarded A, card A, none",
            ),
        ];
        let mut wrong = Vec::new();
        for (state, expected) in table {
            assert_eq!(expected.split(", ").count(), acts.len(), "{expected}");
            for (name, expected) in acts.iter().zip(expected.split(", ")) {
                let next = words(&state.clone().step(act(name)));
                if next != expected {
                    wrong.push(format!(
                        "{} + {name}: {next}, not {expected}",
                        words(&state)
                    ));
                }
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Discard keeps the same NPC through a visit elsewhere. A new NPC replaces its Undo.
    #[test]
    fn iter15_d_ad1_discard_has_undo() {
        let dir = tempfile::tempdir().unwrap();
        let (campaign, index) = held_npc_campaign(dir.path());
        let mut page = WorldPage::default();
        page.follow_campaign(campaign.id);
        page.refresh(&index, &campaign);
        page.press_new("generate", Some(&index));
        let npc = held(&page).unwrap();
        let attributes = page.held.card().unwrap().npc.attributes.clone();

        // The campaign gains a name table and a broken trait table after the initial roll.
        std::fs::write(
            dir.path().join("Tables.md"),
            "<!-- splat:rolls key=npc-name dice=1d2 -->\n\n| d2 | Name |\n|---|---|\n| 1-2 | Ferryman |\n\n<!-- splat:rolls key=npc-want dice=1d6 -->\n\n| d6 | Want |\n|---|---|\n| 1 | Tally |\n",
        ).unwrap();
        let changed = ContentIndex::load(&[], Some(&campaign)).unwrap();
        for act in [
            CardAct::Reroll(crate::npc_generator::Part::Name),
            CardAct::Again,
        ] {
            page.card_act(act, &campaign, &changed);
            let rolled = page.card(&changed).unwrap();
            assert_eq!(rolled.npc.name, "Ferryman");
            assert_eq!((rolled.sources.len(), rolled.problems.len()), (1, 1));
            page.leave_card();
            page.show_held();
            page.card_act(CardAct::UndoReroll, &campaign, &changed);
            let restored = page.card(&changed).unwrap();
            assert_eq!(restored.npc.name, npc);
            assert!(restored.sources.is_empty() && restored.problems.is_empty());
        }

        let notice = format!("Discarded the draft of “{npc}”.");
        let undo =
            crate::design::outcome::UndoStep::of(crate::design::outcome::Verb::Discard, &npc)
                .label();
        page.card_act(CardAct::Discard, &campaign, &index);
        assert!(held(&page).is_none(), "Discard lets the NPC go");
        let words = footer(&mut page, &index, &campaign);
        assert!(words.contains(&notice), "AD1-discard-notice: {words:?}");
        assert!(words.contains(&undo), "AD1-discard-undo: {words:?}");
        let press = page
            .footer_plain(&PaneFrame::new(), None, &index, &campaign, |_, _| ())
            .iter()
            .find_map(|line| {
                line.undo
                    .as_ref()
                    .filter(|u| u.label == undo)
                    .and(line.press_undo())
            })
            .expect("the Undo can be pressed");
        page.footer_press_plain(
            press,
            &index,
            &campaign,
            &mut crate::tracker_reader::Reader(&mut Default::default()),
            &crate::world::Reader::default(),
        );
        assert_eq!(
            page.held
                .card()
                .map(|held| (&held.npc.name, &held.npc.attributes)),
            Some((&npc, &attributes)),
            "AD1-undo-discard: the same NPC comes back"
        );
        assert!(page.card(&index).is_some());
        assert!(!footer(&mut page, &index, &campaign).contains(&notice));

        // A visit elsewhere leaves the NPC's Undo available.
        page.card_act(CardAct::Discard, &campaign, &index);
        assert!(footer(&mut page, &index, &campaign).contains(&notice));
        page.press_check_row(View::Problems);
        assert!(
            footer(&mut page, &index, &campaign).contains(&undo),
            "another view keeps the Undo"
        );
        assert!(npc_files(dir.path()).is_empty(), "Discard writes nothing");

        // A new NPC replaces a waiting Undo, so Undo never replaces an unsaved NPC.
        page.press_new("generate", Some(&index));
        page.card_act(CardAct::Discard, &campaign, &index);
        page.press_new("generate", Some(&index));
        assert!(
            !footer(&mut page, &index, &campaign)
                .iter()
                .any(|words| words.starts_with("Undo discard"))
        );
    }

    #[test]
    fn iter18_d_an_unreadable_row_states_a_short_cause_not_the_system_words() {
        let mut index = ContentIndex::load(&[], None).unwrap();
        index.broken_world.push((
            "Notes/Broken.md".into(),
            "stream did not contain valid UTF-8".into(),
        ));
        let mut page = WorldPage::default();
        page.refresh_checks(&index, |path| {
            Some(Err(FileFault::read(
                path,
                &std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "stream did not contain valid UTF-8",
                ),
            )))
        });
        let detail = &page.broken_details["Notes/Broken.md"];
        assert_eq!(detail.cause, "Not a text file", "AD2-row-cause");
        assert_eq!(
            detail.hover, "Splat cannot read Notes/Broken.md as text.",
            "AD2-row-hover"
        );
    }

    /// The list's groups are found once per load of the index and set of search words: a quiet
    /// frame searches no note.
    #[test]
    fn groups_found_once_per_load_and_search() {
        let dir = tempfile::tempdir().unwrap();
        let (_, index) = held_npc_campaign(dir.path());
        let searches = || GROUP_SEARCHES.get();
        let mut page = WorldPage::default();
        let before = searches();
        assert!(!page.groups(&index).is_empty());
        assert!(!page.is_empty(&index));
        let _ = page.list_groups(&index);
        assert_eq!(
            searches(),
            before + 1,
            "the same load and words search the notes once"
        );
        page.set_search("  ROOK ");
        let rook = page.groups(&index);
        assert_eq!(searches(), before + 2, "new words search again");
        assert_eq!(rook.values().map(Vec::len).sum::<usize>(), 1);
        page.set_search("rook");
        let _ = page.groups(&index);
        assert_eq!(
            searches(),
            before + 2,
            "the same words, trimmed and lowercased, search nothing"
        );
        let again = Arc::new(ContentIndex::load(&[], None).unwrap());
        assert!(page.groups(&again).is_empty());
        assert_eq!(searches(), before + 3, "a new load searches again");
    }

    #[test]
    fn a_tick_survives_a_partial_index_and_a_failed_read() {
        let dir = tempfile::tempdir().unwrap();
        let (campaign, index) = held_npc_campaign(dir.path());
        let mut page = WorldPage::default();
        page.follow_campaign(campaign.id);
        page.refresh(&index, &campaign);
        let question = page.checks().unwrap().questions.iter().next().unwrap();
        let tick = page.question(&index, question).unwrap();
        page.decide(&index, &campaign, tick);
        page.refresh_checks(&ContentIndex::load(&[], None).unwrap(), |_| None);
        let fresh = ContentIndex::load(&[], Some(&campaign)).unwrap();
        page.refresh_checks(&fresh, |path| {
            Some(Err(FileFault::read(
                path,
                &std::io::ErrorKind::PermissionDenied.into(),
            )))
        });
        assert!(
            !page.ticks.is_empty(),
            "a temporary read failure keeps Undo tick"
        );
        std::fs::remove_file(dir.path().join("NPCs/Rook.md")).unwrap();
        let deleted = ContentIndex::load(&[], Some(&campaign)).unwrap();
        page.refresh(&deleted, &campaign);
        assert!(page.ticks.is_empty(), "a confirmed deletion ends Undo tick");
    }

    #[test]
    fn repair_details_read_once_per_index_and_follow_recovery() {
        let mut first = ContentIndex::load(&[], None).unwrap();
        first
            .broken_world
            .push(("Broken.md".into(), "Original parser error".into()));
        let mut page = WorldPage::default();
        let mut reads = 0;
        let mut read = |_: &str| {
            reads += 1;
            Some(Ok("---\nsplat_schema: 2\nsplat_id: [\n---\n".into()))
        };
        page.refresh_checks(&first, &mut read);
        page.refresh_checks(&first, &mut read);
        assert_eq!(
            reads, 1,
            "FD9-cache: the unchanged second render does no file read or repair parse"
        );
        assert!(
            page.broken_details["Broken.md"]
                .cause
                .contains("Line 3 opens a list")
        );

        // A changed index re-reads the note. Failure to read it uses its current indexed error.
        let mut unreadable = ContentIndex::load(&[], None).unwrap();
        unreadable
            .broken_world
            .push(("Broken.md".into(), "The file cannot be opened".into()));
        page.refresh_checks(&unreadable, |_| None);
        assert_eq!(
            page.broken_details["Broken.md"].cause,
            "The file cannot be opened"
        );

        // A move, rename, deletion or repair removes the old row on the next index.
        let recovered = ContentIndex::load(&[], None).unwrap();
        page.refresh_checks(&recovered, |_| {
            panic!("A recovered index needs no repair reads")
        });
        assert!(
            page.broken_details.is_empty(),
            "FD9-recovery: no stale repair cause survives"
        );

        for body in [
            "| Field | Value |\n| --- | --- |\n| Name |\n",
            "| Field | Value |\n| --- | --- |\n| Name | Rook | extra |\n",
            "",
        ] {
            let mut index = ContentIndex::load(&[], None).unwrap();
            index
                .broken_world
                .push(("Broken.md".into(), "Indexed cause".into()));
            page.refresh_checks(&index, |_| Some(Ok(format!("---\nsplat_schema: 2\nsplat_id: 00000000-0000-0000-0000-000000000001\nsplat_kind: world\nsplat_name: Rook\nsplat_type: lore\n---\n{body}"))));
            assert_eq!(
                page.broken_details["Broken.md"].cause, "Indexed cause",
                "FD9-input: readable body syntax does not invent a front matter cause"
            );
        }
    }
}
