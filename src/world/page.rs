//! The World page: one list of notes, and the pane beside it, which shows a note, a new note, a
//! generated NPC, a note to repair, or the questions and suggestions of the campaign.
use crate::content_workspace::repair_problem_in;
use crate::{
    design::{self, Acts, acts::Redo, icons},
    lookup::{
        BrokenPaths, Changed, ContentIndex, GeneratedCard, IndexRead, Lookup, WorldList, WorldRows,
    },
    matching::shelf::{Answer, RoaringBitmap},
    npc_generator::{OpenCard, Reroll},
    persistence::Campaign,
    world::{
        self, MadeNote, Nav, Passage, Reader, SuggestedPlace, TextFocus, WorldType,
        checks::{self, Checks, Found, put_task, reopening},
        file_fault::{FileFault, read_campaign_note},
        files::{Files, SavedCard, Went, act_parts},
        lines::Task,
        repair::{Repair, Review},
        texts::DraftUse,
    },
};
use serde::{Deserialize, Serialize};
use splat::content::creature_filter::Filter;
use splat_content::recovery::{Drafts, Editor, Kind};
use splat_content_ui::requests::Ask;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;

pub const TASKS_TITLE: &str = "Tasks and questions";
pub const PROBLEMS_TITLE: &str = "Things to check";
pub const PROBLEMS_INTRO: &str = "These lists show notes with a date outside an event, a link to no note, no summary, no links, or a name or sentence on two notes. Choose a note to check it.";

pub use crate::lookup::GroupKey;

const PLACES: &str = "Places";
const UNPLACED: &str = "No place";
/// What a search finds outside the stories or the reminders that the list groups.
const OTHERS: &str = "Other notes";

/// The heading of a group that is neither a type nor a stage.
fn heading(words: &str) -> GroupKey {
    let order = match words {
        PLACES => 1,
        UNPLACED => 2,
        OTHERS => u8::MAX,
        _ => 4,
    };
    (order, words.to_owned())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum View {
    #[default]
    Reader,
    Canvases,
    Questions,
    Problems,
}

/// How the one list groups the notes.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Layout {
    #[default]
    Places,
    /// Only the notes of one place.
    Within(Scope),
    Types,
    /// The folders of the campaign, as the DM made them.
    Folders,
    /// The stories, by their stage.
    Storylines,
    /// The notes that the reminders of the stories name.
    Reminders,
}

impl Layout {
    pub fn by_place(self) -> bool {
        matches!(self, Self::Places | Self::Within(_))
    }

    pub fn by_stage(self) -> bool {
        matches!(self, Self::Storylines | Self::Reminders)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Scope {
    pub place: Uuid,
    pub nested: bool,
}

type PassageVisit = Option<Arc<Jump>>;

#[derive(Debug, PartialEq)]
struct Jump {
    id: u64,
    /// `None`: the note starts at its title.
    target: Option<Passage>,
}

/// What the page shows. The history keeps copies of it, and a restart keeps [`Left`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub note: Option<Uuid>,
    pub view: View,
    pub layout: Layout,
    pub search: String,
    pub filter: Filter,
    pub resolved: bool,
    pub question_search: String,
    /// The path of the unreadable file that covers the note.
    repair: Option<String>,
    list_visit: u64,
    passage: PassageVisit,
}

impl Place {
    /// The tab of the page, or the view that covers it.
    pub fn tab(&self) -> &'static str {
        match self.view {
            View::Canvases => "Canvases",
            View::Questions => TASKS_TITLE,
            View::Problems => PROBLEMS_TITLE,
            View::Reader => "Notes",
        }
    }

    /// `None`: the note is gone, or Splat can read the file of the repair now.
    pub fn title(&self, index: &ContentIndex) -> Option<String> {
        if let Some(path) = &self.repair {
            let broken = index.broken_paths.position(path).is_some();
            return broken.then(|| path.clone());
        }
        let note = match self.note {
            Some(note) => Some(index.position(note)?),
            None => None,
        };
        let shown = note.filter(|_| self.view == View::Reader);
        Some(shown.map_or_else(|| self.tab().to_owned(), |at| index.shown_name(at)))
    }

    pub fn passage_detail(&self, index: &ContentIndex) -> Option<String> {
        if self.view != View::Reader {
            return None;
        }
        Some(match self.passage.as_ref()?.target.as_ref()? {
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

    /// One visit. The first note that opens in a tab replaces the visit of the empty tab.
    pub fn is(&self, other: &Self) -> bool {
        let blank = |place: &Self| place.note.is_none() && place.repair.is_none();
        let empty = |place: &Self| place.view == View::Reader && blank(place);
        self.tab() == other.tab()
            && self.list_visit == other.list_visit
            && (empty(self)
                || empty(other)
                || (self.note, &self.repair, &self.passage)
                    == (other.note, &other.repair, &other.passage))
    }
}

/// Where the DM left one campaign: the open note, and the list around it. The UI state keeps it
/// for the next start, and reads it each frame, so the sets are shared.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Left {
    note: Option<Uuid>,
    /// How far the note is scrolled, as its pane counts it.
    scroll: f32,
    view: View,
    layout: Layout,
    /// The DM chose the groups, or Splat did on the first visit.
    grouped: bool,
    /// Each row also says the place, the type and the summary of its note.
    details: bool,
    folded: Arc<BTreeSet<GroupKey>>,
    closed_places: Arc<BTreeSet<Uuid>>,
}

/// The UI state shares the closed sets. Copy one only when a fold changes.
fn set_open<T: Clone + Ord>(closed: &mut Arc<BTreeSet<T>>, key: &T, open: bool) -> bool {
    if closed.contains(key) != open {
        return false;
    }
    let closed = Arc::make_mut(closed);
    if open {
        closed.remove(key)
    } else {
        closed.insert(key.clone())
    }
}

/// How the DM left the list of one campaign.
#[derive(Default)]
struct ListView {
    left: Left,
    filter: Filter,
}

struct GroupsKept {
    layout: Layout,
    search: String,
    filter: Filter,
    generation: u64,
    can_name_note: bool,
    groups: Arc<WorldList>,
    answer: Option<Rc<Answer>>,
    best: Option<RoaringBitmap>,
}

/// A note that the DM starts: a type from the New menu, or `note` with a type to choose.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct NewForm {
    /// Tells the fields of this form from those of the form before it.
    pub id: Uuid,
    pub kind: String,
    pub name: String,
    pub note_type: String,
    pub place: Option<SuggestedPlace>,
    /// The name that Splat put there.
    #[serde(skip)]
    given: String,
    #[serde(skip)]
    focus_name: bool,
    /// The DM asked for the note without a name.
    #[serde(skip)]
    pub tried: bool,
}

impl NewForm {
    fn new(kind: &str, name: &str, place: Option<SuggestedPlace>) -> Self {
        Self {
            id: Uuid::new_v4(),
            kind: kind.to_owned(),
            name: name.to_owned(),
            note_type: String::new(),
            place,
            given: name.to_owned(),
            focus_name: true,
            tried: false,
        }
    }

    /// Whether the DM typed in it. Such a form stays until Create or Discard.
    pub fn touched(&self) -> bool {
        self.name != self.given || !self.note_type.is_empty()
    }

    pub fn title(&self) -> &str {
        match self.name.trim() {
            "" => "New note",
            name => name,
        }
    }

    pub fn world_type(&self) -> WorldType {
        WorldType::from_words(if self.kind == "note" {
            &self.note_type
        } else {
            &self.kind
        })
    }
}

/// A question to tick, answer or open again, by its name as the DM saw it.
#[derive(Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Tick {
    campaign: Uuid,
    note: Uuid,
    task: Task,
    pub answer: String,
    pub question: String,
    pub note_name: String,
}

#[derive(Clone, Copy)]
enum TaskEdit<'a> {
    Decide,
    Undo(&'a Task),
    Redo(&'a Task),
}

/// Changing one of these tasks changes the position or count of the others.
#[derive(PartialEq, Eq, Hash)]
struct TaskGroup {
    note: Uuid,
    under: Vec<String>,
    words: String,
}

impl Tick {
    // Every task parsed from a note has a positive count. A recovered answer
    // without a question keeps its words in the same draft format until Move.
    const UNASSIGNED: (usize, usize) = (0, 0);

    pub fn reopening(&self) -> bool {
        reopening(&self.task.words)
    }

    fn source(&self, index: &ContentIndex) -> Result<usize, String> {
        let note = &self.note_name;
        checks::task_page(index, self.note)
            .ok_or_else(|| format!("Check the file for {note}. Splat needs one readable copy."))
    }

    fn write_source(&self, index: &ContentIndex) -> Result<usize, String> {
        self.source(index)
            .map_err(|help| format!("{help} Nothing was written."))
    }

    fn missing_question(&self, can_move: bool) -> String {
        let note = &self.note_name;
        let help = if can_move {
            format!("Move this answer to an open question in {note}.")
        } else {
            format!("Add or reopen a question in {note} first.")
        };
        format!("This answer has no matching question. {help}")
    }

    fn asks_the_same(&self, other: &Self) -> bool {
        // Two unfinished answers must both survive recovery.
        self.task.which != Self::UNASSIGNED
            && (self.campaign, self.note, &self.task) == (other.campaign, other.note, &other.task)
    }

    fn group(&self) -> TaskGroup {
        // Opening a box changes the count for both ticked and open questions.
        // Give both the same history, including a question that started without a box.
        let line = &self.task.words;
        let words = if self.reopening() {
            splat_content_ui::session_notes::ticked(line, true)
        } else {
            checks::answered(line, "").unwrap_or_else(|| line.clone())
        };
        TaskGroup {
            note: self.note,
            under: self.task.under.clone(),
            words,
        }
    }

    /// The menu follows the same task as the draft. Number its choices by
    /// what the DM sees, even when different Markdown shows the same words.
    pub fn move_choices(open: Vec<Self>) -> impl Iterator<Item = (String, String, Self)> {
        let tasks = open
            .iter()
            .map(|tick| (tick.question.as_str(), Some(&tick.task)));
        let labels = checks::question_labels(tasks, true);
        open.into_iter().zip(labels).map(|(tick, label)| {
            let label = label.unwrap_or_else(|| tick.question.clone());
            (format!("{:?}", tick.task), label, tick)
        })
    }

    fn position(&self, saved: Option<&Task>) -> (usize, usize) {
        let (mut at, mut count) = self.task.which;
        if let Some(saved) = saved {
            // Count the lines that match before the edit and those that
            // match afterwards, including an identical answer. Count the
            // changed line only once.
            at += saved.which.0;
            count += saved.which.1 - 1;
        }
        (at, count)
    }

    fn place(&self, position: (usize, usize), name_section: bool) -> String {
        checks::question_place(position, name_section.then_some(&self.task.under))
    }

    fn undo_subject(&self) -> String {
        if self.answer.is_empty() {
            let action = if self.reopening() {
                "reopening"
            } else {
                "tick"
            };
            format!("latest {action} of “{}”", self.question)
        } else {
            format!("later answer “{}”", design::short_name(&self.answer, ""))
        }
    }

    /// Two lines can each be the only open question at different times.
    /// Keep one key for an action through Undo and Redo.
    fn object(&self, id: Uuid) -> String {
        format!("{}/{}/{id}", self.campaign, self.note)
    }

    fn put(&self, text: &str, title: &str, edit: TaskEdit<'_>) -> Option<(String, Task)> {
        let (from, to) = match edit {
            TaskEdit::Decide => {
                let words = checks::answered(&self.task.words, self.answer.trim())?;
                return put_task(text, title, &self.task, &words);
            }
            TaskEdit::Undo(saved) => (saved, &self.task),
            TaskEdit::Redo(saved) => (&self.task, saved),
        };
        // A box can move to its twin without changing the number of ticks.
        // Its place must match on both sides of the edit.
        put_task(text, title, from, &to.words).filter(|(_, now)| now == to)
    }
}

struct TaskUndo {
    object: String,
    tick: Tick,
    saved: Task,
    /// A refused Undo to offer again as soon as its turn comes.
    waiting: Option<design::ResultOrder>,
}

impl TaskUndo {
    /// Undo or a new read can put a refused step first again.
    fn ready(changes: &mut VecDeque<Self>) -> Option<design::ResultOrder> {
        changes.front_mut()?.waiting.take()
    }
}

pub struct AnswerDraft {
    pub id: Uuid,
    pub tick: Tick,
}

/// Only the action that took this question can give its position back.
enum AnswerPlace {
    At((usize, usize)),
    Taken(String),
    Ambiguous,
}

/// The Undo owns the original words. The page follows a discarded answer only
/// while that Undo is live.
struct DiscardedAnswer {
    tick: Tick,
    place: RefCell<AnswerPlace>,
}

impl Tick {
    /// Only Splat's own checked write can move a sibling draft. One task
    /// leaves the group named by `from` and joins the one named by `to`.
    /// None means that this very question was answered or ticked.
    fn after_edit(
        &self,
        which: (usize, usize),
        from: &Task,
        to: &Task,
    ) -> Result<Option<(usize, usize)>, String> {
        if which == Self::UNASSIGNED {
            return Ok(Some(which));
        }
        let task = &self.task;
        let (at, count) = which;
        let same = |other: &Task| task.under == other.under && task.words == other.words;
        if same(from) && count == from.which.1 {
            if at == from.which.0 {
                return Ok(None);
            }
            return Ok(Some((at - usize::from(at > from.which.0), count - 1)));
        }
        if same(to) && count + 1 == to.which.1 {
            return Ok(Some((at + usize::from(at >= to.which.0), count + 1)));
        }
        // A draft orphaned by an outside change must not take another
        // draft's place when the old count happens to come back.
        if same(from) && count + 1 == from.which.1 || same(to) && count == to.which.1 {
            return Err(format!(
                "An unfinished answer in {} could go to the wrong question. Move or discard it in {TASKS_TITLE} first. Nothing was written.",
                self.note_name
            ));
        }
        Ok(Some(which))
    }
}

impl DiscardedAnswer {
    fn restore(&self, page: &mut WorldPage) -> Result<(), String> {
        let changed = || {
            format!(
                "Splat cannot tell where this answer belongs in {}. Check whether the question changed.",
                self.tick.note_name
            )
        };
        let mut tick = self.tick.clone();
        tick.task.which = match *self.place.borrow() {
            AnswerPlace::At(which) => which,
            AnswerPlace::Taken(_) | AnswerPlace::Ambiguous => Tick::UNASSIGNED,
        };
        if page.matching(&tick).is_some() {
            // A later draft owns this question. A different old count keeps
            // the earlier words under Unfinished answer, away from every sibling.
            if self.tick.task.which.1 == tick.task.which.1 || page.matching(&self.tick).is_some() {
                return Err("This question has another answer. Discard that one first.".into());
            }
            // Sync may have added a question at the old place before refresh.
            // Check the current count without writing anything.
            let index = page.reader.index.as_ref().ok_or_else(changed)?;
            let at = index.position(tick.note).ok_or_else(changed)?;
            let entry = &index.items[at].entry;
            let campaign = page.reader.campaign.as_ref().ok_or_else(changed)?;
            let text = read_campaign_note(campaign, &entry.path)?;
            put_task(&text, &entry.name, &tick.task, &tick.task.words).ok_or_else(changed)?;
            tick.task.which = self.tick.task.which;
        }
        page.keep_answer(tick);
        Ok(())
    }

    fn follow(&self, object: &str, from: &Task, to: &Task) {
        use AnswerPlace::*;
        let mut place = self.place.borrow_mut();
        *place = match &*place {
            At(which) => match self.tick.after_edit(*which, from, to) {
                Ok(Some(now)) => At(now),
                Ok(None) => Taken(object.to_owned()),
                Err(_) => Ambiguous,
            },
            Taken(owner) if owner == object => At(to.which),
            Taken(_) | Ambiguous => return,
        };
    }
}

/// What the pane shows in place of the note or the view. Each draft stays when this changes.
#[derive(Clone, Default, PartialEq)]
enum Open {
    #[default]
    Note,
    Form,
    Card,
    /// The path of a note that Splat cannot read.
    Repair(String),
}

pub enum Pane {
    Canvases,
    Repair,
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
    /// The NPC is dead, missing or not there for another reason.
    pub away: bool,
    /// What the DM has to know of its state. An NPC who is alive says nothing.
    pub status: String,
}

/// Whether Splat still has to look which groups suit the notes of a campaign.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum FirstVisit {
    /// Splat or the DM chose the groups.
    #[default]
    Over,
    Look,
    /// The index of this generation had no World note. The next one can have some.
    NoNote(u64),
}

#[derive(Clone, Copy)]
enum Reveal {
    Open(Uuid),
    Restore(Uuid),
}

#[derive(Default)]
pub struct WorldPage {
    pub reader: Reader,
    pub files: Files,
    pub acts: Acts<WorldPage>,
    pub at: Place,
    pub asks: Vec<Ask>,
    pub reload: Changed,
    /// Each fold changes one run of rows, even when it opens several nested places.
    pub folds: u64,
    /// The note whose show took a filter away.
    pub widened: Option<String>,
    /// A deleted note that was open, until the list selects the row after it.
    pub deleted: Option<Uuid>,
    campaign: Option<Uuid>,
    draft_editor: Editor,
    form: Option<NewForm>,
    repairs: Vec<Repair>,
    repair_seen: u64,
    card: Option<OpenCard<GeneratedCard>>,
    open: Open,
    /// The answers that the DM writes, each under its question.
    answers: Vec<AnswerDraft>,
    discarded: Vec<Weak<DiscardedAnswer>>,
    /// The changes to equal tasks must be undone newest first.
    ticks: HashMap<TaskGroup, VecDeque<TaskUndo>>,
    checks: Option<(u64, Arc<Checks>)>,
    broken_for: Arc<BrokenPaths>,
    /// Each note that cannot be read: its path, the cause and the whole words.
    broken: Arc<[(String, String, String)]>,
    draft_rows: std::cell::OnceCell<design::memo::Revised<Vec<String>>>,
    groups: Option<GroupsKept>,
    lists: HashMap<Uuid, ListView>,
    first_visit: FirstVisit,
    #[cfg(any(test, feature = "test-support"))]
    pub first_looks: usize,
    reveal: Option<Reveal>,
    /// The canvas of a pressed link, until its page opens it.
    pub canvas: Option<String>,
    /// The place in the open note that the next start opens.
    scroll: Option<(Uuid, f32)>,
    /// A place that still moves, and since when it is there.
    scrolling: Option<((Uuid, f32), Instant)>,
    /// The place of an earlier start, until the reader goes there.
    resume_scroll: Option<(Uuid, f32)>,
    visits: world::passage::Visits<PassageVisit>,
}

impl WorldPage {
    pub fn with_world_notes(notes: &world::texts::Texts) -> Self {
        Self {
            reader: notes.reader(),
            files: Files::new(notes.clone()),
            ..Default::default()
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

        let (claim, saved) = drafts.claim::<NewForm>(&self.draft_editor, Kind::WORLD_FORM);
        self.form = self.form.take().or(saved);
        let form = self.form.as_ref().filter(|form| form.touched());
        claim.changes(drafts, form.is_some(), || form);

        let (claim, saved) = drafts.claim::<Vec<Tick>>(&self.draft_editor, Kind::WORLD_ANSWER);
        if let Some(mut saved) = saved {
            // A folder move offers the same file to the live page again.
            // Match each unassigned answer once. Two can have identical words.
            let mut open = HashMap::<_, usize>::new();
            for draft in &self.answers {
                if draft.tick.task.which == Tick::UNASSIGNED {
                    *open.entry(&draft.tick).or_default() += 1;
                }
            }
            saved.retain(|tick| match open.get_mut(tick) {
                Some(left) if *left > 0 => {
                    *left -= 1;
                    false
                }
                _ => true,
            });
            for tick in saved {
                if self.matching(&tick).is_none() {
                    self.keep_answer(tick);
                }
            }
        }
        let answers = self.answers.iter().map(|draft| &draft.tick);
        let answers: Vec<_> = answers.filter(|tick| !tick.answer.is_empty()).collect();
        claim.changes(drafts, !answers.is_empty(), || answers);

        let (claim, saved) = drafts
            .claim::<BTreeMap<String, (String, String)>>(&self.draft_editor, Kind::WORLD_REPAIRS);
        for (path, words) in saved.into_iter().flatten() {
            self.restore_repair(campaign, &path, words);
        }
        let repairs: BTreeMap<_, _> = self.repairs.iter().filter_map(Repair::snapshot).collect();
        claim.changes(drafts, !repairs.is_empty(), || repairs);
    }

    pub fn follow_campaign(&mut self, id: Uuid) {
        if self.campaign == Some(id) {
            return;
        }
        self.rest_scroll();
        let scroll = self.scroll_of_note();
        if let Some(old) = self.campaign.replace(id) {
            let view = self.lists.entry(old).or_default();
            view.left.note = self.at.note;
            (view.left.view, view.left.layout) = (self.at.view, self.at.layout);
            view.left.scroll = scroll;
            view.filter = std::mem::take(&mut self.at.filter);
        }
        let view = self.lists.entry(id).or_default();
        self.first_visit = match view.left.grouped {
            true => FirstVisit::Over,
            false => FirstVisit::Look,
        };
        self.at = Place {
            note: view.left.note,
            view: view.left.view,
            layout: view.left.layout,
            filter: view.filter.clone(),
            ..Place::default()
        };
        self.scroll = view.left.note.map(|note| (note, view.left.scroll));
        self.resume_scroll = self.scroll;
        self.acts.campaign(Some(id));
        self.widened = None;
        self.form = None;
        self.repairs.clear();
        self.draft_rows.take();
        self.card = None;
        self.open = Open::Note;
        self.answers.clear();
        self.discarded.clear();
        self.ticks.clear();
        self.reveal = self.at.note.map(Reveal::Restore);
        self.reader.clear();
    }

    pub fn restore(&mut self, left: BTreeMap<Uuid, Left>) {
        for (campaign, left) in left {
            self.lists.entry(campaign).or_default().left = left;
        }
    }

    pub fn left(&self) -> BTreeMap<Uuid, Left> {
        let lists = self.lists.iter();
        let mut left: BTreeMap<_, _> = lists.map(|(id, view)| (*id, view.left.clone())).collect();
        if let Some(campaign) = self.campaign {
            let now = left.entry(campaign).or_default();
            now.note = self.at.note;
            (now.view, now.layout) = (self.at.view, self.at.layout);
            now.scroll = self.scroll_of_note();
        }
        left.retain(|_, left| *left != Left::default());
        left
    }

    fn scroll_of_note(&self) -> f32 {
        let own = self.scroll.filter(|(note, _)| self.at.note == Some(*note));
        own.map_or(0., |(_, scroll)| scroll)
    }

    /// Where an earlier start left the note, one time.
    pub fn resume_scroll(&mut self, id: Uuid) -> Option<f32> {
        let (note, scroll) = self.resume_scroll.take()?;
        (note == id).then_some(scroll)
    }

    /// The reader says its place on each frame. The place is kept when it rests, so a scroll
    /// writes one file. Returns the time until then.
    pub fn follow_scroll(&mut self, id: Uuid, scroll: f32) -> Option<Duration> {
        const REST: Duration = Duration::from_millis(500);
        let place = (id, scroll);
        if self.scroll == Some(place) {
            self.scrolling = None;
            return None;
        }
        let since = self.scrolling.filter(|(at, _)| *at == place);
        let (_, since) = *self
            .scrolling
            .insert(since.unwrap_or((place, Instant::now())));
        let left = REST.checked_sub(since.elapsed());
        if left.is_none() {
            self.rest_scroll();
        }
        left
    }

    pub fn rest_scroll(&mut self) {
        if let Some((place, _)) = self.scrolling.take() {
            self.scroll = Some(place);
        }
    }

    /// Follows the index of this frame.
    pub fn refresh(&mut self, index: &ContentIndex, campaign: &Campaign) {
        let generation = index.generation();
        if std::mem::replace(&mut self.repair_seen, generation) != generation
            && let Some(repair) = self.open_repair_mut()
        {
            repair.follow_disk(campaign);
        }
        if self
            .checks
            .as_ref()
            .is_some_and(|(seen, _)| *seen == generation)
        {
            return;
        }
        self.checks = Some((generation, Arc::clone(&index.world_checks)));
        // History keeps only the latest actions. Stop checking a note once
        // its last Undo leaves history.
        let live: HashSet<_> = self
            .acts
            .newest_first()
            .map(|act| act.object.clone())
            .collect();
        // Test each Undo on the text it will see after the later ones.
        // A note that cannot be read now ends nothing.
        let mut folders =
            splat_content_ui::session_notes::CampaignFolders::new(Some(campaign.files()));
        let mut read = |path: &str| -> Result<_, String> {
            let file = crate::library::note_path(&campaign.path, path)?;
            folders.check_note(&file)?;
            Ok(std::fs::read_to_string(file).map_err(|error| FileFault::read(path, &error)))
        };
        let mut ready = BTreeSet::new();
        self.ticks.retain(|group, changes| {
            changes.retain(|change| live.contains(&change.object));
            if changes.is_empty() {
                return false;
            }
            let Some(at) = checks::task_page(index, group.note) else {
                return true;
            };
            let entry = &index.items[at].entry;
            let Ok(Ok(mut text)) = read(&entry.path) else {
                return true;
            };
            changes.retain(|change| {
                let undo = TaskEdit::Undo(&change.saved);
                let Some((before, _)) = change.tick.put(&text, &entry.name, undo) else {
                    self.acts.changed(&change.object);
                    return false;
                };
                text = before;
                true
            });
            ready.extend(TaskUndo::ready(changes));
            !changes.is_empty()
        });
        // Release in order so Ctrl+Z takes the newest step first.
        for id in ready {
            self.acts.try_again(id);
        }
        // While the refusal is on screen, a new action can look like the
        // one it names. Undo can also leave a different step in the way.
        for changes in self.ticks.values() {
            for change in changes.iter().skip(1) {
                let Some(id) = change.waiting else { continue };
                let required = &changes[0];
                let why = match required.tick.write_source(index) {
                    Ok(_) => self.undo_first(required, &change.object),
                    Err(why) => why,
                };
                self.acts.refuse_again(id, why);
            }
        }
        // The same message on a new read can have a different cause.
        if Arc::ptr_eq(&self.broken_for, &index.broken_paths) {
            return;
        }
        self.draft_rows.take();
        self.broken_for = index.broken_paths.clone();
        self.broken = index
            .broken_world
            .iter()
            .map(|(path, problem)| {
                let (cause, whole) = match read(path) {
                    Ok(Err(fault)) => (Some(fault.cause().to_owned()), fault.headline()),
                    Ok(Ok(text)) => {
                        let cause = repair_problem_in(path, &text, Some(campaign.id)).0;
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
        let repairs =
            repairs.map(|(path, (_, words))| DraftUse::in_file(path.to_owned(), words.to_owned()));
        let answers = self.answers.iter().map(|draft| &draft.tick);
        let answers = answers
            .filter(|tick| !tick.answer.is_empty())
            .map(|tick| DraftUse::of(index, Some(tick.note), &tick.answer));
        let place = self.form.as_ref().and_then(|form| form.place.as_ref());
        let card = self
            .card
            .as_ref()
            .and_then(|card| card.current().place.as_deref());
        let places = place.into_iter().chain(card);
        repairs
            .chain(answers)
            .chain(places.map(SuggestedPlace::draft_use))
            .collect()
    }

    /// Whether a result shows with the open pane.
    pub fn shows_act(&self, object: &str) -> bool {
        let Some((campaign, note, part)) = act_parts(object) else {
            return false;
        };
        self.campaign == Some(campaign)
            && match (note, part.strip_prefix("repair/")) {
                (None, Some(path)) => self.repair_open(path),
                (None, None) => !matches!(self.open, Open::Repair(_)),
                _ if self.at.view == View::Questions => part != "repaired",
                _ => self.at.view == View::Reader && note == self.at.note,
            }
    }

    fn object(&self, part: impl std::fmt::Display) -> String {
        format!("{}/{part}", self.campaign.unwrap_or_default())
    }
}

/// Which note, view and history place is open.
impl WorldPage {
    pub fn pane(&self, index: &ContentIndex) -> Pane {
        match (&self.open, self.at.view) {
            (_, View::Canvases) => Pane::Canvases,
            (Open::Repair(_), _) => Pane::Repair,
            (Open::Form | Open::Card, _) => Pane::Creation,
            (Open::Note, View::Reader) => {
                let note = self.at.note.and_then(|id| index.position(id));
                note.map_or(Pane::Empty, Pane::Note)
            }
            (Open::Note, view) => Pane::Checks(view),
        }
    }

    pub fn row_selected(&self, id: Uuid) -> bool {
        let shown = (self.at.note, self.at.view) == (Some(id), View::Reader);
        shown && self.open == Open::Note
    }

    /// Closes what the pane shows, and keeps each draft.
    pub fn leave_pane(&mut self) {
        self.reader.focus_text = None;
        self.answers.retain(|draft| !draft.tick.answer.is_empty());
        self.close_repair();
        self.form.take_if(|form| !form.touched());
        self.acts.take_refusal();
        self.files.acts.take_refusal();
    }

    pub fn open_view(&mut self, view: View) {
        self.at.view = view;
        self.leave_pane();
    }

    pub fn open_canvas(&mut self, name: String) {
        self.canvas = Some(name);
        self.open_view(View::Canvases);
    }

    pub fn press_note(&mut self, id: Uuid) {
        if self.at.note != Some(id) {
            self.at.passage = self.visits.resume(self.campaign, id);
        }
        self.at.note = Some(id);
        self.reveal = Some(Reveal::Open(id));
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

    /// Pressing the result that a pause just showed keeps its place in Back.
    pub fn open_result(&mut self, id: Uuid, target: Option<Passage>) {
        if self.row_selected(id)
            && self
                .at
                .passage
                .as_ref()
                .and_then(|jump| jump.target.as_ref())
                == target.as_ref()
        {
            self.reader.show_passage(Some(id), target);
            self.press_note(id);
        } else {
            let named = target.is_none() && !self.at.search.trim().is_empty();
            self.open_passage(id, target);
            if named {
                // The name matches, so the note opens without the mark of an earlier search.
                self.visits.restore(self.campaign, id, None);
                self.at.passage = None;
            }
        }
    }

    pub fn open_passage(&mut self, id: Uuid, target: Option<Passage>) {
        self.reader.show_passage(Some(id), target);
        self.visit(id);
    }

    fn visit(&mut self, id: Uuid) {
        self.press_note(id);
        if let Some((_, target)) = &self.reader.passage {
            let jump = |id| {
                let target = Some(target.clone());
                Some(Arc::new(Jump { id, target }))
            };
            self.at.passage = self.visits.jump(self.campaign, id, jump);
        }
    }

    /// Opens the note at its title. Back still finds the places of its earlier visits.
    pub fn start_note(&mut self, id: Uuid) {
        self.press_note(id);
        let jump = |id| Some(Arc::new(Jump { id, target: None }));
        self.at.passage = self.visits.jump(self.campaign, id, jump);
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

    pub fn place(&self) -> Place {
        let repair = self.open_repair().map(|repair| repair.path.clone());
        Place {
            repair,
            ..self.at.clone()
        }
    }

    pub fn shows(&self, place: &Place) -> bool {
        self.place() == *place
    }

    pub fn open_place(&mut self, campaign: &Campaign, place: &Place) {
        self.follow_campaign(campaign.id);
        self.leave_pane();
        self.at = place.clone();
        self.reveal = place.note.map(Reveal::Restore);
        self.widened = None;
        if let Some(id) = place.note {
            self.visits
                .restore(self.campaign, id, place.passage.clone());
        }
        self.reader.show_passage(None, None);
        if let Some(path) = self.at.repair.take() {
            self.press_repair(campaign, &path);
        }
    }

    /// Follows the notes that a file act took away or moved.
    pub fn follow_files(&mut self, lookup: &mut Lookup) {
        for went in std::mem::take(&mut self.files.went) {
            match went {
                Went::Gone(id, card) => {
                    let shown = self.row_selected(id);
                    if self.at.note == Some(id) {
                        self.reader.focus_text = None;
                        self.at.note = None;
                        self.reveal = None;
                    }
                    let card = match card {
                        Some(SavedCard::Lookup(card)) => Some(card),
                        Some(SavedCard::World(card)) => {
                            self.card = Some(OpenCard::new(card));
                            if shown {
                                self.open = Open::Card;
                            }
                            None
                        }
                        _ => {
                            self.deleted = self.deleted.or(shown.then_some(id));
                            None
                        }
                    };
                    lookup.creation_undone(id, card);
                }
                Went::Moved {
                    from: (from, _),
                    to: (to, path),
                } => {
                    if let Layout::Within(scope) = &mut self.at.layout
                        && scope.place == from
                    {
                        scope.place = to;
                    }
                    if self.at.note == Some(from) {
                        self.press_note(to);
                    }
                    lookup.follow_moved(from, to, &path);
                }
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
        kind: &WorldType,
        source: Option<Uuid>,
    ) -> Option<SuggestedPlace> {
        if !SuggestedPlace::suits(kind) {
            return None;
        }
        let id = match self.at.layout {
            Layout::Within(scope) => scope.place,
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
        let of = WorldType::from_words(kind);
        let place = index.and_then(|index| self.place_for_new(index, &of, self.at.note));
        let name = index.and_then(|index| self.search_name(index).map(str::to_owned));
        self.begin_form(kind, &name.unwrap_or_default(), place);
    }

    /// Opens a new form, or the one that the DM did not finish.
    pub fn begin_form(&mut self, kind: &str, name: &str, place: Option<SuggestedPlace>) {
        self.open_held_form();
        match &self.form {
            None => self.form = Some(NewForm::new(kind, name, place)),
            Some(form) if form.kind != kind || !(name.is_empty() || form.name == name) => {
                let why = "Create or discard this note to start another.";
                self.acts.refuse(why);
            }
            Some(_) => {}
        }
    }

    pub fn open_held_form(&mut self) {
        self.open_view(View::Reader);
        if let Some(form) = &mut self.form {
            form.focus_name = true;
        }
        self.open = Open::Form;
    }

    /// The form that waits, when the pane does not show it.
    pub fn held_form(&self) -> Option<&NewForm> {
        self.form.as_ref().filter(|_| self.open != Open::Form)
    }

    pub fn new_form(&self) -> Option<&NewForm> {
        self.form.as_ref().filter(|_| self.open == Open::Form)
    }

    pub fn edit_form(&mut self, edit: impl FnOnce(&mut NewForm)) {
        if let Some(form) = &mut self.form {
            edit(form);
            self.acts.take_refusal();
        }
    }

    pub fn take_focus_new_name(&mut self) -> bool {
        let form = self.form.as_mut().filter(|_| self.open == Open::Form);
        form.is_some_and(|form| std::mem::take(&mut form.focus_name))
    }

    pub fn discard_form(&mut self) {
        self.leave_pane();
        if let Some(form) = self.form.take() {
            let name = form.title().to_owned();
            self.acts.discarded(self.object("form"), name, move |page| {
                if let Some(other) = &page.form {
                    return Err(format!("Create or discard {} first.", other.title()));
                }
                page.form = Some(form.clone());
                page.open_held_form();
                Ok(())
            });
        }
    }

    fn refused_create(&mut self, campaign: &Campaign, error: world::CreateError) {
        match error {
            // The form or card shows the current problem at its button.
            world::CreateError::Template(..) => self.reload.add(Changed::templates(campaign.id)),
            world::CreateError::Other(why) => self.acts.refuse(why),
        }
    }

    pub fn create(&mut self, campaign: &Campaign, index: &ContentIndex, read: IndexRead<'_>) {
        let form = self.form.as_mut().filter(|_| self.open == Open::Form);
        let Some(form) = form.filter(|_| self.campaign == Some(campaign.id)) else {
            return;
        };
        if form.name.trim().is_empty() {
            form.tried = true;
            return;
        }
        let (kind, place) = (form.world_type(), form.place.as_ref());
        // The form says such a fault at its button.
        if world::destination(index, &form.name, &kind).is_err() {
            return;
        }
        match world::create_placed(campaign, Some(index), place, &form.name, &kind, "") {
            Ok(made) => {
                self.form = None;
                self.made(campaign, made, None, read);
            }
            Err(error) => self.refused_create(campaign, error),
        }
    }

    pub fn open_from_library(&mut self, campaign: &Campaign, made: MadeNote, read: IndexRead<'_>) {
        self.follow_campaign(campaign.id);
        self.made(campaign, made, None, read);
    }

    fn made(
        &mut self,
        campaign: &Campaign,
        made: MadeNote,
        card: Option<SavedCard>,
        read: IndexRead<'_>,
    ) {
        self.reload.add(Changed::note(campaign.id, &made.relative));
        let focus = TextFocus::after_create(campaign, &made, read);
        let id = self.files.record(campaign, made, card);
        self.press_note(id);
        self.reader.focus_text = Some(focus);
    }

    pub fn card(&self) -> Option<&OpenCard<GeneratedCard>> {
        self.card.as_ref().filter(|_| self.open == Open::Card)
    }

    pub fn held_npc(&self) -> Option<&str> {
        let card = self.card.as_ref()?;
        Some(card.current().npc.name.as_str())
    }

    /// The name of a card that the pane does not show.
    pub fn held_name(&self) -> Option<&str> {
        self.held_npc().filter(|_| self.open != Open::Card)
    }

    pub fn open_held(&mut self) {
        if self.card.is_some() {
            self.open_view(View::Reader);
            self.open = Open::Card;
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
        let own = self.held_npc().unwrap_or(world::UNSAVED_NPC);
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
                    place: self
                        .place_for_new(index, &WorldType::NPC, self.at.note)
                        .map(Arc::new),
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
            self.acts.take_refusal();
        }
    }

    pub fn card_act(
        &mut self,
        act: CardAct,
        campaign: &Campaign,
        index: &ContentIndex,
        read: IndexRead<'_>,
    ) {
        let Some(open) = self.card.as_mut().filter(|_| self.open == Open::Card) else {
            return;
        };
        let action = match act {
            CardAct::Again => Reroll::All,
            CardAct::Reroll(part) => Reroll::Part(part),
            CardAct::UndoReroll => {
                open.undo();
                self.acts.take_refusal();
                return;
            }
            CardAct::Save => {
                let card = open.current().clone();
                let (npc, place) = (&card.npc, card.place.as_deref());
                let (kind, details) = (WorldType::NPC, npc.details());
                let name = &npc.name;
                match world::create_placed(campaign, Some(index), place, name, &kind, &details) {
                    Ok(made) => {
                        self.card = None;
                        self.made(campaign, made, Some(SavedCard::World(card)), read);
                    }
                    Err(error) => self.refused_create(campaign, error),
                }
                return;
            }
            CardAct::Discard => return self.discard_card(),
        };
        match open.reroll(action, index.npc_tables()) {
            Ok(()) => drop(self.acts.take_refusal()),
            Err(why) => self.acts.refuse(why),
        }
    }

    fn discard_card(&mut self) {
        let Some(card) = self.card.take().map(OpenCard::into_current) else {
            return;
        };
        self.open = Open::Note;
        let name = card.npc.name.clone();
        self.acts.discarded(self.object("npc"), name, move |page| {
            if let Some(other) = page.held_npc() {
                return Err(format!("Save or discard {other} first."));
            }
            page.card = Some(OpenCard::new(card.clone()));
            page.open_held();
            Ok(())
        });
    }
}

/// The notes that Splat cannot read.
impl WorldPage {
    /// A recovered or undone repair keeps its own baseline. A different open
    /// pane stays open. The rail and the list can bring this repair back.
    fn restore_repair(&mut self, campaign: &Campaign, path: &str, words: (String, String)) -> bool {
        if self
            .repairs
            .iter()
            .any(|open| open.path == path && open.dirty())
        {
            return false;
        }
        let mut repair = Repair::from_draft(path.to_owned(), words);
        repair.follow_disk(campaign);
        self.repairs.retain(|open| open.path != path);
        if repair.dirty() || self.repair_open(path) {
            self.repairs.push(repair);
        }
        self.draft_changed(path);
        true
    }

    /// False when Splat cannot read the file. Then the pane keeps what it shows.
    pub fn press_repair(&mut self, campaign: &Campaign, path: &str) -> bool {
        self.follow_campaign(campaign.id);
        let kept = |repair: &Repair| repair.path == path && repair.dirty();
        let read = if self.repairs.iter().any(kept) {
            None
        } else {
            match Repair::open(campaign, path) {
                Ok(repair) => Some(repair),
                Err(why) => {
                    self.acts.refuse(why);
                    return false;
                }
            }
        };
        self.open_view(View::Reader);
        self.repairs.extend(read);
        self.open = Open::Repair(path.to_owned());
        self.draft_changed(path);
        // The file can hold the words of the draft now. It is no draft then, and stays open.
        if let Some(repair) = self.open_repair_mut() {
            repair.follow_disk(campaign);
        }
        true
    }

    pub fn open_repair(&self) -> Option<&Repair> {
        let Open::Repair(path) = &self.open else {
            return None;
        };
        self.repairs.iter().find(|repair| repair.path == *path)
    }

    pub fn repair_open(&self, path: &str) -> bool {
        matches!(&self.open, Open::Repair(open) if open == path)
    }

    fn open_repair_mut(&mut self) -> Option<&mut Repair> {
        let Open::Repair(path) = &self.open else {
            return None;
        };
        self.repairs.iter_mut().find(|repair| repair.path == *path)
    }

    /// Closes the editor. Unsaved words stay as a draft.
    pub fn close_repair(&mut self) {
        if let Open::Repair(path) = std::mem::take(&mut self.open) {
            self.draft_changed(&path);
        }
        self.repairs.retain(Repair::dirty);
    }

    pub fn edit_repair(&mut self, words: &str) {
        if let Some(repair) = self.open_repair_mut()
            && repair.set_text(words)
        {
            let object = format!("repair/{}", repair.path);
            self.acts.changed(self.object(object));
        }
    }

    pub fn save_repair(&mut self, campaign: &Campaign, review: Option<Review>) {
        let texts = self.reader.texts().clone();
        let Some(repair) = self.open_repair_mut() else {
            return;
        };
        let (id, object) = (repair.entry_id(), format!("repair/{}", repair.path));
        if !repair.save(&texts, campaign, review) {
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
    pub fn reload_repair(&mut self, campaign: &Campaign, review: Option<Review>) {
        let Some(repair) = self.open_repair_mut() else {
            return;
        };
        let Some(draft) = repair.reload(campaign, review) else {
            return;
        };
        let path = repair.path.clone();
        let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
        let (words, verb) = if review.is_some() {
            let words = "Reloaded from disk. Your draft is kept until you edit.".to_owned();
            (words, "reload")
        } else {
            (format!("Discarded the draft of “{name}”."), "discard of")
        };
        let campaign = campaign.clone();
        self.acts.done(
            self.object(format_args!("repair/{path}")),
            words,
            format!("Undo {verb} {name}"),
            move |page| {
                if !page.restore_repair(&campaign, &path, draft.clone()) {
                    return Err(format!(
                        "Save or discard the current repair of {path} first."
                    ));
                }
                Ok(())
            },
        );
    }

    pub fn dirty(&self) -> bool {
        self.dirty_repairs().next().is_some()
    }

    pub fn dirty_repairs(&self) -> impl Iterator<Item = &str> {
        let dirty = self.repairs.iter().filter(|repair| repair.dirty());
        dirty.map(|repair| repair.path.as_str())
    }

    pub fn broken_rows(&self) -> BrokenRows {
        BrokenRows {
            paths: self.broken_for.clone(),
            files: self.broken.clone(),
            shown: self.broken_for.matching(&self.at.search),
        }
    }

    /// An unreadable file already has a row. Opening or closing it leaves the list in place.
    fn draft_changed(&mut self, path: &str) {
        if self.broken_for.position(path).is_none() {
            self.draft_rows.take();
        }
    }

    /// Only a hidden draft of a readable or missing file needs its own row.
    /// Edits in the open repair cannot change this list.
    pub fn draft_repairs(&self) -> &design::memo::Revised<Vec<String>> {
        self.draft_rows.get_or_init(|| {
            let paths = self
                .dirty_repairs()
                .filter(|path| !self.repair_open(path) && self.broken_for.position(path).is_none())
                .map(str::to_owned)
                .collect();
            design::memo::Revised::new(paths)
        })
    }
}

/// An unreadable file keeps its place and explanation from the same scan.
#[derive(Clone, Default)]
pub struct BrokenRows {
    paths: Arc<BrokenPaths>,
    files: Arc<[(String, String, String)]>,
    shown: crate::matching::Shown,
}

impl BrokenRows {
    pub fn len(&self) -> usize {
        self.shown.len()
    }

    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }

    pub fn get(&self, row: usize) -> Option<&(String, String, String)> {
        self.files.get(self.shown.at(row)?)
    }

    pub fn row_of(&self, path: &str) -> Option<usize> {
        self.shown.row_of(self.paths.position(path)?)
    }
}

/// Questions and their answers.
impl WorldPage {
    pub fn checks(&self) -> Option<&Checks> {
        self.checks.as_ref().map(|(_, checks)| &**checks)
    }

    /// The question of a line, when the DM can tick or answer it now.
    pub fn question(&self, index: &ContentIndex, found: &Found) -> Option<Tick> {
        let tick = self.tick(index, found)?;
        self.matching(&tick).is_none().then_some(tick)
    }

    fn tick(&self, index: &ContentIndex, found: &Found) -> Option<Tick> {
        let task = &found.open_box.as_ref()?.1;
        let note = index.items[found.page].entry.id;
        if checks::task_page(index, note) != Some(found.page) {
            return None;
        }
        Some(Tick {
            campaign: self.campaign?,
            note,
            task: task.clone(),
            answer: String::new(),
            question: found.words.clone(),
            note_name: index.shown_name(found.page),
        })
    }

    /// The unsaved answer of a question.
    fn matching(&self, tick: &Tick) -> Option<&AnswerDraft> {
        let mut answers = self.answers.iter();
        answers.find(|draft| draft.tick.asks_the_same(tick))
    }

    pub fn answer_for(&self, index: &ContentIndex, found: &Found) -> Option<&AnswerDraft> {
        let note = index.items[found.page].entry.id;
        if self.answers.iter().all(|draft| draft.tick.note != note) {
            return None;
        }
        self.matching(&self.tick(index, found)?)
    }

    pub fn has_answers(&self) -> bool {
        !self.answers.is_empty()
    }

    /// The Questions view covers all notes. A reader keeps only its own answers.
    pub fn has_answer_text(&self, note: Option<Uuid>) -> bool {
        self.answers.iter().any(|draft| {
            note.is_none_or(|id| draft.tick.note == id) && !draft.tick.answer.is_empty()
        })
    }

    fn move_targets<'a>(
        &'a self,
        index: &'a ContentIndex,
        at: usize,
        draft: &Tick,
    ) -> Option<impl Iterator<Item = Tick> + 'a> {
        let on = index.world_checks.questions.on(at);
        let mut found = on.iter().filter_map(|found| self.tick(index, found));
        if found.any(|tick| tick.asks_the_same(draft)) {
            return None;
        }
        Some(
            on.iter()
                .filter(|found| found.asks)
                .filter_map(move |found| self.question(index, found)),
        )
    }

    /// Each answer without its question, where it can go and why Save must wait.
    pub fn lost_answers<'a>(
        &'a self,
        index: &ContentIndex,
    ) -> Vec<(&'a AnswerDraft, Vec<Tick>, String)> {
        let lost = |draft: &'a AnswerDraft| {
            let tick = &draft.tick;
            let at = match tick.source(index) {
                Ok(at) => at,
                Err(mut help) => {
                    if index.missing_world_note(tick.note) {
                        help.push_str(" If you moved or renamed a plain note, restore its name and folder or copy your draft to the new file.");
                    }
                    return Some((draft, Vec::new(), help));
                }
            };
            let open: Vec<_> = self.move_targets(index, at, tick)?.collect();
            let help = tick.missing_question(!open.is_empty());
            Some((draft, open, help))
        };
        self.answers.iter().filter_map(lost).collect()
    }

    /// Gives an answer that lost its question to the question that the DM chose.
    pub fn move_answer(&mut self, id: Uuid, to: &Tick) {
        let free = self.matching(to).is_none();
        if let Some(draft) = self.answers.iter_mut().find(|draft| draft.id == id && free) {
            let answer = std::mem::take(&mut draft.tick.answer);
            draft.tick = Tick {
                answer,
                ..to.clone()
            };
        }
    }

    fn keep_answer(&mut self, tick: Tick) -> Uuid {
        let id = Uuid::new_v4();
        self.answers.push(AnswerDraft { id, tick });
        id
    }

    /// Opens an answer to write under its question.
    pub fn start_answer(&mut self, tick: Tick) -> Option<Uuid> {
        if tick.reopening() || self.matching(&tick).is_some() {
            return None;
        }
        Some(self.keep_answer(tick))
    }

    pub fn edit_answer(&mut self, id: Uuid, words: &str) {
        if let Some(draft) = self.answers.iter_mut().find(|draft| draft.id == id) {
            words.clone_into(&mut draft.tick.answer);
        }
    }

    /// A position counts twins under one heading. Name the heading when the
    /// same question also occurs elsewhere in the note.
    fn question_place(&self, tick: &Tick, saved: Option<&Task>) -> String {
        tick.place(tick.position(saved), self.name_section(tick))
    }

    fn name_section(&self, tick: &Tick) -> bool {
        let elsewhere =
            |words: &str, task: &Task| words == tick.question && task.under != tick.task.under;
        let in_note = self.reader.index.as_ref().is_some_and(|index| {
            let Some(at) = index.position(tick.note) else {
                return false;
            };
            let checks = &index.world_checks;
            let open = checks.questions.on(at);
            let resolved = checks.resolved.on(at);
            open.iter().chain(resolved).any(|row| {
                row.open_box
                    .as_deref()
                    .is_some_and(|(_, task)| elsewhere(&row.words, task))
            })
        });
        // Saving an answer changes the line, but its Undo still names the original question.
        let same = |old: &Tick| old.note == tick.note && elsewhere(&old.question, &old.task);
        let mut changes = self.ticks.values().flatten();
        let mut discards = self.discarded.iter().filter_map(Weak::upgrade);
        in_note || changes.any(|old| same(&old.tick)) || discards.any(|old| same(&old.tick))
    }

    /// “Latest” can only mean a newer tick or reopening. “Later answer”
    /// also fits an answer between the refused step and the required one.
    fn undo_first(&self, required: &TaskUndo, refused: &str) -> String {
        let mut later = HashSet::new();
        let mut actions = self
            .acts
            .newest_first()
            .filter_map(|act| Some((&act.object, act.undo.as_ref()?)));
        while let Some((object, label)) = actions.next() {
            if object != &required.object {
                later.insert(object);
                continue;
            }
            let tick = &required.tick;
            if !tick.answer.is_empty() {
                let between = actions
                    .map(|(object, _)| object)
                    .take_while(|id| *id != refused);
                later.extend(between);
            }
            let subject = tick.undo_subject();
            let position = tick.position(Some(&required.saved));
            let section = self.name_section(tick);
            // Only a position or heading in the instruction can rule out a match.
            let ambiguous = self.ticks.values().flatten().any(|other| {
                later.contains(&other.object)
                    && (!section || tick.task.under == other.tick.task.under)
                    && (position.1 <= 1 || position == other.tick.position(Some(&other.saved)))
                    && subject == other.tick.undo_subject()
            });
            let what = if ambiguous {
                label.clone()
            } else {
                let place = tick.place(position, section);
                format!("Undo the {subject}{place}")
            };
            return format!("{what} first. Nothing was written.");
        }
        "The required Undo is no longer available. Nothing was written.".into()
    }

    /// A tick can be repeated on the same line, even with no twin.
    /// Keep each live action distinct in the result and on its Undo button.
    fn action_name(&self, verb: &str, name: &str) -> String {
        let prefix = format!("Undo {verb} ");
        let labels = self
            .acts
            .newest_first()
            .filter_map(|act| act.undo.as_deref());
        let used: HashSet<_> = labels
            .filter_map(|label| label.strip_prefix(&prefix))
            .collect();
        let mut next = name.to_owned();
        let mut n = 1;
        while used.contains(next.as_str()) {
            n += 1;
            next = format!("{name} ({} time)", design::ordinal(n));
        }
        next
    }

    /// Takes an answer away. Written words leave an Undo.
    pub fn discard_answer(&mut self, id: Uuid) {
        let Some(at) = self.answers.iter().position(|draft| draft.id == id) else {
            return;
        };
        let tick = self.answers.remove(at).tick;
        if tick.answer.is_empty() {
            return;
        }
        let another = self
            .discarded
            .iter()
            .filter_map(Weak::upgrade)
            .any(|old| old.tick.question == tick.question);
        let mut name = tick.question.clone();
        let place = self.question_place(&tick, None);
        if !place.is_empty() || another {
            let answer = design::short_name(&tick.answer, "");
            name.push_str(&format!("{place} · {answer}"));
        }
        let name = self.action_name("discard of", &name);
        let object = tick.object(id);
        let place = match tick.task.which {
            Tick::UNASSIGNED => AnswerPlace::Ambiguous,
            which => AnswerPlace::At(which),
        };
        let discarded = Rc::new(DiscardedAnswer {
            place: RefCell::new(place),
            tick,
        });
        self.discarded.retain(|old| old.strong_count() > 0);
        self.discarded.push(Rc::downgrade(&discarded));
        self.acts
            .discarded(object, name, move |page| discarded.restore(page));
    }

    pub fn save_answer(&mut self, id: Uuid) -> bool {
        let Some(draft) = self.answers.iter().find(|draft| draft.id == id) else {
            return false;
        };
        if draft.tick.answer.trim().is_empty() || !self.decide(draft.tick.clone()) {
            return false;
        }
        self.answers.retain(|draft| draft.id != id);
        true
    }

    /// Ticks, answers or opens a question again in its note.
    pub fn decide(&mut self, tick: Tick) -> bool {
        let object = tick.object(Uuid::new_v4());
        let saved = match self.write_task(&object, &tick, TaskEdit::Decide) {
            Ok(saved) => saved,
            Err(why) => {
                self.acts.refuse(why);
                return false;
            }
        };
        let (done, verb) = match (tick.reopening(), tick.answer.is_empty()) {
            (true, _) => ("Reopened", "reopen"),
            (false, true) => ("Ticked", "tick"),
            (false, false) => ("Answered", "answer"),
        };
        let mut what = format!("“{}”", tick.question);
        if !tick.answer.is_empty() {
            let answer = design::short_name(&tick.answer, "");
            what.push_str(&format!(" with “{answer}”"));
        }
        let place = self.question_place(&tick, Some(&saved));
        let what = format!("{what}{place} in {}", tick.note_name);
        let what = self.action_name(verb, &what);
        let words = format!("{done} {what}.");
        let label = format!("Undo {verb} {what}");
        if tick.answer.is_empty() {
            self.acts.done(object.clone(), words, label, move |page| {
                page.write_task(&object, &tick, TaskEdit::Undo(&saved))
                    .map(drop)
            });
        } else {
            // Undo restores the answer as a draft. A refused Redo leaves it there.
            let mut restored = None;
            self.acts.swap(object.clone(), words, label, Redo::NoWords, move |page| {
                restored = match (restored, page.matching(&tick)) {
                    (None, None) => {
                        page.write_task(&object, &tick, TaskEdit::Undo(&saved))?;
                        Some(page.keep_answer(tick.clone()))
                    }
                    (Some(id), Some(draft)) if draft.id == id && draft.tick == tick => {
                        page.write_task(&object, &tick, TaskEdit::Redo(&saved))?;
                        page.answers.retain(|draft| draft.id != id);
                        None
                    }
                    _ => {
                        return Err(format!(
                            "The draft for “{}” changed. Nothing was written. Check {TASKS_TITLE}.",
                            tick.question
                        ));
                    }
                };
                Ok(())
            });
        }
        true
    }

    /// Gives a task of the question’s note other words. The answer is its name after that.
    fn write_task(
        &mut self,
        object: &str,
        tick: &Tick,
        edit: TaskEdit<'_>,
    ) -> Result<Task, String> {
        let (Some(campaign), Some(index)) = (&self.reader.campaign, &self.reader.index) else {
            return Err("The campaign’s notes are still loading.".into());
        };
        if campaign.id != tick.campaign {
            return Err("This tick belongs to another campaign. Nothing was changed.".into());
        }
        let at = tick.write_source(index)?;
        let item = &index.items[at];
        if tick.task.which == Tick::UNASSIGNED {
            let free = self
                .move_targets(index, at, tick)
                .and_then(|mut targets| targets.next());
            let help = tick.missing_question(free.is_some());
            return Err(format!("{help} Nothing was written."));
        }
        let group = tick.group();
        let from = match edit {
            TaskEdit::Undo(saved) => {
                if let Some(changes) = self.ticks.get_mut(&group)
                    && let Some(at) = changes.iter().position(|change| change.object == object)
                    && at > 0
                {
                    changes[at].waiting = self
                        .acts
                        .newest_first()
                        .find(|act| act.object == object)
                        .map(|act| act.id);
                    return Err(self.undo_first(&self.ticks[&group][0], object));
                }
                saved
            }
            TaskEdit::Decide | TaskEdit::Redo(_) => &tick.task,
        };
        let mut moved = Vec::new();
        let (entry, mut now) = (&item.entry, None);
        self.reader
            .texts()
            .write(campaign, &entry.path, entry.id, |before| {
                let (after, name) = tick.put(before, &entry.name, edit).ok_or_else(|| {
                    let name = &entry.name;
                    format!("This question changed in {name}. Nothing was written.")
                })?;
                for (at, draft) in self.answers.iter().enumerate() {
                    let answer = &draft.tick;
                    if answer.note == tick.note
                        && let Some(which) = answer.after_edit(answer.task.which, from, &name)?
                    {
                        moved.push((at, which));
                    }
                }
                now = Some(name);
                Ok(after)
            })?;
        self.reload.add(index.changed_note(tick.note));
        let now = now.ok_or("Nothing was written.")?;
        for (at, which) in moved {
            self.answers[at].tick.task.which = which;
        }
        for discarded in self.discarded.iter().filter_map(Weak::upgrade) {
            if discarded.tick.note == tick.note {
                discarded.follow(object, from, &now);
            }
        }
        let changes = self.ticks.entry(group).or_default();
        if matches!(edit, TaskEdit::Undo(_)) {
            changes.retain(|change| change.object != object);
            if let Some(id) = TaskUndo::ready(changes) {
                self.acts.try_again(id);
            }
        } else {
            changes.push_front(TaskUndo {
                object: object.to_owned(),
                tick: tick.clone(),
                saved: now.clone(),
                waiting: None,
            });
        }
        Ok(now)
    }

    /// The lists under the notes, the questions and the suggestions, while there are any: each
    /// with its title, its short count and its words.
    pub fn check_rows(&self) -> Vec<(View, &'static str, String, String)> {
        let Some(checks) = self.checks() else {
            return Vec::new();
        };
        let (open, resolved) = (checks.questions.len(), checks.resolved.len());
        let mut rows = Vec::new();
        if open + resolved > 0 || self.at.view == View::Questions || self.has_answers() {
            let mut count = open.to_string();
            let mut detail = format!("{open} open · {resolved} resolved");
            if self.has_answers() {
                let unfinished = format!(" · {} unfinished", self.answers.len());
                count.push_str(&unfinished);
                detail.push_str(&unfinished);
            }
            rows.push((View::Questions, TASKS_TITLE, count, detail));
        }
        let problems = checks.problems();
        if problems > 0 || self.at.view == View::Problems {
            let detail = design::count(problems, "suggestion", "suggestions");
            rows.push((View::Problems, PROBLEMS_TITLE, problems.to_string(), detail));
        }
        rows
    }
}

/// The list of notes.
impl WorldPage {
    pub fn header_counts(index: &ContentIndex) -> (Option<String>, Option<String>, Option<String>) {
        let broken = index.broken_world.len();
        let count = index.world_pages().len() + broken;
        let fixing = index.note_faults().count();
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
            && index.world_checks.requests().is_empty()
            && matches!(
                self.at.layout,
                Layout::Places | Layout::Types | Layout::Folders
            )
            && self.at.search.trim().is_empty()
            && self.at.filter.is_empty()
            && self.form.is_none()
            && self.card.is_none()
            && self.answers.is_empty()
            && !self.dirty()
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
    pub fn groups(&mut self, index: &ContentIndex) -> Arc<WorldList> {
        self.choose_first_layout(index);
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
            if plain
                && layout == Layout::Places
                && let Some(at) = index.added_since(kept.generation)
            {
                Arc::make_mut(&mut kept.groups)
                    .entry(heading(UNPLACED))
                    .or_insert_with(|| WorldRows::unplaced(index, Vec::new()))
                    .insert_unplaced(index, at);
                kept.generation = generation;
                return kept.groups.clone();
            }
        }
        let (groups, answer, shown) = groups_of(layout, index, &search, filter);
        let groups = Arc::new(groups);
        let can_name_note = world::files::valid_note_name(&search)
            && filter.is_empty()
            && !index.has_file_named(&search)
            && index.unread_with_file(&search).is_none()
            && !crate::lookup::filters::Query::parse(&search).filtered()
            && !index.world_named(&shown, &search);
        let best = if search.is_empty() {
            None
        } else {
            index.world_best(answer.as_ref(), shown)
        };
        self.groups = Some(GroupsKept {
            layout,
            filter: filter.clone(),
            generation,
            can_name_note,
            groups: groups.clone(),
            best,
            answer: answer.map(Rc::new),
            search,
        });
        groups
    }

    /// A campaign with no place and no type and with notes in two folders below its own, such as a
    /// vault from before Splat, starts with the folders that the DM made. Later the DM chooses.
    fn choose_first_layout(&mut self, index: &ContentIndex) {
        let looked = FirstVisit::NoNote(index.generation());
        if self.first_visit == FirstVisit::Over || self.first_visit == looked {
            return;
        }
        #[cfg(any(test, feature = "test-support"))]
        {
            self.first_looks += 1;
        }
        let notes = || (0..index.items.len()).filter(|&at| index.world_facets_of(at).is_some());
        if notes().next().is_none() {
            self.first_visit = looked;
            return;
        }
        self.first_visit = FirstVisit::Over;
        let sorted = |at| index.items[at].entry.kind == "world" || on_tree(index, at);
        let folders = notes().map(|at| index.world_folder(at).1);
        let folders: BTreeSet<_> = folders.filter(|folder| !folder.is_empty()).collect();
        if self.at.layout == Layout::Places && !notes().any(sorted) && folders.len() > 1 {
            // The view stays: an earlier start can have left the questions open.
            self.at.layout = Layout::Folders;
            self.list_view().left.grouped = true;
        }
    }

    /// What the search of these groups found. None without words.
    pub fn answer(&self) -> Option<Rc<Answer>> {
        self.groups.as_ref()?.answer.clone()
    }

    /// The notes tied for first. No suggestion when two names are exact.
    pub fn best(&self) -> Option<&RoaringBitmap> {
        self.groups.as_ref()?.best.as_ref()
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

    pub fn show_notes(&mut self) {
        self.at.view = View::Reader;
    }

    pub fn show_stories(&mut self, layout: Layout, index: &ContentIndex) {
        self.show_list(layout);
        if self.at.note.is_none() && matches!(self.pane(index), Pane::Empty) {
            let groups = self.groups(index);
            // A story that is set aside or resolved waits for the DM to choose it.
            let live = |(key, _): &(&GroupKey, _)| key.0 <= world::stories::LIVE;
            let first = groups
                .iter()
                .filter(live)
                .find_map(|(_, notes)| notes.get(0));
            if let Some((at, _)) = first {
                self.press_note(index.items[at].entry.id);
            }
        }
    }

    /// Groups the list in another way. The search, the filter and the open note stay.
    pub fn show_list(&mut self, layout: Layout) {
        self.first_visit = FirstVisit::Over;
        self.list_view().left.grouped = true;
        self.at.layout = layout;
        self.show_notes();
    }

    /// Lists the notes of one place, and all of them: a search or a filter was for the list before.
    pub fn show_only(&mut self, place: Uuid) {
        let nested = false;
        self.show_list(Layout::Within(Scope { place, nested }));
        self.at.search.clear();
        self.set_filter(Filter::default());
    }

    pub fn details(&self) -> bool {
        let view = self.campaign.and_then(|id| self.lists.get(&id));
        view.is_some_and(|view| view.left.details)
    }

    pub fn set_details(&mut self, shown: bool) {
        self.list_view().left.details = shown;
    }

    pub fn set_filter(&mut self, filter: Filter) {
        self.at.filter = filter;
        self.widened = None;
    }

    /// Shows the open note in the list, without the search that hides it.
    pub fn show_in_list(&mut self) {
        self.at.list_visit += 1;
        if !matches!(self.at.layout, Layout::Types | Layout::Folders) {
            self.at.layout = Layout::Places;
        }
        self.at.search.clear();
        self.reveal = self.at.note.map(Reveal::Open);
    }

    /// A new jump can widen the filter. A return keeps the list the DM left.
    pub fn take_reveal(&mut self, index: &ContentIndex) -> Option<Uuid> {
        let reveal = self.reveal?;
        let (Reveal::Open(id) | Reveal::Restore(id)) = reveal;
        let position = index.position(id)?;
        self.reveal = None;
        if self.at.note != Some(id) {
            return None;
        }
        if let Some(facets) = index.world_facets_of(position)
            && !self.at.filter.matches(facets)
        {
            if matches!(reveal, Reveal::Restore(_)) {
                return None;
            }
            self.at.filter = self.at.filter.widened_to(facets);
            self.widened = Some(index.items[position].entry.name.clone());
        }
        if !self.at.search.trim().is_empty() {
            return Some(id);
        }
        let tree = self.tree_shown();
        let key = match self.at.layout {
            Layout::Storylines => world::stories::group(&index.items[position]),
            Layout::Within(_) => heading(PLACES),
            Layout::Folders => index.world_folder(position),
            _ if tree && on_tree(index, position) => heading(PLACES),
            _ if tree => heading(UNPLACED),
            _ => index.world_group_key(position),
        };
        // All the rows revealed here belong to the outermost closed place or group.
        let left = &mut self.list_view().left;
        let mut changed = set_open(&mut left.folded, &key, true);
        let mut child = id;
        while tree
            && !left.closed_places.is_empty()
            && !index.in_place_loop(child)
            && let Some(parent) = index.place_of(child)
        {
            child = index.items[parent].entry.id;
            changed |= set_open(&mut left.closed_places, &child, true);
        }
        if changed {
            self.folds += 1;
        }
        Some(id)
    }

    pub fn folded(&self, key: &GroupKey) -> bool {
        let view = self.campaign.and_then(|id| self.lists.get(&id));
        self.at.search.trim().is_empty() && view.is_some_and(|view| view.left.folded.contains(key))
    }

    pub fn set_folded(&mut self, key: &GroupKey, open: bool) {
        if self.at.search.trim().is_empty()
            && set_open(&mut self.list_view().left.folded, key, open)
        {
            self.folds += 1;
        }
    }

    pub fn place_open(&self, id: Uuid) -> bool {
        let view = self.campaign.and_then(|id| self.lists.get(&id));
        view.is_none_or(|view| !view.left.closed_places.contains(&id))
    }

    pub fn set_place_open(&mut self, id: Uuid, open: bool) {
        if set_open(&mut self.list_view().left.closed_places, &id, open) {
            self.folds += 1;
        }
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
    pub fn has_heading(&self, groups: &WorldList, key: &GroupKey) -> bool {
        match self.at.layout {
            Layout::Within(_) => false,
            Layout::Places => groups.len() > 1 || key.1 != PLACES,
            _ => true,
        }
    }

    pub fn list_row(&self, index: &ContentIndex, position: usize) -> ListRow {
        let mut row = list_row(index, position);
        let item = &index.items[position];
        let details = self.details();
        // A task comes before the reminder target already on the row. Details add the summary below.
        if self.at.layout == Layout::Storylines
            && row.kept.is_empty()
            && world::stories::is_story(item)
        {
            if let Some(task) = index.world_checks.questions.on(position).first() {
                row.detail.clone_from(&task.words);
            } else if row.detail.is_empty() && !details {
                row.detail = item.summary().to_owned();
            }
            row.status.clear();
        }
        // The tree says the place of a note, and the heading of a type says its type.
        if details {
            let kind = match self.at.layout {
                Layout::Places | Layout::Within(_) | Layout::Folders => note_kind(item),
                _ => String::new(),
            };
            row.detail =
                crate::design::joined([row.detail.as_str(), kind.as_str(), item.summary()]);
        }
        let said = match self.at.layout {
            Layout::Within(scope) => index.position(scope.place),
            _ => None,
        };
        if (details || self.at.layout.by_place())
            && !self.tree_shown()
            && let Some(parent) = index.place_of(item.entry.id)
            && said != Some(parent)
        {
            let place = index.shown_name(parent);
            for line in [&mut row.detail, &mut row.kept] {
                *line = crate::design::joined([place.as_str(), line.as_str()]);
            }
        }
        row
    }
}

pub fn note_kind(item: &crate::lookup::Item) -> String {
    if item.is_world_note() {
        "Note".to_owned()
    } else {
        world::type_label(&world::world_type(&item.entry))
    }
}

fn list_row(index: &ContentIndex, position: usize) -> ListRow {
    let item = &index.items[position];
    let entry = &item.entry;
    let name = item.duplicate_name().unwrap_or(&entry.name).to_owned();
    let status = world::status_beside_name(entry);
    let away = !status.is_empty() && world::world_type(entry) == WorldType::NPC;
    if let Some(fault) = index.note_faults().of_note(position) {
        let words = format!("{} {fault}", icons::WARN);
        return ListRow {
            name,
            detail: words.clone(),
            kept: words,
            away,
            status,
        };
    }
    if index.shared_folder(position).is_some() {
        return ListRow {
            name,
            detail: entry.path.clone(),
            kept: entry.path.clone(),
            away,
            status,
        };
    }
    let detail = if world::stories::is_story(item) {
        let target = index.stories.targets(position).next();
        target.map(|at| index.shown_name(at)).unwrap_or_default()
    } else if entry.kind == "world" {
        world::date_words(entry).unwrap_or_default()
    } else {
        String::new()
    };
    ListRow {
        name,
        detail,
        kept: String::new(),
        away,
        status,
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
    index
        .changed_since(generation)
        .is_some_and(|changed| !layout.by_stage() || !changed.iter().any(story))
}

fn groups_of(
    layout: Layout,
    index: &ContentIndex,
    search: &str,
    filter: &Filter,
) -> (WorldList, Option<Answer>, RoaringBitmap) {
    let plain = search.is_empty() && filter.is_empty();
    let (mut shown, answer) = index.world_found(search, filter);
    let others = || (!search.is_empty()).then(|| heading(OTHERS));
    let groups = match layout {
        Layout::Storylines => index.journal_search(&shown, others()),
        Layout::Reminders if plain => index.reminders(),
        Layout::Reminders => index.reminder_search(&shown, others()),
        Layout::Within(scope) => {
            let inside = index.contents(scope.place, scope.nested);
            shown = if plain { inside } else { inside & shown };
            let mut groups = WorldList::new();
            if !shown.is_empty() {
                groups.insert(heading(PLACES), index.in_name_order(shown.clone()));
            }
            groups
        }
        Layout::Places if plain => {
            let all = index.world_groups(shown.iter().map(|at| at as usize));
            let (mut tree, unplaced): (Vec<_>, Vec<_>) = all
                .into_values()
                .flatten()
                .map(|(at, _)| at)
                .partition(|&at| on_tree(index, at));
            let mut groups = WorldList::new();
            if !unplaced.is_empty() {
                groups.insert(heading(UNPLACED), WorldRows::unplaced(index, unplaced));
            }
            if !tree.is_empty() {
                index.sort_positions(&mut tree);
                groups.insert(heading(PLACES), WorldRows::from(index.location_tree(&tree)));
            }
            groups
        }
        Layout::Folders | Layout::Places | Layout::Types => {
            index.world_list(&shown, layout == Layout::Folders)
        }
    };
    (groups, answer, shown)
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use crate::lookup::WorldGroups;
    use splat::content::creature_filter::Facet;
    const OPEN: &str = "## The docks\n- [ ] Who sent Ira?\n- [ ] Who sent Ira?\n";

    fn note(body: &str) -> String {
        let id = Uuid::from_u128(5);
        format!(
            "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: Docks\nsplat_type: location\n---\n\n# Docks\n\n{body}"
        )
    }

    fn docks(dir: &tempfile::TempDir) -> Campaign {
        let campaign = Campaign::local(Uuid::from_u128(7), "Sample", dir.path());
        std::fs::write(dir.path().join("Docks.md"), note(OPEN)).unwrap();
        campaign
    }

    fn refresh_questions(page: &mut WorldPage, campaign: &Campaign) -> Arc<ContentIndex> {
        let index = Arc::new(ContentIndex::load(&[], Some(campaign)).unwrap());
        page.follow_campaign(campaign.id);
        page.reader.follow_index(Some(campaign), Some(&index), true);
        page.refresh(&index, campaign);
        index
    }

    fn draft(page: &mut WorldPage, index: &ContentIndex, at: usize, words: &str) -> Uuid {
        let found = index.world_checks.questions.iter().nth(at).unwrap();
        let tick = page.question(index, found).unwrap();
        let id = page.start_answer(tick).unwrap();
        page.edit_answer(id, words);
        id
    }

    fn restart(mut page: WorldPage, campaign: &Campaign) -> WorldPage {
        let mut drafts = Drafts::new(Some(campaign.id));
        page.recover(&mut drafts, campaign);
        drafts.restart();
        let mut reopened = WorldPage::default();
        reopened.recover(&mut drafts, campaign);
        reopened
    }

    fn discard(
        page: &mut WorldPage,
        index: &ContentIndex,
        at: usize,
        words: &str,
    ) -> design::ResultOrder {
        let id = draft(page, index, at, words);
        page.discard_answer(id);
        page.acts.next(false).unwrap().id
    }

    #[track_caller]
    fn step(page: &mut WorldPage, id: design::ResultOrder) {
        assert_eq!(design::acts::undo(page, |p| &mut p.acts, id), None);
    }

    fn action(page: &WorldPage, id: design::ResultOrder) -> &design::acts::Act<WorldPage> {
        page.acts.newest_first().find(|act| act.id == id).unwrap()
    }

    fn mark(
        page: &mut WorldPage,
        campaign: &Campaign,
        resolved: bool,
        at: usize,
    ) -> design::ResultOrder {
        let index = refresh_questions(page, campaign);
        let checks = &index.world_checks;
        let list = if resolved {
            &checks.resolved
        } else {
            &checks.questions
        };
        let tick = page.question(&index, list.iter().nth(at).unwrap()).unwrap();
        assert!(page.decide(tick), "{:?}", page.acts.refusal());
        page.acts.next(false).unwrap().id
    }

    #[test]
    fn identical_ticks_cannot_reopen_the_other_line() {
        for first in [0, 1] {
            let dir = tempfile::tempdir().unwrap();
            let campaign = docks(&dir);
            let path = dir.path().join("Docks.md");
            let read = || std::fs::read_to_string(&path).unwrap();
            let mut page = WorldPage::default();
            let decide = |page: &mut WorldPage, resolved, at| mark(page, &campaign, resolved, at);
            let either = [
                note("## The docks\n- [x] Who sent Ira?\n- [ ] Who sent Ira?\n"),
                note("## The docks\n- [ ] Who sent Ira?\n- [x] Who sent Ira?\n"),
            ];
            let (one, other) = (&either[first], &either[1 - first]);
            let earlier = decide(&mut page, false, first);
            assert_eq!(&read(), one);
            let later = decide(&mut page, false, 0);
            let both = note(&OPEN.replace("[ ]", "[x]"));
            assert_eq!(read(), both);
            let reopened = decide(&mut page, true, first);
            assert_eq!(&read(), other);
            refresh_questions(&mut page, &campaign);
            let step = |page: &mut WorldPage, id| design::acts::undo(page, |p| &mut p.acts, id);
            let why = step(&mut page, earlier).expect("an older tick must not reopen its twin");
            assert!(
                why.contains(&format!(
                    "reopening of “Who sent Ira?” ({} of 2) first",
                    first + 1
                )),
                "{why}"
            );
            assert_eq!(&read(), other);

            // A newer reopening in the other position does not match the instruction.
            let pier = dir.path().join("Pier.md");
            let twins = "- [x] Who sent Ira?\n".repeat(2);
            std::fs::write(&pier, &twins).unwrap();
            let rival = 1 - first;
            let newer = decide(&mut page, true, 1 + rival);
            refresh_questions(&mut page, &campaign);
            let label = format!("Undo reopen “Who sent Ira?” ({} of 2) in Pier", rival + 1);
            assert_eq!(action(&page, newer).undo.as_ref(), Some(&label));
            assert_eq!(step(&mut page, earlier), Some(why));
            assert_eq!(step(&mut page, newer), None);
            assert_eq!(std::fs::read_to_string(&pier).unwrap(), twins);

            // The reopened question is now the sole open one, as the other was
            // when it was ticked. The two Undos still have different owners.
            let again = decide(&mut page, false, 0);
            assert_eq!(read(), both);
            refresh_questions(&mut page, &campaign);
            let labels = page.acts.newest_first().filter_map(|a| a.undo.as_deref());
            let ticks: Vec<_> = labels
                .filter(|name| name.starts_with("Undo tick"))
                .collect();
            assert_eq!(ticks.len(), 3);
            assert_ne!(ticks[0], ticks[2], "the same tick needs two names");
            assert_eq!(step(&mut page, again), None);
            assert_eq!(&read(), other);

            // A note edit outside the two tasks does not change the order of their Undos.
            let add = |s: &str| format!("{s}\nThe tide turned.\n");
            std::fs::write(&path, add(other)).unwrap();
            for (id, expected) in [(reopened, &both), (later, one), (earlier, &note(OPEN))] {
                assert_eq!(step(&mut page, id), None);
                assert_eq!(read(), add(expected));
                refresh_questions(&mut page, &campaign);
            }

            // An outside edit swapped the tick and its twin before refresh.
            let tick = decide(&mut page, false, first);
            std::fs::write(&path, add(other)).unwrap();
            let why = step(&mut page, tick).expect("a tick moved to its twin");
            assert!(why.contains("changed in Docks"), "{why}");
            assert_eq!(read(), add(other));
        }
    }

    #[test]
    fn a_later_reopening_in_another_note_needs_the_note_name() {
        let open = "- [ ] Who?\n";
        let closed = "- [x] Who?\n";
        let twins = closed.repeat(2);
        let headings = format!("## East\n{closed}\n## West\n{closed}");
        for (before, place, outside) in [
            (closed, "", false),
            (closed, "", true),
            (&twins, " (1 of 2)", false),
            (&headings, " under “East”", false),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let campaign = docks(&dir);
            let docks = dir.path().join("Docks.md");
            let pier = dir.path().join("Pier.md");
            std::fs::write(&docks, note(open)).unwrap();
            std::fs::write(&pier, before).unwrap();
            let mut page = WorldPage::default();
            let first = mark(&mut page, &campaign, false, 0);
            let required = mark(&mut page, &campaign, true, 0);
            let other = mark(&mut page, &campaign, true, 0);
            refresh_questions(&mut page, &campaign);
            let newer = format!("Undo reopen “Who?”{place} in Pier");
            assert_eq!(action(&page, other).undo.as_ref(), Some(&newer));
            let label = "Undo reopen “Who?” in Docks";
            assert_eq!(action(&page, required).undo.as_deref(), Some(label));
            let why = design::acts::undo(&mut page, |p| &mut p.acts, first).unwrap();
            assert_eq!(why, format!("{label} first. Nothing was written."));
            assert_eq!(std::fs::read_to_string(&docks).unwrap(), note(open));
            if outside {
                std::fs::write(&docks, note(closed)).unwrap();
                refresh_questions(&mut page, &campaign);
                assert_eq!(page.acts.applied(required), None);
            } else {
                step(&mut page, required);
            }
            assert_eq!(std::fs::read_to_string(&docks).unwrap(), note(closed));
            assert_eq!(page.acts.next(false).unwrap().id, first);
            step(&mut page, first);
            assert_eq!(std::fs::read_to_string(&docks).unwrap(), note(open));
            let after = before.replacen(closed, open, 1);
            assert_eq!(std::fs::read_to_string(&pier).unwrap(), after);
            assert_eq!(page.acts.next(false).unwrap().id, other);
        }
    }

    #[test]
    fn a_later_answer_on_another_question_can_have_the_same_words() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = docks(&dir);
        let path = dir.path().join("Docks.md");
        let open = "- [ ] Who?\n* [ ] Who?\n- [ ] Why?\n";
        std::fs::write(&path, note(open)).unwrap();
        let read = || std::fs::read_to_string(&path).unwrap();
        let mut page = WorldPage::default();
        let first = mark(&mut page, &campaign, false, 1);
        mark(&mut page, &campaign, true, 0);
        let answer = |page: &mut WorldPage| {
            let index = refresh_questions(page, &campaign);
            let id = draft(page, &index, 0, EARLIER);
            assert!(page.save_answer(id));
            page.acts.next(false).unwrap().id
        };
        let between = answer(&mut page);
        let required = answer(&mut page);
        let label = "Undo answer “Who?” with “The ferryman” in Docks (2nd time)";
        let exact = format!("{label} first. Nothing was written.");
        let short = "Undo the later answer “The ferryman” first. Nothing was written.";
        let press =
            |page: &mut WorldPage| design::acts::undo(page, |p| &mut p.acts, first).unwrap();
        assert_eq!(press(&mut page), exact);
        // The dash is between the first tick of the star and its answer.
        // Undo of the dash leaves just one later answer to name.
        step(&mut page, between);
        refresh_questions(&mut page, &campaign);
        assert_eq!(action(&page, first).refused.as_deref(), Some(short));
        assert_eq!(press(&mut page), short);
        assert_eq!(
            read(),
            note("- [ ] Who?\n* [x] Who? The ferryman\n- [ ] Why?\n")
        );
        assert_eq!(page.acts.next(true).unwrap().id, between);
        step(&mut page, between);
        refresh_questions(&mut page, &campaign);
        assert_eq!(action(&page, first).refused.as_ref(), Some(&exact));
        let other = answer(&mut page);
        let all = "- [x] Who? The ferryman\n* [x] Who? The ferryman\n- [x] Why? The ferryman\n";
        // Undo of the third answer still leaves two matches.
        refresh_questions(&mut page, &campaign);
        assert_eq!(action(&page, first).refused.as_ref(), Some(&exact));
        step(&mut page, other);
        refresh_questions(&mut page, &campaign);
        assert_eq!(action(&page, first).refused.as_ref(), Some(&exact));
        assert_eq!(page.acts.next(true).unwrap().id, other);
        step(&mut page, other);
        refresh_questions(&mut page, &campaign);
        assert_eq!(action(&page, first).refused.as_ref(), Some(&exact));
        assert_eq!(action(&page, required).undo.as_deref(), Some(label));
        assert_eq!(press(&mut page), exact);
        assert_eq!(read(), note(all));
        step(&mut page, required);
        let remaining = all.replace("* [x] Who? The ferryman", "* [ ] Who?");
        assert_eq!(read(), note(&remaining));
        let index = refresh_questions(&mut page, &campaign);
        let row = index.world_checks.questions.iter().next().unwrap();
        assert_eq!(page.answer_for(&index, row).unwrap().tick.answer, EARLIER);
        assert_eq!(page.acts.next(true).unwrap().id, required);
        step(&mut page, required);
        refresh_questions(&mut page, &campaign);
        assert_eq!(press(&mut page), exact);
        assert_eq!(read(), note(all));

        // A missing note takes priority while the earlier action waits.
        std::fs::remove_file(&path).unwrap();
        refresh_questions(&mut page, &campaign);
        let missing =
            "Check the file for Docks. Splat needs one readable copy. Nothing was written.";
        assert_eq!(action(&page, first).refused.as_deref(), Some(missing));
        assert_eq!(press(&mut page), missing);
        std::fs::write(&path, note(all)).unwrap();
        refresh_questions(&mut page, &campaign);
        assert_eq!(action(&page, first).refused.as_ref(), Some(&exact));

        // The DM can dismiss a failed Undo before the next read of the note.
        let edited = note(&all.replace("* [x] Who? The ferryman", "* [x] Who? Ira"));
        std::fs::write(&path, &edited).unwrap();
        let why = design::acts::undo(&mut page, |p| &mut p.acts, required).unwrap();
        assert_eq!(why, "This question changed in Docks. Nothing was written.");
        page.acts.dismiss(required);
        assert_eq!(
            press(&mut page),
            "The required Undo is no longer available. Nothing was written."
        );
        assert_eq!(read(), edited);

        // If the dash was answered before the star reopened, only one
        // answer came after the reopening. The two refusals differ.
        std::fs::write(&path, note(open)).unwrap();
        let mut page = WorldPage::default();
        let tick = mark(&mut page, &campaign, false, 1);
        answer(&mut page);
        let reopen = mark(&mut page, &campaign, true, 1);
        answer(&mut page);
        for (id, expected) in [(tick, exact.as_str()), (reopen, short)] {
            let why = design::acts::undo(&mut page, |p| &mut p.acts, id);
            assert_eq!(why.as_deref(), Some(expected));
        }
        refresh_questions(&mut page, &campaign);
        assert_eq!(action(&page, tick).refused.as_ref(), Some(&exact));
        assert_eq!(action(&page, reopen).refused.as_deref(), Some(short));
    }

    #[test]
    fn the_order_of_undos_names_the_full_heading_of_the_question() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = docks(&dir);
        let path = dir.path().join("Docks.md");
        let body = "## East\n### Questions\n- [ ] Who?\n\n## West\n### Questions\n- [ ] Who?\n";
        std::fs::write(&path, note(body)).unwrap();
        let mut page = WorldPage::default();
        let [first, reopen, latest, other] =
            [false, true, false, false].map(|resolved| mark(&mut page, &campaign, resolved, 0));
        refresh_questions(&mut page, &campaign);
        let why = design::acts::undo(&mut page, |p| &mut p.acts, first).unwrap();
        assert_eq!(
            why,
            "Undo the latest tick of “Who?” under “East / Questions” first. Nothing was written."
        );
        for id in [latest, reopen, first, other] {
            step(&mut page, id);
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), note(body));

        // The first answer changes the words on the line before the second is saved.
        for heading in ["East", "West"] {
            let index = refresh_questions(&mut page, &campaign);
            let old = discard(&mut page, &index, 0, "Ira");
            let label = format!("Undo discard of Who? under “{heading} / Questions” · Ira");
            assert_eq!(
                page.acts.newest_first().next().unwrap().undo.as_ref(),
                Some(&label)
            );
            step(&mut page, old);
            assert!(page.save_answer(page.answers[0].id));
            let label =
                format!("Undo answer “Who?” with “Ira” under “{heading} / Questions” in Docks");
            assert_eq!(
                page.acts.newest_first().next().unwrap().undo.as_ref(),
                Some(&label)
            );
        }
    }

    #[test]
    fn reopening_a_twin_does_not_replace_the_last_answer() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = docks(&dir);
        let path = dir.path().join("Docks.md");
        let mut page = WorldPage::default();
        let index = refresh_questions(&mut page, &campaign);
        let first = index.world_checks.questions.iter().next().unwrap();
        assert!(page.decide(page.question(&index, first).unwrap()));
        let index = refresh_questions(&mut page, &campaign);
        let b = draft(&mut page, &index, 0, "The ferryman");
        assert!(page.save_answer(b));
        let saved = page.acts.next(false).unwrap().id;
        let index = refresh_questions(&mut page, &campaign);
        let first = index.world_checks.resolved.iter().next().unwrap();
        assert!(page.decide(page.question(&index, first).unwrap()));
        let reopened = page.acts.next(false).unwrap().id;

        // Each answer starts on a sole open question, but on different lines.
        let index = refresh_questions(&mut page, &campaign);
        let a = draft(&mut page, &index, 0, "The captain");
        assert!(page.save_answer(a));
        let newer = page.acts.next(false).unwrap().id;
        refresh_questions(&mut page, &campaign);
        assert!(
            page.acts.newest_first().any(|act| act.id == saved),
            "the earlier answer lost its named Undo when the other question reopened"
        );
        let undo = |page: &mut WorldPage, id| design::acts::undo(page, |p| &mut p.acts, id);
        let why = undo(&mut page, saved).expect("the first question changed more recently");
        assert!(why.contains("The captain"), "{why}");
        assert_eq!(undo(&mut page, newer), None);
        let index = refresh_questions(&mut page, &campaign);
        let first = index.world_checks.questions.iter().next().unwrap();
        let a = page.answer_for(&index, first).unwrap().id;
        page.discard_answer(a);
        assert_eq!(undo(&mut page, reopened), None);
        assert_eq!(undo(&mut page, saved), None);
        let index = refresh_questions(&mut page, &campaign);
        let second = index.world_checks.questions.iter().next().unwrap();
        assert_eq!(
            page.answer_for(&index, second).unwrap().tick.answer,
            "The ferryman"
        );
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            note("## The docks\n- [x] Who sent Ira?\n- [ ] Who sent Ira?\n")
        );
    }

    #[test]
    fn identical_questions_keep_both_named_undos_after_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = docks(&dir);
        let path = dir.path().join("Docks.md");
        let read = || std::fs::read_to_string(&path).unwrap();
        let mut page = WorldPage::default();
        let index = refresh_questions(&mut page, &campaign);
        let a = draft(&mut page, &index, 0, "  The captain  ");
        assert!(page.save_answer(a), "{:?}", page.acts.refusal());
        let first = page.acts.next(false).unwrap().id;
        let one = "## The docks\n- [x] Who sent Ira? The captain\n- [ ] Who sent Ira?\n";
        assert_eq!(read(), note(one));
        let index = refresh_questions(&mut page, &campaign);
        let b = draft(&mut page, &index, 0, "The ferryman");
        assert!(page.save_answer(b));
        let second = page.acts.next(false).unwrap().id;
        let both = one.replace("[ ] Who sent Ira?", "[x] Who sent Ira? The ferryman");
        assert_eq!(read(), note(&both));
        refresh_questions(&mut page, &campaign);
        let labels: Vec<_> = page
            .acts
            .newest_first()
            .filter_map(|act| act.undo.as_deref())
            .collect();
        assert_eq!(
            labels.len(),
            2,
            "Recent actions needs both answers: {labels:?}"
        );
        assert!(labels[0].contains("The ferryman") && labels[1].contains("The captain"));
        let step = |page: &mut WorldPage, id| design::acts::undo(page, |page| &mut page.acts, id);
        let why = step(&mut page, first).expect("the later answer must be undone first");
        assert!(
            why.contains("The ferryman") && why.contains("first"),
            "{why}"
        );
        assert_eq!(read(), note(&both));
        assert_eq!(step(&mut page, second), None);
        assert_eq!(read(), note(one));
        refresh_questions(&mut page, &campaign);
        assert_eq!(page.acts.next(false).unwrap().id, first);
        assert_eq!(step(&mut page, first), None);
        assert_eq!(read(), note(OPEN));
        let index = refresh_questions(&mut page, &campaign);
        let answers = index
            .world_checks
            .questions
            .iter()
            .map(|found| page.answer_for(&index, found).unwrap().tick.answer.as_str());
        assert_eq!(
            answers.collect::<Vec<_>>(),
            ["  The captain  ", "The ferryman"]
        );
        for (id, expected) in [(first, one), (second, both.as_str())] {
            assert_eq!(page.acts.next(true).unwrap().id, id);
            assert_eq!(step(&mut page, id), None);
            refresh_questions(&mut page, &campaign);
            assert_eq!(read(), note(expected));
        }
        assert!(!page.has_answers());

        // The answer alone does not identify the later action when both are the same.
        assert_eq!(step(&mut page, second), None);
        let index = refresh_questions(&mut page, &campaign);
        let last = index.world_checks.questions.iter().next().unwrap();
        let draft = page.answer_for(&index, last).unwrap().id;
        page.edit_answer(draft, "The captain");
        assert!(page.save_answer(draft));
        let same = note(&both.replace("The ferryman", "The captain"));
        assert_eq!(read(), same);
        refresh_questions(&mut page, &campaign);
        let why = step(&mut page, first).expect("the later answer still comes first");
        assert!(why.contains("answer “The captain” (2 of 2) first"), "{why}");
        let labels = page.acts.newest_first().filter_map(|a| a.undo.as_deref());
        let labels: Vec<_> = labels.collect();
        assert_eq!(labels.len(), 2);
        assert!(labels[0].contains("“The captain” (2 of 2)"), "{labels:?}");
        assert!(labels[1].contains("“The captain” (1 of 2)"), "{labels:?}");
        assert_eq!(read(), same);
    }

    #[test]
    fn identical_questions_keep_the_other_draft_after_saving_either_one() {
        for (at, one) in [
            (
                0,
                "## The docks\n- [x] Who sent Ira? The captain\n- [ ] Who sent Ira?\n",
            ),
            (
                1,
                "## The docks\n- [ ] Who sent Ira?\n- [x] Who sent Ira? The ferryman\n",
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let campaign = docks(&dir);
            let path = dir.path().join("Docks.md");
            let read = || std::fs::read_to_string(&path).unwrap();
            let mut page = WorldPage::default();
            let index = refresh_questions(&mut page, &campaign);
            let words = ["The captain", "The ferryman"];
            let ids = [0, 1].map(|n| draft(&mut page, &index, n, words[n]));
            let outside = note(&format!("{OPEN}- [ ] Who sent Ira?\n"));
            std::fs::write(&path, &outside).unwrap();
            assert!(!page.save_answer(ids[at]));
            assert_eq!(read(), outside);
            std::fs::write(&path, note(OPEN)).unwrap();
            assert!(page.save_answer(ids[at]), "{:?}", page.acts.refusal());
            assert_eq!(read(), note(one));
            let index = refresh_questions(&mut page, &campaign);
            let remaining = index.world_checks.questions.iter().next().unwrap();
            let draft = page
                .answer_for(&index, remaining)
                .expect("the same draft stays under its question");
            assert_eq!(draft.id, ids[1 - at]);
            let mut page = restart(page, &campaign);
            let index = refresh_questions(&mut page, &campaign);
            let remaining = index.world_checks.questions.iter().next().unwrap();
            let draft = page.answer_for(&index, remaining).unwrap();
            assert_eq!(draft.tick.answer, words[1 - at]);
            assert_eq!(read(), note(one), "recovery submits nothing");
            assert!(page.save_answer(draft.id));
            assert_eq!(
                read(),
                note(
                    "## The docks\n- [x] Who sent Ira? The captain\n- [x] Who sent Ira? The ferryman\n"
                )
            );
        }
    }

    #[test]
    fn undo_of_a_discard_follows_the_other_question_through_save_and_undo() {
        // The first tick leaves the second question on its own. Its own
        // tick and both Undos must bring it back to the second line.
        undo_ticks_before_discard(1, &[0, 0]);
        for save_first in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let campaign = docks(&dir);
            let path = dir.path().join("Docks.md");
            let mut page = WorldPage::default();
            let index = refresh_questions(&mut page, &campaign);
            let a = draft(&mut page, &index, 0, "The captain");
            let b = draft(&mut page, &index, 1, "  The ferryman  ");
            let step = |page: &mut WorldPage, id| design::acts::undo(page, |p| &mut p.acts, id);
            let saved = save_first.then(|| {
                assert!(page.save_answer(a));
                refresh_questions(&mut page, &campaign);
                page.acts.next(false).unwrap().id
            });
            page.discard_answer(b);
            let discarded = page.acts.next(false).unwrap().id;
            if let Some(saved) = saved {
                assert_eq!(step(&mut page, saved), None);
            } else {
                assert!(page.save_answer(a));
            }
            let text = std::fs::read_to_string(&path).unwrap() + "\nThe tide turned.\n";
            std::fs::write(&path, &text).unwrap();
            refresh_questions(&mut page, &campaign);
            assert_eq!(step(&mut page, discarded), None);
            let mut page = restart(page, &campaign);
            let index = refresh_questions(&mut page, &campaign);
            assert!(
                page.lost_answers(&index).is_empty(),
                "Undo left the draft without its question"
            );
            let mut open = index.world_checks.questions.iter();
            if save_first {
                let first = page.answer_for(&index, open.next().unwrap()).unwrap();
                assert_eq!(first.tick.answer, "The captain");
            }
            let row = open.next().unwrap();
            let draft = page.answer_for(&index, row).expect("the second question");
            assert_eq!(draft.tick.answer, "  The ferryman  ");
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                text,
                "recovery submits nothing"
            );
            assert!(page.save_answer(draft.id));
            let mut expected =
                note("## The docks\n- [ ] Who sent Ira?\n- [x] Who sent Ira? The ferryman\n");
            if !save_first {
                expected = expected.replace("[ ] Who sent Ira?", "[x] Who sent Ira? The captain");
            }
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                expected + "\nThe tide turned.\n"
            );
        }
    }

    const EARLIER: &str = "  The ferryman  ";
    const ONE: &str = "## The docks\n- [ ] Who sent Ira?\n";

    fn undo_ticks_before_discard(owner: usize, order: &[usize]) {
        let dir = tempfile::tempdir().unwrap();
        let campaign = docks(&dir);
        let path = dir.path().join("Docks.md");
        let read = || std::fs::read_to_string(&path).unwrap();
        let original = note(&format!(
            "## The docks\n{}",
            "- [ ] Who sent Ira?\n".repeat(order.len())
        ));
        let mut text = original.clone();
        std::fs::write(&path, &text).unwrap();
        let mut page = WorldPage::default();
        let index = refresh_questions(&mut page, &campaign);
        let old = discard(&mut page, &index, owner, EARLIER);
        let mut steps = Vec::new();
        for &at in order {
            let index = refresh_questions(&mut page, &campaign);
            let row = index.world_checks.questions.iter().nth(at).unwrap();
            assert!(page.decide(page.question(&index, row).unwrap()));
            steps.push((page.acts.next(false).unwrap().id, text.clone()));
            let pos = text.match_indices("[ ]").nth(at).unwrap().0;
            text.replace_range(pos..pos + 3, "[x]");
            assert_eq!(read(), text);
        }
        for (id, before) in steps.into_iter().rev().chain([(old, original.clone())]) {
            refresh_questions(&mut page, &campaign);
            assert_eq!(page.acts.next(false).unwrap().id, id);
            step(&mut page, id);
            assert_eq!(read(), before);
        }
        let mut page = restart(page, &campaign);
        let index = refresh_questions(&mut page, &campaign);
        let row = index.world_checks.questions.iter().nth(owner).unwrap();
        assert_eq!(page.answers.len(), 1);
        assert_eq!(page.answer_for(&index, row).unwrap().tick.answer, EARLIER);
        assert_eq!(read(), original);
    }

    #[test]
    fn undo_of_its_own_tick_restores_the_discarded_answer() {
        undo_ticks_before_discard(0, &[0]);
        // While the middle question is ticked, both siblings change.
        undo_ticks_before_discard(1, &[1, 1, 0]);
    }

    #[test]
    fn undo_of_a_new_answer_gives_the_question_back_to_the_earlier_discard() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = docks(&dir);
        let path = dir.path().join("Docks.md");
        let read = || std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, note(ONE)).unwrap();
        let mut page = WorldPage::default();
        let index = refresh_questions(&mut page, &campaign);
        let old = discard(&mut page, &index, 0, EARLIER);
        let newer = draft(&mut page, &index, 0, "  The captain  ");
        assert!(page.save_answer(newer));
        let saved = page.acts.next(false).unwrap().id;
        assert_eq!(
            read(),
            note("## The docks\n- [x] Who sent Ira? The captain\n")
        );
        refresh_questions(&mut page, &campaign);
        step(&mut page, saved);
        let index = refresh_questions(&mut page, &campaign);
        let row = index.world_checks.questions.iter().next().unwrap();
        let why = design::acts::undo(&mut page, |p| &mut p.acts, old).unwrap();
        assert!(why.contains("another answer"), "{why}");
        let returned = page.answer_for(&index, row).unwrap();
        assert_eq!(returned.tick.answer, "  The captain  ");
        page.discard_answer(returned.id);
        step(&mut page, old);
        let mut page = restart(page, &campaign);
        let index = refresh_questions(&mut page, &campaign);
        let row = index.world_checks.questions.iter().next().unwrap();
        assert_eq!(page.answer_for(&index, row).unwrap().tick.answer, EARLIER);
        assert_eq!(read(), note(ONE));
    }

    #[test]
    fn a_discard_can_be_recovered_while_the_question_is_ticked_or_answered() {
        for answer in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let campaign = docks(&dir);
            let path = dir.path().join("Docks.md");
            let read = || std::fs::read_to_string(&path).unwrap();
            std::fs::write(&path, ONE).unwrap();
            let mut page = WorldPage::default();
            let index = refresh_questions(&mut page, &campaign);
            let old = discard(&mut page, &index, 0, EARLIER);
            let row = index.world_checks.questions.iter().next().unwrap();
            let saved = if answer {
                let id = draft(&mut page, &index, 0, "The captain");
                assert!(page.save_answer(id));
                let saved = page.acts.next(false).unwrap().id;
                step(&mut page, saved);
                assert_eq!(read(), ONE);
                assert_eq!(page.acts.next(true).unwrap().id, saved);
                step(&mut page, saved);
                "## The docks\n- [x] Who sent Ira? The captain\n"
            } else {
                assert!(page.decide(page.question(&index, row).unwrap()));
                "## The docks\n- [x] Who sent Ira?\n"
            };
            let changed = page.acts.next(false).unwrap().id;
            // Even before refresh, the editor for the old line must not claim it.
            step(&mut page, old);
            assert!(page.answer_for(&index, row).is_none());
            let index = refresh_questions(&mut page, &campaign);
            let lost = page.lost_answers(&index);
            assert_eq!(lost.len(), 1);
            assert_eq!(lost[0].0.tick.answer, EARLIER);
            assert!(lost[0].1.is_empty());
            assert!(!page.save_answer(lost[0].0.id));
            let why = page.acts.refusal().unwrap();
            assert!(why.contains("Add or reopen a question in Docks"), "{why}");
            assert!(!why.contains("Move"), "{why}");
            assert_eq!(read(), saved);
            step(&mut page, changed);
            let mut page = restart(page, &campaign);
            let index = refresh_questions(&mut page, &campaign);
            let lost = page.lost_answers(&index);
            assert_eq!(lost.len(), 1);
            assert_eq!(lost[0].0.tick.answer, EARLIER);
            let row = index.world_checks.questions.iter().next().unwrap();
            if answer {
                assert!(lost[0].1.is_empty());
                assert_eq!(
                    page.answer_for(&index, row).unwrap().tick.answer,
                    "The captain"
                );
            } else {
                let (id, to) = (lost[0].0.id, lost[0].1[0].clone());
                assert!(!page.save_answer(id));
                assert!(page.acts.refusal().unwrap().contains("Move this answer"));
                page.move_answer(id, &to);
                assert_eq!(page.answer_for(&index, row).unwrap().tick.answer, EARLIER);
            }
            assert_eq!(read(), ONE);
        }
    }

    #[test]
    fn ambiguous_discards_survive_together_beside_an_occupied_question() {
        use world::texts::Place::World;

        let dir = tempfile::tempdir().unwrap();
        let campaign = docks(&dir);
        let path = dir.path().join("Docks.md");
        std::fs::write(&path, note(ONE)).unwrap();
        let mut page = WorldPage::default();
        let index = refresh_questions(&mut page, &campaign);
        let old = discard(&mut page, &index, 0, EARLIER);
        let next = discard(&mut page, &index, 0, "The pilot");
        // Sync inserted a twin. A tick brings the old count back by chance.
        std::fs::write(&path, note(OPEN)).unwrap();
        let index = refresh_questions(&mut page, &campaign);
        let row = index.world_checks.questions.iter().next().unwrap();
        assert!(page.decide(page.question(&index, row).unwrap()));
        let index = refresh_questions(&mut page, &campaign);
        let row = index.world_checks.questions.iter().next().unwrap();
        let to = page.question(&index, row).unwrap();
        draft(&mut page, &index, 0, "The captain");
        // The same note also has unsaved text and a different version on disk.
        let texts = page.reader.texts();
        let item = &index.items[row.page];
        texts.view(&campaign, item, World).unwrap();
        texts.edited(campaign.id, to.note, World, "My notes.");
        let outside = note(&OPEN.replacen("[ ]", "[x]", 1)) + "\nFrom sync.\n";
        std::fs::write(&path, &outside).unwrap();
        texts.save_pending();
        assert!(texts.comparison(campaign.id, to.note).is_some());
        step(&mut page, old);
        step(&mut page, next);
        let mut page = restart(page, &campaign);
        let index = refresh_questions(&mut page, &campaign);
        let lost = page.lost_answers(&index);
        let words = lost.iter().map(|(draft, ..)| draft.tick.answer.as_str());
        assert_eq!(words.collect::<Vec<_>>(), [EARLIER, "The pilot"]);
        page.move_answer(lost[0].0.id, &to);
        let row = index.world_checks.questions.iter().next().unwrap();
        assert_eq!(
            page.answer_for(&index, row).unwrap().tick.answer,
            "The captain"
        );
        assert_eq!(page.lost_answers(&index).len(), 2);
        let texts = page.reader.texts();
        assert!(texts.comparison(campaign.id, to.note).is_some());
        assert_eq!(
            texts.words(campaign.id, to.note).as_deref(),
            Some("My notes.")
        );
        // Two independent answers can have the same words and no question.
        let other = page.lost_answers(&index)[1].0.id;
        page.edit_answer(other, EARLIER);
        let mut page = restart(page, &campaign);
        let index = refresh_questions(&mut page, &campaign);
        let lost = page.lost_answers(&index);
        assert_eq!(lost.len(), 2);
        assert_eq!(lost[0].0.tick.answer, EARLIER);
        assert_eq!(lost[1].0.tick.answer, EARLIER);
        assert_ne!(lost[0].0.id, lost[1].0.id);
        let ids = |page: &WorldPage| page.answers.iter().map(|a| a.id).collect::<Vec<_>>();
        let before = ids(&page);
        // A folder move offers the file again to the same live page.
        let mut drafts = Drafts::new(Some(campaign.id));
        page.recover(&mut drafts, &campaign);
        drafts.restart();
        page.recover(&mut drafts, &campaign);
        assert_eq!(ids(&page), before, "each live answer must be kept once");
        let mut page = restart(page, &campaign);
        let index = refresh_questions(&mut page, &campaign);
        assert_eq!(page.lost_answers(&index).len(), 2);
        let row = index.world_checks.questions.iter().next().unwrap();
        assert_eq!(
            page.answer_for(&index, row).unwrap().tick.answer,
            "The captain"
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), outside);
    }

    #[test]
    fn a_discarded_answer_cannot_replace_a_newer_one() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = docks(&dir);
        let mut page = WorldPage::default();
        let index = refresh_questions(&mut page, &campaign);
        let old = draft(&mut page, &index, 1, "The captain");
        page.discard_answer(old);
        let discarded = page.acts.next(false).unwrap().id;
        let newer = draft(&mut page, &index, 1, "The ferryman");
        let undo = |page: &mut WorldPage| design::acts::undo(page, |p| &mut p.acts, discarded);
        let why = undo(&mut page).expect("the newer draft must keep its question");
        assert!(why.contains("another answer"), "{why}");
        let second = index.world_checks.questions.iter().nth(1).unwrap();
        let kept = page.answer_for(&index, second).unwrap();
        assert_eq!(
            (kept.id, kept.tick.answer.as_str()),
            (newer, "The ferryman")
        );

        page.discard_answer(newer);
        let later = page.acts.next(false).unwrap().id;
        let labels: Vec<_> = page
            .acts
            .newest_first()
            .filter_map(|a| a.undo.as_deref())
            .collect();
        assert_eq!(labels.len(), 2);
        assert!(
            labels[0].contains("The ferryman") && labels[1].contains("The captain"),
            "{labels:?}"
        );
        assert_eq!(undo(&mut page), None);
        assert_eq!(
            page.answer_for(&index, second).unwrap().tick.answer,
            "The captain"
        );
        let path = dir.path().join("Docks.md");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), note(OPEN));

        // After the first save, the second question still has the captain.
        // Sync adds a third question at the ferryman's old place before refresh.
        let first = draft(&mut page, &index, 0, "A sailor");
        assert!(page.save_answer(first));
        let before = std::fs::read_to_string(&path).unwrap();
        let outside = before.clone() + "- [ ] Who sent Ira?\n";
        std::fs::write(&path, &outside).unwrap();
        let why = design::acts::undo(&mut page, |p| &mut p.acts, later)
            .expect("a new question must not take the discarded answer");
        assert!(why.contains("changed"), "{why}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
        // Once the conflict is resolved the same named Undo can be retried.
        std::fs::write(&path, &before).unwrap();
        let index = refresh_questions(&mut page, &campaign);
        step(&mut page, later);
        let lost = page.lost_answers(&index);
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].0.tick.answer, "The ferryman");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
    }

    #[test]
    fn identical_questions_cannot_take_the_place_of_an_unfinished_answer() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = docks(&dir);
        let path = dir.path().join("Docks.md");
        let mut page = WorldPage::default();
        std::fs::write(&path, note("## The docks\n- [ ] Who sent Ira?\n")).unwrap();
        let index = refresh_questions(&mut page, &campaign);
        let old = draft(&mut page, &index, 0, "The old answer");

        // An outside edit detached this answer. Saving either new answer
        // would give the other draft the very same name as the old one.
        std::fs::write(&path, note(OPEN)).unwrap();
        let index = refresh_questions(&mut page, &campaign);
        let first = draft(&mut page, &index, 0, "The captain");
        draft(&mut page, &index, 1, "The ferryman");
        assert!(
            !page.save_answer(first),
            "two drafts would claim the same task"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), note(OPEN));
        assert_eq!(page.lost_answers(&index)[0].0.id, old);
        let page = restart(page, &campaign);
        let words = page.answers.iter().map(|draft| draft.tick.answer.as_str());
        assert_eq!(
            words.collect::<Vec<_>>(),
            ["The old answer", "The captain", "The ferryman"]
        );

        // Undo of a discard can also bring back an answer at the old
        // count. Undoing the save must not give both drafts the same place.
        let mut page = WorldPage::default();
        let index = refresh_questions(&mut page, &campaign);
        let first = draft(&mut page, &index, 0, "The captain");
        let second = draft(&mut page, &index, 1, "The ferryman");
        page.discard_answer(second);
        let discarded = page.acts.next(false).unwrap().id;
        assert!(page.save_answer(first));
        let saved = page.acts.next(false).unwrap().id;
        let index = refresh_questions(&mut page, &campaign);
        draft(&mut page, &index, 0, "A pirate");
        let undo = |page: &mut WorldPage, id| design::acts::undo(page, |p| &mut p.acts, id);
        assert_eq!(undo(&mut page, discarded), None);
        let why = undo(&mut page, saved).expect("two drafts would claim the same task on Undo");
        assert!(
            why.contains("An unfinished answer in Docks could go to the wrong question"),
            "{why}"
        );
        let one = note("## The docks\n- [x] Who sent Ira? The captain\n- [ ] Who sent Ira?\n");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), one);
        let mut page = restart(page, &campaign);
        let index = refresh_questions(&mut page, &campaign);
        let remaining = index.world_checks.questions.iter().next().unwrap();
        let answer = page.answer_for(&index, remaining).unwrap();
        assert_eq!(answer.tick.answer, "A pirate");
        let lost = page.lost_answers(&index);
        assert_eq!(lost.len(), 1);
        assert_eq!(lost[0].0.tick.answer, "The ferryman");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), one);
    }

    #[test]
    fn an_answer_waits_for_its_own_readable_note() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = docks(&dir);
        let path = dir.path().join("Docks.md");
        std::fs::write(&path, ONE).unwrap();
        let mut page = WorldPage::default();
        let index = refresh_questions(&mut page, &campaign);
        let id = draft(&mut page, &index, 0, EARLIER);
        let other = dir.path().join("Copy.md");
        std::fs::write(&other, note(ONE)).unwrap();
        let broken = format!("---\ntags: [harbour\n---\n{ONE}");
        for (outside, questions) in [
            (None, 1),
            (Some(vec![0xff]), 1),
            (Some(broken.into_bytes()), 2),
            // A duplicate at this path takes the old ID of the plain note.
            (Some(note(ONE).into_bytes()), 0),
        ] {
            match &outside {
                None => std::fs::remove_file(&path).unwrap(),
                Some(bytes) => std::fs::write(&path, bytes).unwrap(),
            }
            let index = refresh_questions(&mut page, &campaign);
            let lost = page.lost_answers(&index);
            assert_eq!(lost.len(), 1);
            assert_eq!(lost[0].0.id, id);
            assert_eq!(lost[0].0.tick.answer, EARLIER);
            assert!(lost[0].1.is_empty());
            let rows = &index.world_checks.questions;
            assert_eq!(rows.len(), questions);
            for row in rows.iter() {
                assert!(page.answer_for(&index, row).is_none());
            }
            assert!(!page.save_answer(id));
            let why = page.acts.refusal().unwrap();
            assert!(why.contains("Check the file for Docks."), "{why}");
            assert_eq!(std::fs::read(&path).ok(), outside);
            assert_eq!(std::fs::read_to_string(&other).unwrap(), note(ONE));
        }
        std::fs::write(&path, ONE).unwrap();
        let index = refresh_questions(&mut page, &campaign);
        let at = index.position(world::note_id("Docks.md")).unwrap();
        let row = &index.world_checks.questions.on(at)[0];
        assert!(page.lost_answers(&index).is_empty());
        let draft = page.answer_for(&index, row).unwrap();
        assert_eq!(draft.id, id);
        assert_eq!(draft.tick.answer, EARLIER);
    }

    #[test]
    fn plain_world_tasks_keep_their_properties_and_refuse_changed_files() {
        let body = "## The docks\n- [ ] Who sent Ira?\n";
        let properties = format!("---\ntags: [harbour]\nowner: 'Ira' # keep\n---\n\n{body}");
        let empty = format!("---\n\n---\n{body}");
        for open in [body.to_owned(), empty, properties, note(body)] {
            let dir = tempfile::tempdir().unwrap();
            let campaign = Campaign::local(Uuid::from_u128(7), "Sample", dir.path());
            let path = dir.path().join("Docks.md");
            let read = || std::fs::read_to_string(&path).unwrap();
            std::fs::write(&path, &open).unwrap();
            let mut page = WorldPage::default();
            let index = refresh_questions(&mut page, &campaign);
            let id = draft(&mut page, &index, 0, "The captain");
            let owner = page.answers[0].tick.note;
            for changed in [
                open.replace("Ira", "Rook"),
                format!("---\ntags: [harbour\n---\n{body}"),
                format!("---\nsplat_name: Another note\n---\n{body}"),
                note(body).replace("splat_name: Docks\n", ""),
                note(body).replace(
                    &Uuid::from_u128(5).to_string(),
                    &Uuid::from_u128(6).to_string(),
                ),
            ] {
                std::fs::write(&path, &changed).unwrap();
                assert!(!page.save_answer(id), "{changed}");
                assert_eq!(read(), changed);
            }
            std::fs::write(&path, open.replace('\n', "\r\n")).unwrap();
            assert!(page.save_answer(id), "{:?}", page.acts.refusal());
            let answered = open.replace("[ ] Who sent Ira?", "[x] Who sent Ira? The captain");
            assert_eq!(read(), answered);
            let saved = page.acts.next(false).unwrap().id;
            let step =
                |page: &mut WorldPage, id| design::acts::undo(page, |page| &mut page.acts, id);
            refresh_questions(&mut page, &campaign);
            assert_eq!(step(&mut page, saved), None);
            assert_eq!(read(), open);
            assert_eq!(page.answers[0].tick.answer, "The captain");
            assert_eq!(step(&mut page, saved), None);
            assert_eq!(read(), answered);
            assert_eq!(step(&mut page, saved), None);
            let restored = page.answers[0].id;
            page.discard_answer(restored);
            let index = refresh_questions(&mut page, &campaign);
            let task = index.world_checks.questions.iter().next().unwrap();
            assert!(page.decide(page.question(&index, task).unwrap()));
            assert_eq!(read(), open.replace("[ ]", "[x]"));
            let index = refresh_questions(&mut page, &campaign);
            let task = index.world_checks.resolved.iter().next().unwrap();
            assert!(page.decide(page.question(&index, task).unwrap()));
            assert_eq!(read(), open);
            // The body write must not turn into an unchecked properties edit.
            let texts = page.reader.texts();
            let edited = texts.write(&campaign, "Docks.md", owner, |_| {
                Ok(format!("---\ntags: [other]\n---\n{body}"))
            });
            assert!(edited.is_err());
            assert_eq!(read(), open);

            let outside = format!("{open}A line from sync.\n");
            let raced = texts.write(&campaign, "Docks.md", owner, |_| {
                std::fs::write(&path, &outside).unwrap();
                Ok(answered)
            });
            assert!(raced.is_err());
            assert_eq!(read(), outside);
        }
    }

    #[test]
    fn an_answer_and_a_tick_belong_to_one_question() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::from_u128(7), "Sample", dir.path());
        let path = dir.path().join("Gate.md");
        let read = |body: &str| {
            let id = Uuid::from_u128(5);
            let note = format!(
                "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: Gate\nsplat_type: location\n---\n\n# Gate\n\n{body}"
            );
            std::fs::write(&path, note).unwrap();
            Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap())
        };
        let open = |page: &mut WorldPage, index: &Arc<ContentIndex>| {
            page.reader.follow_index(Some(&campaign), Some(index), true);
            page.refresh(index, &campaign);
        };
        let index = read("- [ ] Who?\n\n## East\n\n- [ ] Who?\n");
        let mut page = WorldPage::default();
        page.follow_campaign(campaign.id);
        open(&mut page, &index);
        for (found, words) in index.world_checks.questions.iter().zip(["Rook", "Ash"]) {
            let tick = page.question(&index, found).unwrap();
            let id = page.start_answer(tick).unwrap();
            page.edit_answer(id, words);
        }
        page.generate(&index);

        // Forms of an older Splat move aside, and what the DM writes now takes their place.
        let mut drafts = Drafts::new(Some(campaign.id));
        let older = Editor::default();
        for key in [Kind::WORLD_READER, Kind::WORLD_NPC] {
            let old =
                BTreeMap::from([("fields", vec![]), ("logs", vec![]), ("gone", vec!["Mine"])]);
            let claim = drafts.claim::<String>(&older, key).0;
            claim.update(&mut drafts, old);
        }
        drafts.restart();
        page.recover(&mut drafts, &campaign);
        assert_eq!(drafts.unread_forms().len(), 2);
        drafts.restart();
        let mut page = WorldPage::default();
        page.recover(&mut drafts, &campaign);
        open(&mut page, &index);
        assert!(page.held_npc().is_some());
        let questions = index.world_checks.questions.iter();
        let answers = questions.map(|found| &*page.answer_for(&index, found).unwrap().tick.answer);
        assert_eq!(answers.collect::<Vec<_>>(), ["Rook", "Ash"]);

        // The section of one question went, and an equal question took its line: its answer stays
        // and goes to no other question, also before the page reads the note again.
        let ash = page.answers[1].id;
        let west = "- [ ] Who?\n\n## West\n\n- [ ] Who?\n";
        read(west);
        page.save_answer(ash);
        assert!(std::fs::read_to_string(&path).unwrap().ends_with(west));
        assert!(page.acts.refusal().unwrap().contains("changed in Gate"));
        assert_eq!(page.answers.len(), 2);
        let index = read("- [ ] Who?\n- [ ] Why?\n");
        open(&mut page, &index);
        let lost = page.lost_answers(&index);
        let (id, to) = (lost[0].0.id, lost[0].1[0].clone());
        assert_eq!((lost.len(), &*to.question), (1, "Why?"));
        page.move_answer(id, &to);
        page.save_answer(id);
        let text = || std::fs::read_to_string(&path).unwrap();
        let answered = text();
        assert!(answered.ends_with("- [ ] Who?\n- [x] Why? Ash\n"));

        // An index without the note, and a note that cannot be read, end no Undo.
        page.refresh(&ContentIndex::load(&[], None).unwrap(), &campaign);
        let index = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
        std::fs::write(&path, [0xff]).unwrap();
        open(&mut page, &index);
        std::fs::write(&path, answered).unwrap();
        let act = page.acts.newest_first().find(|act| act.undo.is_some());
        let act = act.unwrap().id;
        design::acts::undo(&mut page, |page| &mut page.acts, act);
        assert!(text().ends_with("- [ ] Who?\n- [ ] Why?\n"));
        let restored = page.matching(&to).expect("Undo restores the answer draft");
        assert_eq!(restored.tick.answer, "Ash");
        assert_eq!(page.answers[0].tick.answer, "Rook");
        assert_eq!(page.acts.next(true).unwrap().id, act);

        // A change on disk blocks Redo before it can take the DM's answer.
        let outside = text().replace("- [ ] Why?", "- [ ] Where?");
        std::fs::write(&path, &outside).unwrap();
        let step = |page: &mut WorldPage, id| design::acts::undo(page, |page| &mut page.acts, id);
        assert!(step(&mut page, act).unwrap().contains("changed in Gate"));
        assert_eq!(text(), outside);
        let draft = page.matching(&to).unwrap();
        assert_eq!(draft.tick.answer, "Ash");
        let id = draft.id;
        std::fs::write(&path, outside.replace("- [ ] Where?", "- [ ] Why?")).unwrap();
        assert!(page.save_answer(id));
        let act = page.acts.next(false).unwrap().id;
        let saved = text();
        // An identical question appeared while this one was answered. Do not guess
        // which of the two questions the draft would belong to after Undo.
        let extra = format!("{saved}- [ ] Why?\n");
        std::fs::write(&path, &extra).unwrap();
        assert!(step(&mut page, act).unwrap().contains("changed in Gate"));
        assert_eq!(text(), extra);
        assert!(page.matching(&to).is_none());
        std::fs::write(&path, saved).unwrap();
        assert_eq!(step(&mut page, act), None);
        let open = text();
        let id = page.matching(&to).unwrap().id;
        page.edit_answer(id, "Instead");
        assert!(step(&mut page, act).is_some(), "Redo needs the same draft");
        assert_eq!(text(), open);
        assert_eq!(page.matching(&to).unwrap().tick.answer, "Instead");
    }

    #[test]
    fn searching_one_place_reuses_its_links_for_both_lists_and_the_in_filter() {
        use splat::content::work::{EntryWork, entry_work_done};
        let links = || entry_work_done()[EntryWork::Scope as usize];
        let work = [40, 400].map(|wards| {
            let dir = tempfile::tempdir().unwrap();
            let campaign = Campaign::local(Uuid::from_u128(7), "Coast", dir.path());
            let write = |i: usize, name: &str, parent: &str| {
                let id = Uuid::from_u128(i as u128 + 1);
                let mut file = format!(
                    "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: {name}\nsplat_type: location\n"
                );
                if !parent.is_empty() {
                    file += &format!("splat_in: '[[{parent}]]'\n");
                }
                file += &format!("---\n\n# {name}\n");
                std::fs::write(dir.path().join(format!("{name}.md")), file).unwrap();
            };
            let place = Uuid::from_u128(1);
            write(0, "Coast", "");
            for i in 0..wards {
                let prefix = if i % 2 == 0 { "Fir" } else { "Ferry" };
                let name = format!("{prefix} Ward {i}");
                write(i * 5 + 1, &name, "Coast");
                for j in 0..4 {
                    write(i * 5 + 2 + j, &format!("{prefix} Gate {i} {j}"), &name);
                }
            }
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let mut page = WorldPage::default();
            page.follow_campaign(campaign.id);
            page.show_only(place);
            let read = |page: &mut WorldPage, words: &str, count| {
                let before = links();
                words.clone_into(&mut page.at.search);
                let groups = page.groups(&index);
                assert_eq!(groups.len(), 1);
                let rows = &groups[&heading(PLACES)];
                assert_eq!(rows.len(), count);
                if !words.is_empty() {
                    let best = page.best().unwrap();
                    let first = rows.all_rows().position(|(at, _)| best.contains(at as u32));
                    assert!(first.is_some());
                    assert_eq!(rows.first_in(best), first);
                }
                for row in [0, count / 2, count - 1] {
                    let (at, depth) = rows.get(row).unwrap();
                    assert_eq!(depth, 0);
                    assert_eq!(rows.row_of(&index, at), Some(row));
                    assert!(index.items[at].entry.name.to_lowercase().starts_with(words));
                }
                assert!(Arc::ptr_eq(&groups, &page.groups(&index)));
                links() - before
            };
            let visits = [false, true].map(|nested| {
                page.show_list(Layout::Within(Scope { place, nested }));
                let n = if nested { wards * 5 } else { wards };
                assert_eq!(read(&mut page, "", n), n, "one cold read of the links");
                [read(&mut page, "f", n), read(&mut page, "fi", n / 2)]
            });
            let before = links();
            for (query, expected) in [("in:Coast f", wards * 5), ("in:Coast fi", wards * 5 / 2)] {
                let (found, _) = index.world_found(query, &Filter::default());
                assert_eq!(found.len(), expected as u64);
            }
            let clause = links() - before;
            page.show_list(Layout::Within(Scope { place, nested: false }));
            let direct = read(&mut page, "fi", wards / 2);
            // Do not keep the descendants of every place in a large tree.
            for i in 0..16 {
                let ward = Uuid::from_u128(2 + i * 5);
                assert_eq!(index.contents(ward, true).len(), 4);
            }
            let before = links();
            assert_eq!(index.contents(place, true).len() as usize, wards * 5);
            assert_eq!(links() - before, wards * 5, "an older place can be read again");
            (visits, clause, direct)
        });
        assert_eq!(
            work,
            [([[0; 2]; 2], 0, 0); 2],
            "another letter, the in filter and a return to the direct list use the same links"
        );
    }

    #[test]
    fn the_search_scope_follows_place_links_and_keeps_older_results() {
        use splat::content::work::{EntryWork, entry_work_done};
        let links = || entry_work_done()[EntryWork::Scope as usize];
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::from_u128(7), "Coast", dir.path());
        let write = |n, name: &str, parent: &str, text: &str| {
            let id = Uuid::from_u128(n);
            let mut file = format!(
                "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: {name}\nsplat_type: location\n"
            );
            if !parent.is_empty() {
                file += &format!("splat_in: '[[{parent}]]'\n");
            }
            file += &format!("---\n\n# {name}\n{text}\n");
            let path = format!("{name}.md");
            std::fs::write(dir.path().join(&path), file).unwrap();
            path
        };
        let quay = || write(3, "Old Quay", "Old Town", "A bell.");
        write(1, "Old Town", "Old Quay", "");
        write(2, "Old Park", "", "");
        quay();
        write(4, "Old Gate", "Old Quay", "");
        write(5, "Old Fort", "Old Fort", "");
        let base = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let read = |index: &ContentIndex, n, nested, words| {
            let place = Uuid::from_u128(n);
            let (groups, _, _) = groups_of(
                Layout::Within(Scope { place, nested }),
                index,
                words,
                &Filter::default(),
            );
            groups
                .values()
                .flat_map(WorldRows::all_rows)
                .map(|(at, _)| index.items[at].entry.name.clone())
                .collect::<Vec<_>>()
        };
        let town = |index: &ContentIndex| read(index, 1, true, "old");
        assert_eq!(read(&base, 1, false, ""), ["Old Quay"]);
        assert_eq!(town(&base), ["Old Gate", "Old Quay"]);
        assert_eq!(read(&base, 3, true, ""), ["Old Gate", "Old Town"]);
        assert!(read(&base, 5, true, "").is_empty());
        assert!(read(&base, 6, false, "old").is_empty());
        let follow = |index: &ContentIndex, path: String| index.followed(&[path].into()).unwrap();
        let changed = follow(&base, write(4, "Old Gate", "Old Quay", "A lantern."));
        let before = links();
        assert_eq!(read(&changed, 1, true, "lantern"), ["Old Gate"]);
        let unchanged = links() - before;
        let moved = follow(&changed, write(3, "Old Quay", "Old Park", "A bell."));
        assert!(town(&moved).is_empty());
        let before = links();
        assert_eq!(
            read(&moved, 2, true, "old"),
            ["Old Gate", "Old Quay", "Old Town"]
        );
        assert_eq!(links() - before, 3);
        let restored = follow(&moved, quay());
        assert_eq!(town(&restored), ["Old Gate", "Old Quay"]);
        assert_eq!(read(&restored, 1, true, "lantern"), ["Old Gate"]);
        assert!(read(&restored, 2, true, "old").is_empty());
        assert!(read(&base, 1, true, "lantern").is_empty());
        assert!(town(&moved).is_empty());
        let fresh = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert_eq!(town(&restored), town(&fresh));
        assert_eq!(unchanged, 0, "a change to the text kept the same links");
    }

    #[test]
    fn story_search_reads_only_the_requested_rows_in_both_views() {
        use splat::content::work::{EntryWork, entry_work_done};
        const KINDS: [&str; 10] = [
            "Garden", "West", "Arch", "East", "Court", "Yard", "Hall", "Warden", "Seal", "Bard",
        ];
        let title = |i: usize| {
            let site = if (i / 10).is_multiple_of(2) {
                "Fir"
            } else {
                "Ferry"
            };
            format!("{site} {} {}", KINDS[i % 10], i / 10)
        };
        let (journal, reminders) = (Layout::Storylines, Layout::Reminders);
        let mut grouped = Vec::new();
        let work = [200, 2_000].map(|size| {
            let dir = tempfile::tempdir().unwrap();
            let campaign = Campaign::local(Uuid::from_u128(7), "Coast", dir.path());
            for i in 0..size {
                let home = i / 10 * 10;
                let name = title(i);
                let id = Uuid::from_u128(i as u128 + 1);
                let mut file = format!(
                    "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: {name}\n"
                );
                let mut text = format!("# {name}\n");
                match i % 10 {
                    8 => {
                        let stage = world::stories::STAGES[(i / 10) % 5];
                        file += &format!("splat_type: storyline\nsplat_status: {stage}\n");
                        if (i / 10).is_multiple_of(3) {
                            file += "splat_when: 10 days ago\n";
                        }
                        text += "\n## Reminders\n\n";
                        for offset in [0, 2, 5, 7] {
                            text +=
                                &format!("- [[{}]]: Ask about the seal.\n", title(home + offset));
                        }
                    }
                    7 | 9 => file += "splat_type: npc\n",
                    slot => {
                        file += "splat_type: location\n";
                        if let Some(parent) = match slot {
                            1 | 3 => Some(0),
                            2 => Some(1),
                            5 => Some(4),
                            _ => None,
                        } {
                            file += &format!("splat_in: '[[{}]]'\n", title(home + parent));
                        }
                    }
                }
                file += &format!("---\n\n{text}");
                std::fs::write(dir.path().join(format!("{name}.md")), file).unwrap();
            }
            let index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            [journal, reminders].map(|layout| {
                let mut page = WorldPage::default();
                page.follow_campaign(campaign.id);
                page.show_stories(layout, &index);
                let own = if layout == journal {
                    size / 10
                } else {
                    size / 10 * 4
                };
                assert_eq!(
                    page.groups(&index)
                        .values()
                        .map(WorldRows::len)
                        .sum::<usize>(),
                    own
                );
                // Without a search, reminders follow the note numbers in each group.
                if layout == reminders {
                    for rows in page.groups(&index).values() {
                        assert!(rows.all_rows().is_sorted());
                        for row in [0, rows.len() - 1] {
                            let (at, depth) = rows.get(row).unwrap();
                            assert_eq!(depth, 0);
                            assert_eq!(rows.row_of(&index, at), Some(row));
                            assert_eq!(rows.all_rows().nth(row), Some((at, 0)));
                        }
                    }
                }
                let mut filter = Filter::default();
                let kind = if layout == journal {
                    "Storyline"
                } else {
                    "Location"
                };
                filter.toggle(Facet::WorldType, kind);
                page.set_filter(filter.clone());
                let reads = || entry_work_done()[EntryWork::SearchRow as usize];
                let before = reads();
                let filtered = page.groups(&index);
                grouped.push((size, layout, reads() - before));
                let (shown, _) = index.world_found("", &filter);
                let mut expected = WorldGroups::new();
                for (at, _) in index
                    .world_groups(shown.iter().map(|at| at as usize))
                    .into_values()
                    .flatten()
                {
                    let group = if layout == journal {
                        world::stories::group(&index.items[at])
                    } else if index.stories.at(at).next().is_some() {
                        index.world_group_key(at)
                    } else {
                        continue;
                    };
                    expected.entry(group).or_default().push((at, 0));
                }
                assert!(!expected.is_empty() && expected.keys().eq(filtered.keys()));
                for (key, want) in expected {
                    let rows = &filtered[&key];
                    assert!(rows.all_rows().eq(want.iter().copied()));
                    for row in [0, want.len() - 1] {
                        assert_eq!(rows.get(row), Some(want[row]));
                        assert_eq!(rows.row_of(&index, want[row].0), Some(row));
                    }
                }
                page.set_filter(Filter::default());
                [("f", 1), ("fi", 2)].map(|(words, scale)| {
                    let before = entry_work_done();
                    words.clone_into(&mut page.at.search);
                    let groups = page.groups(&index);
                    let best = page.best().unwrap();
                    let count = groups.values().map(WorldRows::len).sum::<usize>();
                    assert_eq!(count, size / scale);
                    let others = &groups[&heading(OTHERS)];
                    assert_eq!(others.len(), count - own / scale);
                    assert!(
                        groups
                            .values()
                            .find_map(|group| group.first_in(best))
                            .is_some()
                    );
                    for row in (0..36).chain([others.len() / 2, others.len() - 1]) {
                        let (at, depth) = others.get(row).unwrap();
                        assert_eq!(depth, 0);
                        assert_eq!(others.row_of(&index, at), Some(row));
                    }
                    let used =
                        |kind: EntryWork| entry_work_done()[kind as usize] - before[kind as usize];
                    let reads = (used(EntryWork::Rank), used(EntryWork::SearchRow));
                    assert!(Arc::ptr_eq(&groups, &page.groups(&index)));

                    // Split the ordinary display order by hand. The parent and its
                    // child can land in different groups. Keep both in that order.
                    let (found, _) = index.world_found(words, &Filter::default());
                    let competing = RoaringBitmap::from_iter(found.iter().step_by(7));
                    let full = index.world_groups(found.iter().map(|at| at as usize));
                    let mut expected = WorldGroups::new();
                    for (at, _) in full.into_values().flatten() {
                        let item = &index.items[at];
                        let key = if layout == journal && world::stories::is_story(item) {
                            world::stories::group(item)
                        } else if layout == reminders && index.stories.at(at).next().is_some() {
                            index.world_group_key(at)
                        } else {
                            heading(OTHERS)
                        };
                        expected.entry(key).or_default().push((at, 0));
                    }
                    assert!(expected.keys().eq(groups.keys()));
                    for (key, want) in expected {
                        let rows = &groups[&key];
                        assert!(rows.all_rows().eq(want.iter().copied()));
                        assert_eq!(rows.get(want.len()), None);
                        assert_eq!(
                            rows.first_in(&competing),
                            want.iter()
                                .position(|&(at, _)| competing.contains(at as u32))
                        );
                        let other = groups.iter().find(|(k, _)| **k != key).unwrap().1;
                        let hidden = other.get(0).unwrap().0;
                        assert_eq!(rows.row_of(&index, hidden), None);
                        assert_eq!(
                            rows.first_in(&RoaringBitmap::from_iter([hidden as u32])),
                            None
                        );
                        for (row, &(at, depth)) in want.iter().enumerate() {
                            assert_eq!(rows.get(row), Some((at, depth)));
                            assert_eq!(rows.row_of(&index, at), Some(row));
                            let only = RoaringBitmap::from_iter([at as u32]);
                            assert_eq!(rows.first_in(&only), Some(row));
                        }
                    }
                    reads
                })
            })
        });
        assert!(
            work.iter()
                .flatten()
                .flatten()
                .all(|&(rank, rows)| rank <= 128 && (38..=128).contains(&rows)),
            "ranks and rows in Journal and Reminders at 200 and 2,000 notes {work:?}"
        );
        assert!(
            grouped.len() == 4 && grouped.iter().all(|&(_, _, rows)| rows == 0),
            "rows read to build the filtered groups {grouped:?}"
        );
    }

    #[test]
    fn an_edit_moves_only_its_story_and_its_reminder_targets() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::from_u128(7), "Coast", dir.path());
        let write = |n: u128, name: &str, fields: &str, text: &str| {
            let id = Uuid::from_u128(n);
            let file = format!(
                "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: {name}\n{fields}\n---\n\n# {name}\n\n{text}"
            );
            let path = format!("{name}.md");
            std::fs::write(dir.path().join(&path), file).unwrap();
            path
        };
        for (i, name) in [(1, "Old Gate"), (2, "Old Inn"), (3, "Old Court")] {
            write(i, name, "splat_type: location", "");
        }
        let story = |n, name, status: &str, targets: &[&str]| {
            let mut text = String::from("## Reminders\n\n");
            for target in targets {
                text += &format!("- [[{target}]]: Ask about the seal.\n");
            }
            write(
                n,
                name,
                &format!("splat_type: storyline\nsplat_status: {status}"),
                &text,
            )
        };
        let first = || story(4, "Old Bell", "Pursuing", &["Old Gate", "Old Inn"]);
        first();
        story(5, "Old Charter", "Lead", &["Old Gate"]);
        let read = |index: &ContentIndex, layout, words, filter: &Filter| {
            let (groups, _, _) = groups_of(layout, index, words, filter);
            groups
                .into_iter()
                .map(|((_, key), rows)| {
                    let names = rows
                        .all_rows()
                        .map(|(at, _)| index.items[at].entry.name.clone());
                    (key, names.collect::<Vec<_>>())
                })
                .collect::<BTreeMap<_, _>>()
        };
        let filter = Filter::default();
        let journal = |index: &ContentIndex| read(index, Layout::Storylines, "old", &filter);
        let reminders = |index: &ContentIndex| read(index, Layout::Reminders, "old", &filter);
        let base = ContentIndex::load(&[], Some(&campaign)).unwrap();
        let saved = [journal(&base), reminders(&base)];
        assert_eq!(saved[0]["Pursuing"], ["Old Bell"]);
        assert_eq!(saved[1]["Locations"], ["Old Gate", "Old Inn"]);
        let follow = |index: &ContentIndex, path: String| index.followed(&[path].into()).unwrap();
        // The same targets in plain Reminders keep their measured rows after a save.
        let old = base.reminders();
        let locations = &(1, "Locations".to_owned());
        let kept = follow(
            &base,
            story(4, "Old Bell", "Waiting", &["Old Gate", "Old Inn"]),
        );
        assert_eq!(old[locations].len(), 2);
        assert!(kept.reminders()[locations].keeps_order(&old[locations]));
        let edited = follow(&base, story(4, "Old Bell", "Waiting", &["Old Court"]));
        assert!(!edited.reminders()[locations].keeps_order(&old[locations]));
        assert_eq!(journal(&edited)["Waiting"], ["Old Bell"]);
        assert_eq!(reminders(&edited)["Locations"], ["Old Court", "Old Gate"]);
        assert_eq!(
            reminders(&edited)[OTHERS],
            ["Old Inn", "Old Bell", "Old Charter"]
        );
        let mut only = Filter::default();
        only.toggle(Facet::WorldStatus, "Waiting");
        for words in ["", "old"] {
            let chosen = read(&edited, Layout::Storylines, words, &only);
            assert_eq!(chosen.len(), 1);
            assert_eq!(chosen["Waiting"], ["Old Bell"]);
        }
        let changed = follow(&edited, write(5, "Old Charter", "splat_type: lore", ""));
        assert_eq!(reminders(&changed)["Locations"], ["Old Court"]);
        assert!(!journal(&changed).contains_key("Lead"));
        let restored = follow(&changed, first());
        assert_eq!(journal(&restored)["Pursuing"], ["Old Bell"]);
        assert!(!journal(&restored).contains_key("Lead"));
        assert_eq!(reminders(&restored)["Locations"], ["Old Gate", "Old Inn"]);
        let fresh = ContentIndex::load(&[], Some(&campaign)).unwrap();
        assert_eq!(journal(&restored), journal(&fresh));
        assert_eq!(reminders(&restored), reminders(&fresh));
        assert_eq!([journal(&base), reminders(&base)], saved);
    }

    #[test]
    fn one_note_edit_shares_the_other_files_warnings() {
        use splat::content::work::folders_walked;

        for count in [128, 20_000] {
            let dir = tempfile::tempdir().unwrap();
            let campaign = Campaign::local(Uuid::from_u128(7), "Sample", dir.path());
            let write =
                |path: &str, text: &str| std::fs::write(dir.path().join(path), text).unwrap();
            for i in 0..count {
                write(
                    &format!("Wrong {i}.md"),
                    "---\nsplat_schema: 2\nsplat_id: [\n---\n",
                );
            }
            let id = Uuid::from_u128(5);
            let gate = format!(
                "---\nsplat_schema: 2\nsplat_id: {id}\nsplat_kind: world\nsplat_name: Gate\nsplat_type: location\nsplat_status: Sealed\n---\n\n# Gate\n"
            );
            write("Gate.md", &gate);
            write("Market.md", "# Market\n\nQuiet.\n");
            let mut index = ContentIndex::load(&[], Some(&campaign)).unwrap();
            let mut page = WorldPage::default();
            page.follow_campaign(campaign.id);
            page.refresh(&index, &campaign);
            assert_eq!(page.broken.len(), count);
            let rows = page.broken.as_ptr();
            let walks = folders_walked();
            for (path, text) in [
                ("Gate.md", gate.replace("Sealed", "Open")),
                ("Market.md", "# Market\n\nBusy.\n".into()),
            ] {
                write(path, &text);
                let next = index.followed(&[path.into()].into()).unwrap();
                page.refresh(&next, &campaign);
                assert_eq!(folders_walked(), walks);
                assert_eq!(next.errors.len(), count);
                assert_eq!(next.broken_world.len(), count);
                assert!(
                    std::ptr::eq(&index.errors[0], &next.errors[0]),
                    "{path}: share diagnostics at {count}"
                );
                assert!(
                    std::ptr::eq(&index.broken_world[0], &next.broken_world[0]),
                    "{path}: share file names at {count}"
                );
                assert_eq!(
                    page.broken.as_ptr(),
                    rows,
                    "{path}: keep explanations at {count}"
                );
                index = next;
            }

            for (front, wrong) in [("---\ntags: [coast\n---\n", true), ("", false)] {
                write("Market.md", &format!("{front}# Market\n\nBusy.\n"));
                let next = index.followed(&["Market.md".into()].into()).unwrap();
                let at = next.at_path("Market.md").unwrap();
                let facts = page.reader.facts(&next.items[at], &next);
                assert_eq!(facts.warnings.len(), usize::from(wrong));
                if wrong {
                    assert!(facts.warnings[0].starts_with("Market.md: "));
                }
                assert_eq!(next.errors.len(), count + usize::from(wrong));
                assert_eq!(folders_walked(), walks);
                index = next;
            }
        }
    }

    #[test]
    fn undo_discard_after_refresh_keeps_the_original_repair_baseline() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::from_u128(7), "Sample", dir.path());
        let path = dir.path().join("Docks.md");
        let broken = "---\nsplat_schema: 2\nsplat_id: [\n---\n";
        let outside = format!("{broken}From sync.\n");
        let mine = note("My exact repair.\n");
        std::fs::write(&path, broken).unwrap();
        let mut page = WorldPage::default();
        assert!(page.press_repair(&campaign, "Docks.md"));
        page.edit_repair(&mine);
        page.reload_repair(&campaign, None);
        let discard = page.acts.next(false).unwrap().id;
        std::fs::write(&path, &outside).unwrap();
        refresh_questions(&mut page, &campaign);
        assert_eq!(page.open_repair().unwrap().draft.as_str(), outside);
        step(&mut page, discard);
        page.save_repair(&campaign, None);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            outside,
            "Undo did not approve the sync"
        );
        let open = page.open_repair().unwrap();
        assert_eq!(open.snapshot(), Some(("Docks.md", (broken, mine.as_str()))));
        assert_eq!(
            open.comparison().map(|(_, disk)| disk),
            Some(outside.as_str())
        );

        // Keep this repair while Undo acts on a second file with the same name.
        let other = "South/Docks.md";
        std::fs::create_dir(dir.path().join("South")).unwrap();
        std::fs::write(dir.path().join(other), broken).unwrap();
        assert!(page.press_repair(&campaign, other));
        page.edit_repair("South only.");
        page.reload_repair(&campaign, None);
        let south = page.acts.next(false).unwrap().id;
        assert!(page.press_repair(&campaign, "Docks.md"));
        step(&mut page, south);
        assert_eq!(page.open_repair().unwrap().draft.as_str(), mine);
        assert!(page.draft_repairs().iter().any(|path| path == other));
        assert!(page.press_repair(&campaign, other));
        assert_eq!(page.open_repair().unwrap().draft.as_str(), "South only.");
        page.reload_repair(&campaign, None);
        let expired = page.acts.next(false).unwrap().id;
        page.edit_repair("Newer words.");
        assert!(design::acts::undo(&mut page, |p| &mut p.acts, expired).is_some());
        assert_eq!(page.open_repair().unwrap().draft.as_str(), "Newer words.");

        let mut page = restart(page, &campaign);
        assert!(page.press_repair(&campaign, "Docks.md"));
        page.save_repair(&campaign, None);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), outside);
        let review = page.open_repair().unwrap().comparison().unwrap().0;
        page.save_repair(&campaign, Some(review));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), mine);
        assert_eq!(page.dirty_repairs().collect::<Vec<_>>(), [other]);
    }

    #[test]
    fn an_open_repair_follows_disk_and_the_list_follows_the_scan() {
        let dir = tempfile::tempdir().unwrap();
        let campaign = Campaign::local(Uuid::from_u128(7), "Sample", dir.path());
        let file = dir.path().join("Pier.md");
        let market = dir.path().join("Market.md");
        let list = "---\nsplat_schema: 2\nsplat_id: [\n---\n";
        let group = "---\nsplat_schema: 2\nsplat_id: {\n---\nAn outside edit.\n";
        std::fs::write(&file, list).unwrap();
        let header = "---\nsplat_schema: 2\nsplat_id: 00000000-0000-0000-0000-000000000005\nsplat_kind: world\nsplat_name: Market\nsplat_type: location\n---\n\n# Market\n\n";
        std::fs::write(&market, format!("{header}- [ ] Who owns the quay?\n")).unwrap();
        std::fs::write(dir.path().join("Bell.md"), [0xff]).unwrap();
        let before = Arc::new(ContentIndex::load(&[], Some(&campaign)).unwrap());
        let mut page = WorldPage::default();
        page.follow_campaign(campaign.id);
        page.reader
            .follow_index(Some(&campaign), Some(&before), true);
        page.refresh(&before, &campaign);
        let question = before.world_checks.questions.iter().next().unwrap();
        assert!(
            page.decide(page.question(&before, question).unwrap()),
            "{:?}",
            page.acts.refusal()
        );
        let tick = page.acts.next(false).unwrap().id;
        let rows = page.broken.clone();
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter()
                .any(|(path, why, _)| path == "Pier.md" && why.contains("opens a list"))
        );
        assert!(page.press_repair(&campaign, "Pier.md"));
        page.edit_repair("My unfinished repair.");

        // The outside edit is still waiting for a scan when another note is saved.
        std::fs::write(&file, group).unwrap();
        std::fs::write(&market, format!("{header}Two quays.\n")).unwrap();
        let mut index = Arc::new(before.followed(&["Market.md".into()].into()).unwrap());
        page.refresh(&index, &campaign);
        let open = page.open_repair().unwrap();
        assert_eq!(
            open.comparison().map(|(_, disk)| disk),
            Some(group),
            "the editor checks the file"
        );
        assert!(
            !page.acts.newest_first().any(|act| act.id == tick),
            "the outside edit ends the tick's Undo"
        );
        assert_eq!(page.broken, rows, "the list belongs to the accepted scan");

        for (text, cause) in [
            (group, Some("opens a group")),
            ("# Pier\n\nRepaired.\n", None),
            (list, Some("opens a list")),
            ("# Pier\n\nRepaired again.\n", None),
        ] {
            std::fs::write(&file, text).unwrap();
            index = index.checked().unwrap();
            page.refresh(&index, &campaign);
            let rows = page.broken_rows();
            let shown = || (0..rows.len()).map(|row| rows.get(row).unwrap());
            let found = shown().find(|(path, ..)| path == "Pier.md");
            assert_eq!(found.is_some(), cause.is_some(), "{text}");
            if let Some(cause) = cause {
                assert!(found.unwrap().1.contains(cause), "{text}");
            }
            assert!(shown().any(|(path, why, _)| path == "Bell.md" && why == "Not a text file"));
            assert_eq!(
                page.open_repair().unwrap().draft.as_str(),
                "My unfinished repair."
            );
            assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        }

        // Return to the editor, finish the repair and let sync change the file.
        std::fs::write(&file, list).unwrap();
        page.refresh(&index.checked().unwrap(), &campaign);
        let mine = splat::content::formats::fixture(
            "Pier.md",
            &format!("splat_id: {}\nsplat_kind: world\nsplat_name: Pier\nsplat_world:\n  type: location\n", Uuid::from_u128(8)),
            "The pier is closed.\n",
        ).unwrap();
        page.edit_repair(&mine);
        std::fs::write(&file, group).unwrap();
        page.save_repair(&campaign, None);

        // Use disk, then Undo, without a scan or any further outside edit.
        let review = page.open_repair().unwrap().comparison().unwrap().0;
        page.reload_repair(&campaign, Some(review));
        let reload = page.acts.next(false).unwrap().id;
        assert_eq!(page.open_repair().unwrap().draft.as_str(), group);
        step(&mut page, reload);
        page.save_repair(&campaign, None);
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            group,
            "Undo reload must show both versions again"
        );
        let open = page.open_repair().unwrap();
        assert_eq!(open.draft.as_str(), mine);
        assert_eq!(open.comparison().map(|(_, disk)| disk), Some(group));
    }
}
