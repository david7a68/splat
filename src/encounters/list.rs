//! The list: fights in progress, encounters ready to play, groups, and played fights.

use super::*;
use crate::encounter_run::{
    DeletedRun, FightSummary, PlanPlace, RunTarget, SavedRunInfo, Standing, UnreadRunFile,
    WordsClock, grouped_number, saved_time,
};
use crate::file_batch::{DeletedNote, FileAct, NoteDeletion, Print, Refusal};
use crate::timeline::{Book, SessionLink};
pub use splat_session_records::encounters::NextSession;
use splat_session_records::encounters::{PlanNames, PlannedIn};
use splat_session_records::rewards::Rewards;
use std::borrow::Cow;

/// The note a row was drawn from. An act on it takes only that file.
#[derive(Clone, Debug)]
pub struct Shown {
    pub path: String,
    pub id: Uuid,
    group: bool,
    pub name: String,
    print: Option<Print>,
}

enum DeleteTarget<'a> {
    Listed(&'a Shown),
    RestoredGroup(Uuid, &'a Doc<Team>),
}

enum Created {
    Encounter,
    Group(Option<Box<Doc<Team>>>),
}

impl Created {
    fn noun(&self) -> &'static str {
        match self {
            Self::Encounter => "encounter",
            Self::Group(_) => "group",
        }
    }
}

impl Shown {
    pub fn deletion(&self, campaign: &Campaign) -> Result<NoteDeletion, String> {
        let path = note_path(&campaign.path, &self.path)?;
        let seen = self.print.ok_or_else(|| Refusal::Changed.words(&path))?;
        Ok(NoteDeletion::new(&path, seen))
    }
}

/// An encounter for the plan of a session. The page gives it to the sessions.
#[derive(Clone, Debug)]
pub struct ForPlan {
    pub encounter: Uuid,
    pub path: String,
    pub name: String,
    pub session: Uuid,
}

#[derive(Clone, Debug)]
pub enum ListAction {
    Draft(Uuid),
    StartDraft(Uuid),
    Resume(RunTarget),
    ReadHistory(PathBuf),
    ContinueFight(RunTarget),
    BackToRun,
    Delete(RunTarget),
    Edit(String),
    KeepReady(Uuid),
    Run(String),
    StartPlanned(String, PlanPlace),
    OpenGroup(String),
    Remove(Shown),
    Duplicate(Shown),
    /// The page asks for the name.
    Rename(Shown),
    Plan(ForPlan),
}

/// A command of a row, in its menu and by key.
#[derive(Clone)]
pub struct RowItem {
    pub words: Cow<'static, str>,
    pub action: ListAction,
    pub key: Option<ItemKey>,
    pub blocked: Option<String>,
    pub removes: bool,
}

impl RowItem {
    /// The draft's details already give the fight ID and every conflicting path.
    pub fn key_blocked(&self) -> Option<&str> {
        let reason = self.blocked.as_deref()?;
        if matches!(self.action, ListAction::StartDraft(_))
            && reason.ends_with(splat_session_records::encounter_run::KEEP_ONE_SAVE)
        {
            return Some("Several files hold this fight. See the encounter details.");
        }
        Some(reason)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ItemKey {
    Enter,
    Start,
    Rename,
}

fn item(words: impl Into<Cow<'static, str>>, action: ListAction, blocked: Option<&str>) -> RowItem {
    let words = words.into();
    let key = match &*words {
        _ if matches!(action, ListAction::StartDraft(_)) => Some(ItemKey::Start),
        _ if matches!(action, ListAction::Rename(_)) => Some(ItemKey::Rename),
        START_FIGHT => Some(ItemKey::Start),
        _ if matches!(action, ListAction::Draft(_)) => Some(ItemKey::Enter),
        "Edit group" | "Edit encounter" => Some(ItemKey::Enter),
        _ => None,
    };
    RowItem {
        words,
        key,
        blocked: blocked.map(str::to_owned),
        removes: matches!(action, ListAction::Delete(_) | ListAction::Remove(_)),
        action,
    }
}

pub struct ListRow {
    /// `encounter:` or `group:` and the path, or a [`run_row_id`].
    pub id: String,
    pub name: String,
    /// The name alone, when `name` also shows the folder.
    plain_name: Option<String>,
    detail: Detail,
    /// The creatures of its encounter or group, or those that fought, for the search.
    pub creatures: String,
    /// The sessions that plan it or that played it, for the search.
    pub sessions: String,
    /// The heading it stands under.
    pub under: String,
    pub enter: Option<ListAction>,
    pub items: Vec<RowItem>,
    pub kind: RowKind,
}

/// A saved fight's age changes neither its position nor its search terms.
enum Detail {
    Text(String),
    Saved {
        before: String,
        at: u64,
        after: String,
    },
}

impl ListRow {
    pub fn detail(&self) -> Cow<'_, str> {
        self.detail_with_clock().0
    }

    /// The words to show and how long a search excerpt can rely on them.
    pub fn detail_with_clock(&self) -> (Cow<'_, str>, WordsClock) {
        let now = crate::hermetic::now();
        match &self.detail {
            Detail::Text(text) => (Cow::Borrowed(text), WordsClock::new(now, None)),
            Detail::Saved { before, at, after } => {
                let (age, until) = saved_time(*at, now);
                (
                    Cow::Owned(format!("{before}{age}{after}")),
                    WordsClock::new(now, until),
                )
            }
        }
    }

    /// What the search finds a row by, apart from the text of its note.
    fn words(&self) -> String {
        let name = self.plain_name.as_ref().unwrap_or(&self.name);
        format!("{name}\n{}\n{}", self.creatures, self.sessions)
    }

    /// The tab that shows the row.
    pub fn section(&self) -> EncounterSection {
        match self.kind {
            RowKind::Group { .. } | RowKind::Draft { group: true, .. } => EncounterSection::Groups,
            RowKind::Past { .. } => EncounterSection::History,
            RowKind::Draft { .. }
            | RowKind::Run { .. }
            | RowKind::Unread(_)
            | RowKind::Ready { .. } => EncounterSection::Ready,
        }
    }

    pub fn listed(&self) -> Option<Listed> {
        Some(match &self.kind {
            RowKind::Draft { id, .. } => Listed::Note(*id),
            RowKind::Ready { note, .. } | RowKind::Group { note, .. } => Listed::Note(note.id),
            RowKind::Run { target, .. } | RowKind::Past { target, .. } => {
                Listed::Fight(target.path.clone(), target.id)
            }
            RowKind::Unread(_) => return None,
        })
    }

    pub fn start_blocked(&self) -> Option<String> {
        self.items
            .iter()
            .find(|item| item.key == Some(ItemKey::Start))?
            .blocked
            .clone()
    }
}

/// The object of a row. Its words come from the object each time, so they follow a new name, and
/// an object that is not in this campaign has none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listed {
    Note(Uuid),
    Fight(PathBuf, Option<Uuid>),
}

pub enum RowKind {
    Draft {
        id: Uuid,
        group: bool,
        summary: String,
    },
    Run {
        source: Uuid,
        target: RunTarget,
        /// The state of the fight that is open now.
        open: Option<String>,
        encounter: Option<String>,
        blocked: Option<String>,
    },
    Unread(UnreadRunFile),
    Ready {
        note: Shown,
        context: String,
        budgets: Option<String>,
        xp: Option<String>,
        difficulty: Option<&'static str>,
        reason: Option<&'static str>,
        open: bool,
        planned: Option<String>,
        plans: Arc<[(String, Uuid)]>,
        waves: Vec<Wave>,
    },
    Group {
        note: Shown,
        xp: Option<String>,
        members: String,
        warning: Option<&'static str>,
        /// Words, tone, and whether the campaign's packages repair it.
        faults: Vec<(String, Tone, bool)>,
        problems: Vec<String>,
    },
    Past {
        source: Uuid,
        target: RunTarget,
        encounter: Option<String>,
        blocked: Option<&'static str>,
    },
}

/// A group of an encounter. It can join later, so the difficulty of the encounter leaves it out.
pub struct Wave {
    pub name: String,
    /// `2 × Hobgoblin Captain · XP 1,400`.
    pub detail: String,
    /// `XP 1,600 · Low`, when it is there too.
    pub after: Option<String>,
}

/// What a search found in a row, the best first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FoundBy {
    Phrase,
    Name,
    /// A creature, or the session that plans it.
    Creature,
    Notes,
}

pub struct Ledger {
    pub issues: Vec<String>,
    /// Runs, unread run files, ready encounters, groups, then played fights.
    pub rows: Vec<ListRow>,
    pub runs_order: Option<&'static str>,
    pub runs_unread: Option<String>,
    pub history_empty: Option<&'static str>,
    /// A played encounter could be kept in Ready.
    pub played: bool,
    /// The place of each row, by its id.
    places: HashMap<String, usize>,
    by_note: HashMap<String, Vec<usize>>,
}

impl Ledger {
    pub fn note(&self, id: Uuid) -> Option<&ListRow> {
        self.rows
            .iter()
            .find(|row| match &row.kind {
                RowKind::Draft { id: own, .. } => *own == id,
                RowKind::Ready { note, .. } | RowKind::Group { note, .. } => note.id == id,
                _ => false,
            })
            .or_else(|| {
                self.rows.iter().find(|row| {
                    matches!(row.kind, RowKind::Run { source, .. }
                        | RowKind::Past { source, .. } if source == id)
                })
            })
    }

    /// The fight in a file: the ended one that the list shows, else the one in progress.
    pub fn run(&self, path: &Path) -> Option<&ListRow> {
        let at = |row: &&ListRow| match &row.kind {
            RowKind::Run { target, .. } | RowKind::Past { target, .. } => target.path == path,
            _ => false,
        };
        self.rows.iter().rfind(at)
    }

    pub fn listed(&self, row: &Listed) -> Option<&ListRow> {
        match row {
            Listed::Note(id) => self.note(*id),
            Listed::Fight(path, id) => {
                let at = self.row_of(&fight_row_id(path, *id))?;
                self.rows.get(at)
            }
        }
    }

    pub fn row_of(&self, id: &str) -> Option<usize> {
        self.places.get(id).copied()
    }
}

#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum EncounterSection {
    #[default]
    Ready,
    Groups,
    History,
}

impl EncounterSection {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ready => "Ready to run",
            Self::Groups => "Groups",
            Self::History => "History",
        }
    }
}

/// The row to show, and the tab that has it.
pub enum Reveal {
    Note(Uuid, EncounterSection),
    Run(PathBuf, EncounterSection),
    /// A row that an Undo brought back, or the fight that closed, by its id.
    Row(String),
    /// The row of a visit that Back or Forward returned to. The visit knows who has the keyboard.
    Visit(Listed),
    /// The fight on screen ended and closed: no row is chosen until the DM moves.
    NoRow,
}

/// The words of the act that puts an encounter in the plan of this session.
pub(super) fn plan_in(next: &NextSession) -> String {
    format!("Plan in {}", next.words)
}

#[derive(Clone)]
pub enum Body {
    Reading,
    Nothing,
    Empty(Vec<String>),
    Ledger(Arc<Ledger>),
}

/// What the list tells of the timeline and the sessions.
pub struct Story<'a> {
    pub events: &'a Book,
    pub sessions: &'a dyn Fn() -> Vec<SessionLink>,
    pub planned: &'a PlannedIn,
    /// The session in play and those to come, the nearest first.
    pub next: &'a [NextSession],
    pub revision: Option<(Revision, u64, Revision)>,
}

/// All that a change of the list can come from.
#[derive(PartialEq, Eq)]
pub(super) struct LedgerInputs {
    snapshot: Option<Revision>,
    runs: Option<Revision>,
    open: Option<SavedRunInfo>,
    editor: Option<(Uuid, String)>,
    story: (Revision, u64, Revision),
    next: Vec<NextSession>,
    loading: bool,
    start_blocked: Option<&'static str>,
}

pub type FightDetails = Result<ReadRun, (Tone, String)>;

/// A played fight, read from its file.
pub struct ReadRun {
    pub id: Uuid,
    pub end_reason: String,
    pub rows: Vec<FightLine>,
    pub log: Vec<String>,
    pub rewards: Rewards,
}

/// A creature in a fight that is not on the Run page.
pub struct FightLine {
    pub name: String,
    pub hp: String,
    pub temp: Option<String>,
    pub rest: Vec<(String, crate::design::Color)>,
}

pub fn run_row_id(target: &RunTarget) -> String {
    fight_row_id(&target.path, target.id)
}

/// One file can hold another fight later, so a row also has the id of its fight.
fn fight_row_id(path: &Path, id: Option<Uuid>) -> String {
    let id = id.map(|id| format!(":{id}")).unwrap_or_default();
    format!("run:{}{id}", path.display())
}

pub(super) type Prints = HashMap<Box<str>, Option<Print>>;

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct DraftNumber {
    title: (bool, String),
    number: usize,
}

/// The parked editors have no file in common with a saved fight, even when their
/// encounter has the same id. Only the editor entering or leaving the list changes.
#[derive(Default)]
pub(super) struct DraftIndex {
    notes: KeyedNames<Uuid>,
    pub(super) owners: plan::OwnerCache,
    twins: HashMap<(bool, String), BTreeMap<usize, Uuid>>,
    pub(super) changed: Revised<()>,
}

impl DraftIndex {
    fn number(&self, open: &Open, key: &(bool, String)) -> Option<usize> {
        let label = open
            .draft_number
            .as_ref()
            .filter(|label| &label.title == key)?;
        // A new draft can take the number between a discard and its Undo.
        let owner = self
            .twins
            .get(key)
            .and_then(|twins| twins.get(&label.number));
        (owner.is_none() || owner.copied() == open.id()).then_some(label.number)
    }

    fn next(&self, key: &(bool, String)) -> usize {
        let last = self.twins.get(key).and_then(BTreeMap::last_key_value);
        last.map_or(1, |(n, _)| n + 1)
    }

    pub(super) fn put(&mut self, id: Uuid, open: &mut Open) {
        self.put_title(id, open);
        self.notes.put(id, open.notes());
    }

    pub(super) fn put_title(&mut self, id: Uuid, open: &mut Open) {
        let group = open.group.is_some();
        let name = open.title_and_path().expect("an editor").0;
        let name = shown_name(name);
        let key = (group, links::fold(name));
        let number = self.number(open, &key).unwrap_or_else(|| {
            self.forget_title(open);
            let number = self.next(&key);
            open.draft_number = Some(DraftNumber {
                title: key.clone(),
                number,
            });
            number
        });
        self.twins.entry(key).or_default().insert(number, id);
        self.changed.revise(|_| Changed::Yes);
    }

    pub(super) fn forget_title(&mut self, open: &Open) {
        if let Some(label) = &open.draft_number
            && let Some(twins) = self.twins.get_mut(&label.title)
            && twins.get(&label.number).copied() == open.id()
        {
            twins.remove(&label.number);
            if twins.is_empty() {
                self.twins.remove(&label.title);
            }
        }
    }

    /// Opening an editor takes it out of search but reserves its draft number.
    pub(super) fn unpark(&mut self, id: Uuid) {
        self.notes.remove(&id);
        self.changed.revise(|_| Changed::Yes);
    }
}

impl Open {
    /// A draft with a file uses the folder for display only. An unfiled draft’s number
    /// belongs to its name in the search too.
    fn title_and_path(&self) -> Option<(&str, Option<&str>)> {
        if let Some(group) = &self.group {
            let path = group.baseline.as_ref().map(|_| group.path.as_str());
            return Some((&group.name, path));
        }
        let draft = self.draft.as_ref()?;
        let path = draft.baseline.as_ref().map(|_| draft.path.as_str());
        Some((&draft.name, path))
    }

    pub(super) fn filed_name(&self) -> Option<&str> {
        let (name, path) = self.title_and_path()?;
        path.map(|_| shown_name(name))
    }

    pub(super) fn notes(&self) -> &NoteBody {
        match &self.draft {
            Some(draft) => &draft.notes,
            None => &self.group.as_ref().expect("a group").notes,
        }
    }
}

/// The text of each encounter and group, by path, for the search of the list. It follows the notes
/// at each read and save, so a search never reads them all.
#[derive(Default)]
pub(super) struct NoteWords {
    seen: Arc<Prints>,
    texts: KeyedNames<Box<str>>,
}

/// What a read of the campaign brings for the search. The read makes it beside the page.
pub(super) enum NotesRead {
    First(NoteWords),
    Later(NotesChanged),
}

pub(super) struct NotesChanged {
    since: Arc<Prints>,
    seen: Arc<Prints>,
    changed: Vec<Box<str>>,
    gone: Vec<Box<str>>,
}

impl NotesRead {
    /// `since` is what the page knows. The first read has nothing to follow.
    pub fn new(snapshot: &Snapshot, since: Option<Arc<Prints>>) -> Self {
        match since {
            None => Self::First(NoteWords::new(snapshot)),
            Some(since) => Self::Later(NotesChanged::new(snapshot, since)),
        }
    }
}

impl NotesChanged {
    fn new(snapshot: &Snapshot, since: Arc<Prints>) -> Self {
        let notes = snapshot.note_texts();
        let seen: Prints = notes.map(|(path, print, _)| (path.into(), print)).collect();
        let same = |path: &str, print: Option<Print>| {
            print.is_some() && since.get(path).is_some_and(|old| *old == print)
        };
        let changed = seen.iter().filter(|(path, print)| !same(path, **print));
        let gone = since.keys().filter(|path| !seen.contains_key(*path));
        Self {
            changed: changed.map(|(path, _)| path.clone()).collect(),
            gone: gone.cloned().collect(),
            seen: Arc::new(seen),
            since,
        }
    }
}

impl NoteWords {
    fn new(snapshot: &Snapshot) -> Self {
        let notes = snapshot.note_texts();
        let seen = notes.map(|(path, print, _)| (path.into(), print));
        let texts = snapshot.note_texts();
        Self {
            seen: Arc::new(seen.collect()),
            texts: KeyedNames::new(texts.map(|(path, _, text)| (path.into(), text))),
        }
    }

    pub fn seen(&self) -> Arc<Prints> {
        Arc::clone(&self.seen)
    }

    /// Take what the read found. A save since then makes the comparison again.
    pub fn follow(&mut self, read: Option<NotesRead>, snapshot: &Snapshot) {
        let new = match read {
            Some(NotesRead::First(words)) => {
                *self = words;
                return;
            }
            Some(NotesRead::Later(new)) if Arc::ptr_eq(&new.since, &self.seen) => new,
            _ => NotesChanged::new(snapshot, self.seen()),
        };
        for path in new.changed {
            let notes = snapshot.notes_at(&path);
            self.texts.put(path, notes);
        }
        for path in &new.gone {
            self.texts.remove(path);
        }
        self.seen = new.seen;
    }

    pub fn put(&mut self, path: &str, print: Option<Print>, text: &str) {
        self.texts.put(path.into(), text);
        Arc::make_mut(&mut self.seen).insert(path.into(), print);
    }
}

struct Told<'a> {
    events: &'a Book,
    sessions: &'a [SessionLink],
    by_id: HashMap<Uuid, usize>,
}

impl Told<'_> {
    /// The newest session that names the run, and the place of its line.
    fn session_of(&self, run: &SavedRunInfo) -> Option<(usize, usize)> {
        self.events.of_run(run.id?).rev().find_map(|(line, event)| {
            let session = self.by_id.get(&event.session?)?;
            Some((*session, line))
        })
    }

    /// The numbers and the titles of the sessions that plan an encounter.
    fn names_of(&self, plans: &[(String, Uuid)]) -> String {
        let names = plans.iter().map(|(label, id)| match self.by_id.get(id) {
            Some(&at) => &*self.sessions[at].label,
            None => label,
        });
        names.collect::<Vec<_>>().join(", ")
    }
}

/// Why a start or an edit cannot run now.
#[derive(Clone, Copy)]
struct Now {
    start: Option<&'static str>,
    loading: Option<&'static str>,
}

const KEPT_BY_RUNS: &str = "Its saved fights keep it. Delete them first.";
const CHANGED: &str = "This encounter changed. Press F5, then keep it in Ready.";

impl Encounters {
    /// The number of an unfiled draft among the editors with that name. Include
    /// the one in the editor at its own place so Show does not renumber the list.
    pub(super) fn draft_label(
        &self,
        id: Uuid,
        name: &str,
        group: bool,
        path: Option<&str>,
    ) -> String {
        let name = shown_name(name);
        let key = (group, links::fold(name));
        let twins = self.drafts.twins.get(&key);
        let open = self
            .open
            .id()
            .filter(|_| self.open.group.is_some() == group)
            .filter(|_| {
                self.open
                    .title()
                    .is_some_and(|(_, n)| links::fold(shown_name(&n)) == key.1)
            });
        // The editor on screen can have changed its name since it left the list.
        let other = twins
            .into_iter()
            .flat_map(BTreeMap::values)
            .any(|&other| other != id && Some(other) != self.open.id())
            || open.is_some_and(|open| open != id);
        let saved = self.snapshot.as_ref().is_some_and(|s| {
            if group {
                s.group_names.taken(name, id)
            } else {
                s.encounter_names.taken(name, id)
            }
        });
        if !other && !saved {
            return name.to_owned();
        }
        if let Some(path) = path {
            return design::layout::label_with_file(name, path);
        }
        let number = self
            .editor(id)
            .and_then(|open| self.drafts.number(open, &key))
            .unwrap_or_else(|| self.drafts.next(&key));
        format!("{name} · Draft {number}")
    }

    pub fn editor_label(&self, open: &Open) -> Option<String> {
        let (name, path) = open.title_and_path()?;
        Some(self.draft_label(open.id()?, name, open.group.is_some(), path))
    }

    pub fn saved_runs(&self) -> SavedRuns {
        let live = self.run.as_ref();
        let live = live.and_then(crate::encounter_run::Run::live_info);
        self.saved_files().with_open(live)
    }

    /// The encounters that the DM made in this campaign.
    pub fn planned_count(&self) -> usize {
        let snapshot = self.snapshot.as_ref();
        snapshot.map_or(0, |snapshot| snapshot.templates.len())
    }

    /// Why the list cannot open another editor now.
    pub fn new_blocked(&self) -> Option<&'static str> {
        self.reading.busy().then_some(STILL_READING)
    }

    /// Both files of a duplicate, or the file of a read error.
    pub fn issue_files(&self, issue: &str) -> &[PathBuf] {
        self.snapshot
            .as_ref()
            .and_then(|s| s.catalogue.error_files.get(issue))
            .map_or(&[], Vec::as_slice)
    }

    /// Splat could not read a note or a package.
    pub fn read_failed(&self) -> bool {
        let snapshot = self.snapshot.as_ref();
        snapshot.is_some_and(|snapshot| !snapshot.catalogue.errors.is_empty())
    }

    pub fn reload_blocked(&self) -> Option<&'static str> {
        self.new_blocked().or(self.settings_draft_waits())
    }

    /// Choose the tab while the editor still knows what it holds. A saved group
    /// may not be in the index yet when Back leaves its editor.
    pub(super) fn leave_for_list(&mut self) {
        self.reveal = self.open.id().map(|id| {
            let section = if self.open.group.is_some() {
                EncounterSection::Groups
            } else if !self.open.kept() && self.in_history(id) {
                EncounterSection::History
            } else {
                EncounterSection::Ready
            };
            Reveal::Note(id, section)
        });
        self.leave();
    }

    fn in_history(&self, id: Uuid) -> bool {
        let Some(template) = self
            .snapshot
            .as_ref()
            .and_then(|s| s.templates.first_with_id(id))
        else {
            return false;
        };
        let runs = self.saved_runs();
        !in_ready(template, &runs) && runs.unfinished_of(id).is_none()
    }

    /// The name of a row as the list shows it now.
    pub fn listed_name(&self, row: &Listed) -> Option<String> {
        match row {
            Listed::Note(id) => {
                let waiting = self.editor(*id).and_then(|open| self.editor_label(open));
                waiting
                    .or_else(|| self.encounter_label(*id))
                    .or_else(|| Some(self.group_label(self.snapshot.as_ref()?.groups.by_id(*id)?)))
            }
            Listed::Fight(path, id) => {
                let runs = self.saved_runs();
                let run = runs.at(path).filter(|run| run.id == *id)?;
                Some(run.encounter.clone())
            }
        }
    }

    pub fn list_body(&mut self, story: &Story<'_>) -> Body {
        let unknown = match &self.reveal {
            Some(Reveal::Note(..)) => true,
            Some(Reveal::Visit(row)) => self.listed_name(row).is_none(),
            _ => false,
        };
        if unknown && self.reading.busy() {
            return Body::Reading;
        }
        let Some(snapshot) = &self.snapshot else {
            return if self.reading.busy() {
                Body::Reading
            } else {
                Body::Nothing
            };
        };
        let runs = self.saved_runs();
        if self.waiting.is_empty()
            && snapshot.templates.is_empty()
            && runs.is_empty()
            && snapshot.runs.unread_files.is_empty()
            && snapshot.groups.shared().is_empty()
        {
            return Body::Empty(snapshot.issues.clone());
        }
        let now = Now {
            start: self.start_blocked(),
            loading: self.reading.busy().then_some(STILL_READING),
        };
        let revision = snapshot.revision;
        let inputs = story.revision.map(|read| LedgerInputs {
            snapshot: Some(revision),
            runs: Some(snapshot.runs.read.revision()),
            open: runs.open().cloned(),
            editor: self.open.title(),
            story: read,
            next: story.next.to_vec(),
            loading: now.loading.is_some(),
            start_blocked: now.start,
        });
        let keyed = inputs.is_some();
        self.ledger_inputs.set(inputs);
        let key = self.ledger_inputs.revision();
        if let Some(ledger) = self.ledger.get(key).filter(|_| keyed) {
            return Body::Ledger(Arc::clone(ledger));
        }
        let names = self.plan_kept().names;
        let Some(snapshot) = &self.snapshot else {
            return Body::Nothing;
        };
        let ledger = snapshot.ledger(&runs, story, &names, now, self);
        // Only a row with other words goes into the index again.
        let words: Vec<_> = ledger.rows.iter().map(ListRow::words).collect();
        let ids = ledger.rows.iter().map(|row| row.id.clone());
        self.row_words
            .sync(ids.zip(words.iter().map(String::as_str)));
        self.ledger.forget();
        Body::Ledger(Arc::clone(self.ledger.get_or(key, || Arc::new(ledger))))
    }

    /// The rows of the list that hold each of `words`, in the order of the list. One word can be in
    /// the name, the creatures or the sessions, and another in the text of the note.
    pub fn find_rows(&self, ledger: &Ledger, words: &str) -> BTreeMap<usize, FoundBy> {
        let phrase = words.trim().to_lowercase();
        if phrase.is_empty() {
            let all = 0..ledger.rows.len();
            return all.map(|at| (at, FoundBy::Phrase)).collect();
        }
        let terms: Vec<_> = phrase.split_whitespace().collect();
        let by_name = |at: usize| {
            let row = &ledger.rows[at];
            let name = row.plain_name.as_ref().unwrap_or(&row.name).to_lowercase();
            if name.contains(&phrase) {
                FoundBy::Phrase
            } else if terms.iter().all(|term| name.contains(term)) {
                FoundBy::Name
            } else {
                FoundBy::Creature
            }
        };
        // Only the rows of the rarest word are looked at for the other words.
        let reach = |term: &&&str| {
            self.row_words.at_most(term)
                + self.note_words.texts.at_most(term)
                + self.drafts.notes.at_most(term)
        };
        let Some(&rare) = terms.iter().min_by_key(reach) else {
            return BTreeMap::new();
        };
        let in_row = |at: usize, term: &str| self.row_words.holds(&ledger.rows[at].id, term);
        let in_note = |at: usize, term: &str| {
            if let RowKind::Draft { id, .. } = ledger.rows[at].kind {
                return self.drafts.notes.holds(&id, term);
            }
            let path = self.snapshot.as_ref();
            let path = path.and_then(|snapshot| snapshot.note_of(&ledger.rows[at]));
            path.is_some_and(|path| self.note_words.texts.holds(path, term))
        };
        let rows = self.row_words.holding(rare);
        let rows = rows.filter_map(|id| ledger.places.get(id)).copied();
        let notes = self.note_words.texts.holding(rare);
        let notes = notes.filter_map(|path| ledger.by_note.get(&**path));
        let drafts = self
            .drafts
            .notes
            .holding(rare)
            .filter_map(|id| ledger.row_of(&format!("draft:{id}")));
        let mut found = BTreeMap::new();
        for at in rows.chain(notes.flatten().copied()).chain(drafts) {
            if found.contains_key(&at) {
                continue;
            }
            let mut noted = false;
            let mut holds = |term: &&str| {
                in_row(at, term) || {
                    noted = true;
                    in_note(at, term)
                }
            };
            if terms.iter().all(&mut holds) {
                let by = if noted { FoundBy::Notes } else { by_name(at) };
                found.insert(at, by);
            }
        }
        found
    }

    /// The text of the note that a row stands for.
    pub fn row_notes(&self, row: &ListRow) -> Option<&str> {
        if let RowKind::Draft { id, .. } = row.kind {
            return Some(self.waiting.get(&id)?.notes());
        }
        let snapshot = self.snapshot.as_ref()?;
        Some(&snapshot.previews.get(snapshot.note_of(row)?)?.notes)
    }

    pub fn draft_notes(&self, id: Uuid) -> Option<(crate::lookup::NoteFile, Arc<str>)> {
        let open = self.waiting.get(&id)?;
        let path = match &open.draft {
            Some(draft) => &draft.path,
            None => &open.group.as_ref()?.path,
        };
        Some((
            crate::lookup::NoteFile::new(id, path),
            open.notes().snapshot().words,
        ))
    }

    pub fn preview(&self, path: &str) -> Option<&Preview> {
        self.snapshot.as_ref()?.previews.get(path)
    }

    /// The saved fight at `target`, when it still is the one that the row showed.
    pub fn read_fight(&self, target: &RunTarget, ended: bool, active: &Campaign) -> FightDetails {
        let saved = splat_combat::encounter_run::read_saved(&target.path, active.id)
            .map_err(|why| (Tone::Error, why))?;
        let summary = saved.state.summary(saved.id, &saved.spent_inspiration);
        if summary.ended != ended || Some(summary.id) != target.id {
            return Err((
                Tone::Warning,
                "This saved fight changed. Press F5 to read it again.".into(),
            ));
        }
        Ok(read_run(summary, Rewards::from_saved(&saved)))
    }

    /// The creatures of the open fight as they are now.
    pub fn open_fight(&self, target: &RunTarget) -> Option<Vec<FightLine>> {
        let run = self.run.as_ref().filter(|_| self.is_open(target))?;
        Some(fight_lines(&run.summary()))
    }

    pub(super) fn is_open(&self, target: &RunTarget) -> bool {
        let run = self.run.as_ref();
        run.is_some_and(|run| self.is_open_file(target) && Some(run.id()) == target.id)
    }

    fn is_open_file(&self, target: &RunTarget) -> bool {
        self.run().and_then(|run| run.row_path()).as_ref() == Some(&target.path)
    }

    pub(super) fn checked_run(
        &self,
        target: &RunTarget,
        active: &Campaign,
    ) -> Result<&SavedRunInfo, String> {
        let folder = self.run_directory(active);
        target.verify(self.saved_files(), folder.as_deref(), active.id)
    }

    /// Only another file must match the version in the list. An open fight can save between draws.
    fn go_on(
        &mut self,
        target: &RunTarget,
        active: &Campaign,
        act: fn(&mut Self, &RunTarget, &Campaign),
    ) -> Result<(), String> {
        if !self.is_open(target) {
            self.checked_run(target, active)?;
        }
        act(self, target, active);
        Ok(())
    }

    pub fn list_act(&mut self, action: ListAction, active: &Campaign) {
        let done = match action {
            ListAction::BackToRun => {
                self.go_to_run = Some(RunEntry::Return);
                Ok(())
            }
            ListAction::Draft(id) | ListAction::StartDraft(id) => {
                if self.resume_draft(id) && matches!(action, ListAction::StartDraft(_)) {
                    self.start(false, active);
                }
                Ok(())
            }
            ListAction::OpenGroup(path) => self.edit_file(&path, true, active),
            ListAction::Edit(path) => self.edit_file(&path, false, active),
            ListAction::Run(path) => self.run_path(&path, active),
            ListAction::StartPlanned(path, place) => self.run_from(&path, active, Some(place)),
            ListAction::Resume(target) => self.go_on(&target, active, |page, target, active| {
                page.open_saved_run(&target.path, active)
            }),
            ListAction::ContinueFight(target) => {
                self.go_on(&target, active, Self::continue_saved_run)
            }
            ListAction::ReadHistory(path) => {
                self.reveal = Some(Reveal::Run(path, EncounterSection::History));
                Ok(())
            }
            ListAction::Delete(target) => self
                .run_deletion(&target, active)
                .and_then(|plan| self.delete_run(&target, &plan, active)),
            ListAction::KeepReady(id) => self.keep_ready(id, active),
            ListAction::Remove(shown) => shown
                .deletion(active)
                .and_then(|plan| self.remove_note(shown, &plan)),
            ListAction::Duplicate(shown) => self.duplicate(&shown),
            ListAction::Rename(_) | ListAction::Plan(_) => Ok(()),
        };
        if let Err(error) = done {
            self.fail(error);
        }
    }

    fn removable_run(
        &self,
        target: &RunTarget,
        active: &Campaign,
    ) -> Result<&SavedRunInfo, String> {
        if self.is_open_file(target) {
            return Err("Close this fight before deleting its save.".into());
        }
        self.checked_run(target, active)
    }

    pub fn run_deletion(
        &self,
        target: &RunTarget,
        active: &Campaign,
    ) -> Result<NoteDeletion, String> {
        DeletedRun::plan(self.removable_run(target, active)?)
    }

    pub fn delete_run(
        &mut self,
        target: &RunTarget,
        plan: &NoteDeletion,
        active: &Campaign,
    ) -> Result<(), String> {
        let deleted = DeletedRun::delete(self.removable_run(target, active)?, plan)?;
        self.read_runs_again(active);
        let row = run_row_id(target);
        let target = target.clone();
        let words = deleted.message();
        let label = deleted.undo();
        let mut held = Some(deleted);
        self.acts.swap(
            row.clone(),
            words,
            label,
            design::acts::Redo::NoWords,
            move |world| {
                let restoring = held.is_some();
                world.exchange_run(&target, &mut held)?;
                if restoring {
                    world.reveal = Some(Reveal::Row(row.clone()));
                }
                Ok(())
            },
        );
        Ok(())
    }

    /// Session plans and the ledger both need the current folder and open fight.
    pub fn exchange_run(
        &mut self,
        target: &RunTarget,
        held: &mut Option<DeletedRun>,
    ) -> Result<(), String> {
        let active = self.read_now()?;
        self.read_runs_again(&active);
        if let Some(deleted) = held {
            if self.run_directory(&active).as_deref() != target.path.parent()
                || self.is_open_file(target)
                || target
                    .id
                    .is_some_and(|id| self.saved_runs().with_id(id).next().is_some())
            {
                return Err(format!(
                    "Check the fight and its folder before restoring {}.",
                    target.path.display()
                ));
            }
            deleted.restore()?;
            *held = None;
        } else {
            let run = self.removable_run(target, &active)?;
            let plan = DeletedRun::plan(run)?
                .again(DELETE_FIGHT, splat_content::file_fault::shown(&run.path))?;
            *held = Some(DeletedRun::delete(run, &plan)?);
        }
        self.read_runs_again(&active);
        Ok(())
    }

    fn read_destination(&mut self, path: &str) -> Result<(Campaign, &Snapshot), String> {
        let active = self.read_now()?;
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        snapshot.check_destination(path)?;
        Ok((active, snapshot))
    }

    /// A saved fight can arrive after the menu opens or after Undo. Reading
    /// the campaign alone can reuse the old list when no note changed.
    fn check_delete(&mut self, shown: &Shown) -> Result<Campaign, String> {
        let (active, _) = self.read_destination(&shown.path)?;
        self.read_runs_again(&active);
        self.check_in_use(shown.id, &shown.name)?;
        Ok(active)
    }

    pub fn remove_note(&mut self, shown: Shown, plan: &NoteDeletion) -> Result<(), String> {
        let active = self.check_delete(&shown)?;
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let path = note_path(&active.path, &shown.path)?;
        let refused = || Refusal::Changed.words(&path);
        let print = shown.print.ok_or_else(refused)?;
        let mut act = plan.delete(&path, &print)?;
        let noun = if shown.group { "group" } else { "encounter" };
        let name = &shown.name;
        let words = format!("Deleted {noun} “{name}”.");
        let undo = format!("Undo delete {noun} {name}");
        let ids = snapshot.roster_ids([shown.id]);
        let mut history = self.take_deleted_history(shown.id);
        self.roster_swap(
            format!("note:{}", shown.id),
            words,
            undo,
            ids,
            move |world, restoring| {
                if restoring {
                    let back = |why: String| format!("The {noun} did not come back: {why}");
                    world
                        .can_come_back(shown.id, &shown.path, act.act())
                        .map_err(back)?;
                    act.undo().map_err(back)?;
                    if let Some(removed) = history.take() {
                        world.restore_history(shown.id, removed);
                    } else if shown.group {
                        world.group_returned(shown.id, None);
                    }
                    world.reveal = Some(Reveal::Row(format!("{noun}:{}", shown.path)));
                } else {
                    act = world.delete_again(DeleteTarget::Listed(&shown), &act)?;
                    history = world.take_deleted_history(shown.id);
                }
                world.read_after_write();
                Ok(())
            },
        );
        self.read_after_write();
        Ok(())
    }

    /// A permanent deletion was approved for one attempt only. Ask again
    /// through the normal Delete command if the disk still has no Trash.
    fn delete_again(
        &mut self,
        target: DeleteTarget<'_>,
        note: &DeletedNote,
    ) -> Result<DeletedNote, String> {
        let (active, id, name, path) = match target {
            DeleteTarget::Listed(shown) => (
                self.check_delete(shown)?,
                shown.id,
                &shown.name,
                &shown.path,
            ),
            DeleteTarget::RestoredGroup(owner, group) => {
                let (active, _) = self.read_destination(&group.path)?;
                self.read_runs_again(&active);
                // Undo restored this draft. Only a later edit prevents its removal.
                self.check_restored_group(owner, group)?;
                let name = &group.saved_form().name;
                self.check_saved_fights(group.id, name)?;
                (active, group.id, name, &group.path)
            }
        };
        self.check_plan(id, name, path)?;
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let path = path.as_str();
        let files = disk::Files::new(&active.path, snapshot)?;
        if let Some(other) = files.claiming(id).iter().find(|other| *other != path) {
            return Err(format!("{other} also uses the identity of {path}."));
        }
        let file = note_path(&active.path, path)?;
        if file != note.path() {
            return Err(Refusal::Changed.words(&file));
        }
        let original = note.act().files()[0]
            .before
            .as_deref()
            .expect("deleted note");
        let print = Print::of(original);
        NoteDeletion::new(&file, print)
            .again("Delete", path)?
            .delete(&file, &print)
    }

    /// Only this group comes back. The file gets its original bytes and the
    /// editor gets the exact draft, including inputs that cannot be saved yet.
    pub(super) fn deleted_group(
        &mut self,
        owner: Uuid,
        group: Doc<Team>,
        mut note: DeletedNote,
        order: Arc<[Uuid]>,
    ) {
        let id = group.id;
        let name = shown_name(&group.name);
        let words = format!("Deleted group “{name}”.");
        let label = format!("Undo delete group {name}");
        let ids = self.creature_ids(group.rows.iter().chain(&group.saved_form().rows));
        let mut history = None;
        self.roster_swap(
            format!("note:{id}"),
            words,
            label,
            ids,
            move |world, restoring| {
                if restoring {
                    world.can_come_back(id, &group.path, note.act())?;
                    if world.has_draft(id)
                        || world.editors().flat_map(Open::groups).any(|g| g.id == id)
                    {
                        return Err(format!("{} already has an open group.", group.path));
                    }
                    note.undo()?;
                    let restored = history.take().unwrap_or_else(|| group.clone().into());
                    world.read_after_write();
                    world.restore_deleted_group(owner, restored, &order);
                } else {
                    note = world.delete_again(DeleteTarget::RestoredGroup(owner, &group), &note)?;
                    history = world.take_deleted_history(id);
                    world.read_after_write();
                }
                Ok(())
            },
        );
        self.acts.owned_by(format!("note:{owner}"));
    }

    /// Reads the campaign, and names the file that has the id or the path of a deleted note now.
    fn can_come_back(&mut self, id: Uuid, path: &str, act: &FileAct) -> Result<(), String> {
        let campaign = self.read_for_undo(act)?;
        note_path(&campaign.path, path)?;
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let files = disk::Files::new(&campaign.path, snapshot)?;
        if let Some(file) = files.claiming(id).first() {
            return Err(format!("{file} has its id now."));
        }
        let mut notes = snapshot.catalogue.entries.values().filter(|e| e.private);
        if notes.any(|e| e.entry.path == path) {
            return Err(format!("{path} is another note now."));
        }
        Ok(())
    }

    fn duplicate(&mut self, shown: &Shown) -> Result<(), String> {
        let (campaign, snapshot) = self.read_destination(&shown.path)?;
        let active = &campaign;
        let text = disk::read(&active.path, &shown.path)?.unwrap_or_default();
        if shown.print != Some(Print::of(text.as_bytes())) {
            return Err("The note changed on disk. Nothing was copied.".into());
        }
        let source = Entry::parse(&shown.path, &text)?;
        let group = shown.group;
        let folder = if group {
            crate::encounter_settings::CombatFolder::Groups
        } else {
            crate::encounter_settings::CombatFolder::Encounters
        };
        let folder = snapshot.note_directory(active, folder)?;
        let stem = |name: &str| save::note_stem(name).unwrap_or_default();
        let path_of = |name: &str| format!("{folder}/{}.md", stem(name));
        let groups = snapshot.groups.shared();
        let names: HashSet<_> = groups.iter().map(|group| group.name.as_str()).collect();
        let name = matching_name(&format!("{} copy", source.name), |name| {
            snapshot.templates.named_count(name) > 0
                || names.contains(name)
                || active.path.join(path_of(name)).exists()
        });
        let left = snapshot.groups.of(Some(source.id)).count();
        let path = path_of(&name);
        snapshot.check_destination(&path)?;
        let (id, copy) = crate::content_workspace::fresh_copy(&text, &source, &name)?;
        #[allow(clippy::disallowed_methods, reason = "creates a note in a free file")]
        let wrote = splat_content_ui::file_act::save_entry(&active.path, &path, None, &copy)?.1;
        let act = FileAct::completed(vec![crate::file_batch::Change::text(
            wrote.act().files()[0].path.clone(),
            None,
            Some(wrote.written()),
        )]);
        let words = format!("Created “{name}” from “{}”.", source.name);
        let words = match left {
            0 => words,
            1 => format!("{words} One group stayed with the original."),
            n => format!("{words} {n} groups stayed with the original."),
        };
        let created = if group {
            Created::Group(None)
        } else {
            Created::Encounter
        };
        let undo = format!("Undo copy {} {name}", created.noun());
        self.read_after_write();
        self.record_creation(id, name, path.clone(), act, (words, undo), created);
        self.edit_file(&path, group, active)?;
        self.refocus_draft();
        Ok(())
    }

    fn check_removal(&mut self, id: Uuid, name: &str, path: &str) -> Result<(), String> {
        self.check_in_use(id, name)?;
        self.check_plan(id, name, path)
    }

    fn check_in_use(&self, id: Uuid, name: &str) -> Result<(), String> {
        if self.has_draft(id) {
            return Err(creature::unsaved(name));
        }
        self.check_saved_fights(id, name)
    }

    fn check_saved_fights(&self, id: Uuid, name: &str) -> Result<(), String> {
        if self.saved_runs().any_of(id) {
            return Err(format!("{name} stays. {KEPT_BY_RUNS}"));
        }
        Ok(())
    }

    // A direct Delete can leave a plan to repair. History must not silently
    // remove a target that the DM may have added to a plan since the step.
    fn check_plan(&mut self, id: Uuid, name: &str, path: &str) -> Result<(), String> {
        let names = self.plan_kept().names;
        let stem = path
            .rsplit('/')
            .next()
            .unwrap_or(path)
            .trim_end_matches(".md");
        let linked = [path, name, stem, &id.to_string()]
            .into_iter()
            .any(|target| self.plans.says(target) && names.matches_path(target, path));
        if linked {
            return Err(format!(
                "A session plan uses {path}. Remove its link first."
            ));
        }
        Ok(())
    }

    /// A new name in the note of an encounter. The file keeps its path. Undo and Redo are new names
    /// too: each is refused when a plan links the name that goes and the link has no sure place to go.
    pub fn rename_note(
        &mut self,
        shown: &Shown,
        name: &str,
        active: &Campaign,
    ) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("Give the encounter a name.".into());
        }
        if name == shown.name {
            return Ok(());
        }
        let changed = || format!("“{}” changed on disk. Nothing was renamed.", shown.name);
        let mut draft = Encounter::open(&active.path, &shown.path)?;
        let baseline = draft.baseline.as_ref();
        let print = baseline.map(|text| Print::of(text.as_bytes()));
        if draft.id != shown.id || print.is_none() || shown.print != print {
            return Err(changed());
        }
        name.clone_into(&mut draft.name);
        self.read_now()?;
        let links = self.links_to_move(active, (shown.id, &shown.path), &shown.name, name)?;
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let mut act = draft.save(active, snapshot)?;
        self.asks.extend(links);
        let words = format!("Renamed “{}” to “{name}”.", shown.name);
        let undo = format!("Undo rename {name}");
        let (id, path) = (shown.id, shown.path.clone());
        let mut names = [name.to_owned(), shown.name.clone()];
        let redo = design::acts::Redo::copy(name);
        self.acts
            .swap(format!("note:{id}"), words, undo, redo, move |world| {
                let campaign = world.read_for_undo(&act)?;
                let links = world.links_to_move(&campaign, (id, &path), &names[0], &names[1])?;
                act.swap()?;
                world.asks.extend(links);
                names.reverse();
                world.read_after_write();
                Ok(())
            });
        self.read_after_write();
        Ok(())
    }

    /// Makes an encounter with only the party and a name, and gives the link to it. The open
    /// editor keeps its work.
    pub fn make_named(&mut self, name: &str) -> Result<String, String> {
        let campaign = self.read_now()?;
        self.check_new_name(name)?;
        let snapshot = self.snapshot.as_mut().ok_or(STILL_READING)?;
        let mut made = Encounter::for_party(snapshot);
        name.clone_into(&mut made.name);
        if let Some(fault) = made.fault(snapshot) {
            return Err(fault.words);
        }
        let act = made.save(&campaign, snapshot)?;
        snapshot.put_saved(&made, &mut self.note_words)?;
        self.asks.push(Ask::CampaignWritten);
        let link = splat_session_records::encounters::file_link(&made.path, &made.name);
        self.created(made.id, name.to_owned(), made.path.clone(), act);
        link
    }

    /// The result of an encounter that got its file now. Undo takes the file away, Redo puts it back.
    pub(super) fn created(&mut self, id: Uuid, name: String, path: String, act: FileAct) {
        let words = format!("Created “{name}”.");
        let label = format!("Undo create {name}");
        self.record_creation(id, name, path, act, (words, label), Created::Encounter);
    }

    pub(super) fn created_group(&mut self, group: Doc<Team>, act: FileAct) {
        let name = group.title().to_owned();
        let words = format!("Created group “{name}”.");
        let label = format!("Undo create group {name}");
        let owner = group.owner();
        self.record_creation(
            group.id,
            name,
            group.path.clone(),
            act,
            (words, label),
            Created::Group(owner.map(|_| Box::new(group))),
        );
        if let Some(owner) = owner.filter(|owner| self.open.id() == Some(*owner)) {
            self.acts.owned_by(format!("note:{owner}"));
        }
    }

    /// A restored file may have no held card. Let the open parent discover it
    /// on its next read without replacing cards that are already on screen.
    fn group_returned(&mut self, id: Uuid, card: Option<&Doc<Team>>) {
        if let Some(draft) = &mut self.open.draft
            && !draft.groups.iter().any(|current| current.id == id)
        {
            match card {
                Some(group) if group.belongs_to(draft.id) => draft.restore_card(group.clone(), &[]),
                Some(_) => (),
                None => draft.groups_read = false,
            }
        }
    }

    fn record_creation(
        &mut self,
        id: Uuid,
        name: String,
        path: String,
        mut act: FileAct,
        (words, label): (String, String),
        created: Created,
    ) {
        let noun = created.noun();
        // A new encounter can take the DM's group notes with it.
        let notes = act.files().iter().filter_map(|file| file.after.as_deref());
        let notes = notes.filter_map(|bytes| std::str::from_utf8(bytes).ok());
        let rosters: Vec<_> = notes.clone().filter_map(note_id).collect();
        let text = notes.collect::<Vec<_>>().join("\n");
        let mut history = Vec::new();
        let mut redo = None;
        let step = design::ResultOrder::step(design::HasUndo::Now);
        self.acts.swap_at(
            step,
            format!("note:{id}"),
            words,
            label.clone(),
            design::acts::Redo::Note(design::acts::RedoWords::Retry(text.into())),
            move |world| {
                let ids = if redo.is_some() {
                    let back = |why: String| format!("The {noun} did not come back: {why}");
                    world.can_come_back(id, &path, &act).map_err(back)?;
                    let snapshot = world.snapshot.as_ref().ok_or(STILL_READING)?;
                    let root = &world.active.as_ref().ok_or(STILL_READING)?.path;
                    let files = disk::Files::new(root, snapshot)?;
                    for &roster in &rosters {
                        if let Some(file) = files.claiming(roster).first() {
                            return Err(format!("{file} has its id now."));
                        }
                        if world.has_draft(roster) {
                            return Err(creature::unsaved(&name));
                        }
                    }
                    None
                } else {
                    let active = world.read_for_undo(&act)?;
                    world.read_runs_again(&active);
                    world.check_removal(id, &name, &path)?;
                    for &other in rosters.iter().filter(|&&other| other != id) {
                        let snapshot = world.snapshot.as_ref().ok_or(STILL_READING)?;
                        let entry = &snapshot
                            .catalogue
                            .entries
                            .get(&other)
                            .ok_or("Read the group files again before removing this encounter.")?
                            .entry;
                        let (name, path) = (entry.name.clone(), entry.path.clone());
                        world.check_removal(other, &name, &path)?;
                    }
                    let snapshot = world.snapshot.as_ref().ok_or(STILL_READING)?;
                    Some(snapshot.roster_ids(rosters.iter().copied()))
                };
                act.swap()?;
                if ids.is_some() {
                    for &roster in &rosters {
                        if let Some(removed) = world.take_deleted_history(roster) {
                            history.push((roster, removed));
                        }
                    }
                } else {
                    for (roster, removed) in history.drain(..) {
                        world.restore_history(roster, removed);
                    }
                    if let Created::Group(card) = &created {
                        world.group_returned(id, card.as_deref());
                    }
                }
                world.read_after_write();
                redo = ids.map(|ids| {
                    world.hold_roster(ids, label.replacen("Undo", "Redo", 1), Some(step))
                });
                Ok(())
            },
        );
    }

    fn keep_ready(&mut self, id: Uuid, active: &Campaign) -> Result<(), String> {
        if let Some(reason) = self.plan_group_blocked() {
            return Err(reason.into());
        }
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let row = snapshot
            .templates
            .first_with_id(id)
            .filter(|row| !row.repeatable);
        let row = row.ok_or(CHANGED)?;
        let mut draft = Encounter::open(&active.path, &row.path)?;
        let print = draft
            .baseline
            .as_ref()
            .map(|text| Print::of(text.as_bytes()));
        if draft.id != id || row.seen != print {
            return Err(CHANGED.into());
        }
        draft.more.repeatable = true;
        self.read_now()?;
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let mut act = draft.save(active, snapshot)?;
        let name = draft.name.clone();
        let words = format!("Kept “{name}” in Ready.");
        let undo = format!("Undo change to Ready status for {name}");
        self.acts.swap(
            format!("note:{id}"),
            words,
            undo,
            design::acts::Redo::NoWords,
            move |world| {
                world.read_for_undo(&act)?;
                if world.has_draft(id) {
                    return Err(creature::unsaved(&name));
                }
                act.swap()?;
                world.read_after_write();
                Ok(())
            },
        );
        self.read_after_write();
        Ok(())
    }
}

impl Open {
    /// Parked editors keep only changed groups. The others still come from the file.
    fn creatures(&self, snapshot: &Snapshot, owned: &HashSet<Uuid>) -> String {
        let roster = self.draft.iter().flat_map(|draft| &draft.rows);
        let groups = self.groups().flat_map(|group| &group.rows);
        let rows = roster.chain(groups).map(|row| {
            let name = check::shown_as(&row.name(snapshot), Some(&row.base_name(snapshot)));
            let name = crate::library::presentation::list_subtitle(&name, row.file(snapshot));
            format!("{}{name}", times(row.number()))
        });
        let unchanged = self
            .draft
            .iter()
            .flat_map(|draft| snapshot.groups.of(Some(draft.id)))
            .filter(|group| !owned.contains(&group.id))
            .map(|group| group.member_summary());
        rows.chain(unchanged).collect::<Vec<_>>().join(", ")
    }

    fn list_row(
        &self,
        page: &Encounters,
        id: Uuid,
        start: Option<Start>,
        creatures: String,
    ) -> ListRow {
        let group = self.group.is_some();
        let summary = if let Some(group) = &self.group {
            let cost = page.member_cost(group);
            design::joined([creatures.clone(), cost])
        } else {
            page.draft_summary(id).unwrap_or_default()
        };
        let changes = || {
            self.draft
                .iter()
                .map(|d| &d.disk)
                .chain(self.groups().map(|g| &g.disk))
                .chain(self.creature.iter().map(|form| &form.disk))
        };
        let detail = if self.missing_parent().is_some() || changes().any(disk::Conflict::file_gone)
        {
            "Draft · File missing"
        } else if self.conflict() {
            "Draft · File changed"
        } else if self.not_saved() {
            "Draft · Not saved"
        } else {
            "Draft"
        };
        let mut items = vec![item("Show", ListAction::Draft(id), None)];
        if let Some(start) = start {
            let mut action = item(start.word, ListAction::StartDraft(id), None);
            action.blocked = start.blocked().map(str::to_owned);
            items.push(action);
        }
        ListRow {
            id: format!("draft:{id}"),
            name: page.editor_label(self).expect("an editor"),
            plain_name: self.filed_name().map(str::to_owned),
            detail: Detail::Text(detail.into()),
            creatures,
            sessions: String::new(),
            under: String::new(),
            enter: Some(ListAction::Draft(id)),
            items,
            kind: RowKind::Draft { id, group, summary },
        }
    }
}

fn another_fight(page: &Encounters, id: Uuid, path: String) -> RowItem {
    let mut action = item(START_ANOTHER_FIGHT, ListAction::Run(path), None);
    action.blocked = page.fight_blocked(id, None);
    action
}

fn in_ready(template: &Template, runs: &SavedRuns) -> bool {
    template.repeatable || !runs.any_of(template.id)
}

impl Snapshot {
    fn ledger(
        &self,
        runs: &SavedRuns,
        story: &Story<'_>,
        names: &PlanNames,
        now: Now,
        page: &Encounters,
    ) -> Ledger {
        let sessions = (story.sessions)();
        let by_id = sessions
            .iter()
            .enumerate()
            .rev()
            .map(|(at, link)| (link.id, at));
        let told = Told {
            events: story.events,
            sessions: &sessions,
            by_id: by_id.collect(),
        };
        // The open fight replaces its file. Its state is already on the button.
        let mut live = runs.open().cloned();
        if let Some(run) = &mut live {
            if run.standing == Standing::Unfinished {
                run.label.clear();
            }
            if let Some(file) = run.id.and_then(|id| runs.duplicate_prefix(id, &run.path)) {
                run.label.insert_str(0, &file);
            }
        }
        let open = live.as_ref();
        let is_open = |run: &SavedRunInfo| open.is_some_and(|open| open.covers(run));
        let on_disk = runs
            .rows()
            .filter(|run| open.is_none_or(|open| !open.covers(run)));
        let (going, ended): (Vec<_>, Vec<_>) = open
            .into_iter()
            .chain(on_disk)
            .partition(|run| run.standing == Standing::Unfinished);
        let mut twins: HashMap<&str, usize> = HashMap::new();
        for run in &going {
            *twins.entry(&run.encounter).or_default() += 1;
        }
        let mut rows: Vec<_> = going
            .iter()
            .map(|run| {
                let twin = twins[&*run.encounter] > 1;
                let detail = run_detail(run, is_open(run), twin, &told);
                let session = told.session_of(run);
                let session = session.map(|(at, _)| told.sessions[at].label.clone());
                ListRow {
                    sessions: session.unwrap_or_default(),
                    ..self.run_row(run, is_open(run), detail, now, page)
                }
            })
            .collect();
        rows.extend(self.runs.unread_files.values().map(|file| ListRow {
            id: format!("unread:{}", file.path.display()),
            name: file.name.to_string(),
            plain_name: None,
            detail: Detail::Text(String::new()),
            creatures: String::new(),
            sessions: String::new(),
            under: String::new(),
            enter: None,
            items: Vec::new(),
            kind: RowKind::Unread(file.clone()),
        }));
        let mut ready = Vec::new();
        let near = story.next.first();
        for template in self.templates.iter() {
            if in_ready(template, runs) {
                let going = runs.unfinished_of(template.id).is_some();
                let open = open.is_some_and(|run| run.source == template.id) && going;
                let mut plans =
                    story
                        .planned
                        .links_of(template.id, &template.name, &template.path, names);
                let same = self.templates.named_count(&template.name);
                if same > 1 && plans.0.is_none() && story.planned.says(&template.name) {
                    plans.0 = Some(format!(
                        "Planned by name. {same} encounters have this name."
                    ));
                }
                let kept = runs.any_of(template.id);
                let in_near = |next: &&NextSession| plans.1.iter().any(|(_, id)| *id == next.id);
                let place = near.filter(in_near).and_then(|next| {
                    let (name, path) = (&template.name, &template.path);
                    story
                        .planned
                        .place_in(next.id, template.id, name, path, names)
                });
                let later = place.is_none();
                let row = ListRow {
                    sessions: told.names_of(&plans.1),
                    ..self.ready_row(template, (going, open, kept), plans, story.next, page)
                };
                let changed = std::cmp::Reverse(template.changed);
                ready.push(((later, (place, changed)), row));
            }
        }
        ready.sort_by_key(|(place, _)| *place);
        if let Some(near) = near
            && ready.first().is_some_and(|((later, _), _)| !later)
        {
            for ((later, _), row) in &mut ready {
                row.under = match (*later, near.playing) {
                    (true, _) => "Other encounters",
                    (false, true) => "This session",
                    (false, false) => "Next session",
                }
                .into();
            }
        }
        rows.extend(ready.into_iter().map(|(_, row)| row));
        self.group_rows(&mut rows, page);
        let waiting = &page.waiting;
        if !waiting.is_empty() {
            let owned: HashSet<_> = waiting.values().flat_map(Open::owned_edits).collect();
            let saved = rows.iter().enumerate();
            let saved = saved.filter_map(|(at, row)| match &row.kind {
                RowKind::Ready { note, .. } | RowKind::Group { note, .. } => {
                    Some((note.id, (at, row.sessions.clone())))
                }
                _ => None,
            });
            let saved: HashMap<_, _> = saved.collect();
            rows.retain(|row| match &row.kind {
                RowKind::Ready { note, .. } | RowKind::Group { note, .. } => {
                    !waiting.contains_key(&note.id) && !owned.contains(&note.id)
                }
                _ => true,
            });
            let drafts = waiting.iter().map(|(&id, open)| {
                let (place, sessions) = saved.get(&id).cloned().unzip();
                let creatures = open.creatures(self, &owned);
                let row = ListRow {
                    sessions: sessions.unwrap_or_default(),
                    ..open.list_row(page, id, page.start_of(open, runs), creatures)
                };
                (place, row)
            });
            let mut drafts: Vec<_> = drafts.collect();
            // New drafts by name, then the others in the order of their saved rows.
            drafts.sort_by_cached_key(|(place, row)| (*place, row.name.to_lowercase()));
            rows.splice(0..0, drafts.into_iter().map(|(_, row)| row));
        }
        let mut past: Vec<_> = ended
            .into_iter()
            .map(|run| (told.session_of(run), run))
            .collect();
        past.sort_by_key(|(place, _)| match place {
            Some((session, line)) => (false, *session, std::cmp::Reverse(*line)),
            None => (true, 0, std::cmp::Reverse(0)),
        });
        let history_empty = past.is_empty() && self.runs.unread_files.is_empty();
        let mut kept = false;
        for (place, run) in past {
            let under = place.map_or("No session", |(at, _)| &told.sessions[at].label);
            let mut row = self.past_row(run, is_open(run), under.to_owned(), now, page);
            if place.is_some() {
                row.sessions = under.to_owned();
            }
            kept |= row
                .items
                .iter()
                .any(|item| matches!(item.action, ListAction::KeepReady(_)));
            rows.push(row);
        }
        let closed = going.iter().filter(|run| !is_open(run)).count();
        let unread = self.runs.unread.as_ref();
        let places = rows.iter().enumerate();
        let places = places.map(|(at, row)| (row.id.clone(), at)).collect();
        let mut by_note: HashMap<_, Vec<_>> = HashMap::new();
        for (at, row) in rows.iter().enumerate() {
            if let Some(path) = self.note_of(row) {
                by_note.entry(path.to_owned()).or_default().push(at);
            }
        }
        Ledger {
            issues: self.issues.clone(),
            places,
            by_note,
            rows,
            runs_order: (closed > 1).then_some(if closed < going.len() {
                "open fight, then most recently closed"
            } else {
                "most recently closed first"
            }),
            runs_unread: unread.map(|fault| fault.list_words()),
            history_empty: history_empty.then_some("No ended fights yet."),
            played: kept,
        }
    }

    /// The path, the print and the text of each encounter and group.
    fn note_texts(&self) -> impl Iterator<Item = (&str, Option<Print>, &str)> {
        let templates = self.templates.iter().map(|t| (&*t.path, t.seen));
        let groups = self.groups.shared().iter();
        let groups = groups.map(|group| (&*group.path, self.groups.print(group.id)));
        templates
            .chain(groups)
            .map(|(path, print)| (path, print, self.notes_at(path)))
    }

    pub(super) fn notes_at(&self, path: &str) -> &str {
        self.previews
            .get(path)
            .map_or("", |preview| &*preview.notes)
    }

    /// The saved note that a row stands for. A draft has its own text.
    fn note_of<'a>(&'a self, row: &'a ListRow) -> Option<&'a str> {
        match &row.kind {
            RowKind::Ready { note, .. } | RowKind::Group { note, .. } => Some(&note.path),
            RowKind::Run { encounter, .. } | RowKind::Past { encounter, .. } => {
                encounter.as_deref()
            }
            RowKind::Draft { .. } | RowKind::Unread(_) => None,
        }
    }

    /// The creatures of an encounter and of its groups, or those of a group.
    fn creatures_of(&self, id: Uuid) -> String {
        let template = self.templates.first_with_id(id);
        let roster = template.and_then(|template| template.summary.as_ref());
        let members = roster.into_iter().flat_map(|roster| &roster.parts.members);
        let members = members.map(|member| member.name.clone());
        let groups = self.groups.of(Some(id)).chain(self.groups.by_id(id));
        let groups = groups.map(|group| group.member_summary());
        let all: Vec<_> = members
            .chain(groups.filter(|words| !words.is_empty()))
            .collect();
        all.join(", ")
    }

    /// The groups that can join, each rated as the fight rates it: only a side against the party
    /// adds XP.
    fn waves(&self, template: &Template) -> Vec<Wave> {
        let rating = template.difficulty.rating.as_ref();
        let sides = self.previews.get(&template.path).map(|p| &p.sides);
        let groups = self.groups.of(Some(template.id));
        groups
            .map(|group| {
                let rows = edit::group_rows(group);
                let mut plan = Plan {
                    sides: sides.cloned().unwrap_or_default(),
                    ..Plan::default()
                };
                plan.include_sides(&rows, &group.sides);
                let hard = self.difficulty(&rows, &plan.sides, None);
                // A character that joins the party changes its budget, which this rating keeps.
                let grows_party = |row: &Row| {
                    let entry = row.entry(&self.catalogue);
                    sides::encounter(&plan.sides, row.side_now("")) == Role::Party
                        && entry.and_then(crate::difficulty::character_level).is_some()
                };
                let known = hard.unknown == 0
                    && group.unavailable == 0
                    && !rows.is_empty()
                    && !rows.iter().any(grows_party);
                let xp = match hard.xp {
                    _ if !known => group.xp_in(&Sides::from_encounter(&plan.sides)).label(),
                    0 => String::new(),
                    xp => crate::difficulty::xp_words(xp),
                };
                Wave {
                    name: group.name.clone(),
                    detail: crate::design::joined([group.member_summary(), xp]),
                    after: rating
                        .filter(|_| known)
                        .map(|rating| rating.after(hard.xp).form()),
                }
            })
            .collect()
    }

    fn run_row(
        &self,
        run: &SavedRunInfo,
        open: bool,
        detail: Detail,
        now: Now,
        page: &Encounters,
    ) -> ListRow {
        let path = self.templates.of(run).map(|template| template.path.clone());
        let another = path
            .clone()
            .map(|path| another_fight(page, run.source, path));
        let target = run.target();
        let blocked = page.resume_blocked(&target, true);
        let delete = (!open).then(|| {
            item(
                DELETE_FIGHT,
                ListAction::Delete(target.clone()),
                now.loading
                    .or_else(|| target.duplicate_reason(page.saved_files())),
            )
        });
        let enter = if open {
            Some(ListAction::BackToRun)
        } else {
            blocked
                .is_none()
                .then(|| ListAction::Resume(target.clone()))
        };
        ListRow {
            id: run_row_id(&target),
            name: run.encounter.clone(),
            plain_name: None,
            detail,
            creatures: run.creatures.clone(),
            sessions: String::new(),
            under: "In progress".into(),
            enter,
            items: another.into_iter().chain(delete).collect(),
            kind: RowKind::Run {
                source: run.source,
                open: open.then(|| run.state_words(false)),
                encounter: path,
                blocked,
                target,
            },
        }
    }

    fn ready_row(
        &self,
        template: &Template,
        (going, open, kept): (bool, bool, bool),
        (planned, plans): (Option<String>, Vec<(String, Uuid)>),
        next: &[NextSession],
        page: &Encounters,
    ) -> ListRow {
        let path = &template.path;
        let note = Shown {
            path: path.clone(),
            id: template.id,
            group: false,
            name: template.name.clone(),
            print: template.seen,
        };
        let (reason, start_blocked) = match (open, going) {
            (true, _) => (
                Some("This fight is open."),
                Some("This fight is open. Choose Back to fight.".to_owned()),
            ),
            (_, true) => (
                Some("This fight is unfinished."),
                Some("This fight is unfinished. Resume it in In progress.".to_owned()),
            ),
            _ => (None, page.saved_blocked(template)),
        };
        let summary = template.summary.as_ref();
        let hard = &template.difficulty;
        let detail = summary.map(|roster| roster.words.clone());
        let detail = detail.filter(|words| !words.is_empty());
        let mut detail = detail.unwrap_or_else(|| "No participants yet".into());
        let context = hard.form().filter(|_| !going);
        let waves = self.waves(template);
        let context = match context {
            Some(rated) if !waves.is_empty() => format!("At the start: {rated}"),
            rated => rated.unwrap_or_else(|| detail.clone()),
        };
        match waves.as_slice() {
            [] => {}
            [wave] => detail.push_str(&format!(" · + {}", wave.name)),
            waves => detail.push_str(&format!(" · + {} groups", waves.len())),
        }
        let name = page.draft_label(template.id, &template.name, false, Some(path));
        let rating = hard.rating.as_ref().filter(|_| !going);
        let mut items = vec![
            item(
                START_FIGHT,
                ListAction::Run(path.clone()),
                start_blocked.as_deref(),
            ),
            item("Edit encounter", ListAction::Edit(path.clone()), None),
            item("Rename…", ListAction::Rename(note.clone()), None),
            item("Duplicate", ListAction::Duplicate(note.clone()), None),
        ];
        let free = |next: &&NextSession| plans.iter().all(|(_, id)| *id != next.id);
        items.extend(next.iter().filter(free).map(|next| {
            let plan = ListAction::Plan(ForPlan {
                encounter: template.id,
                path: template.path.clone(),
                name: template.name.clone(),
                session: next.id,
            });
            item(plan_in(next), plan, None)
        }));
        items.push(item(
            "Delete encounter",
            ListAction::Remove(note.clone()),
            kept.then_some(KEPT_BY_RUNS),
        ));
        ListRow {
            id: format!("encounter:{path}"),
            plain_name: (name != template.name).then(|| template.name.clone()),
            name,
            detail: Detail::Text(detail),
            creatures: self.creatures_of(template.id),
            sessions: String::new(),
            under: String::new(),
            enter: Some(ListAction::Edit(path.clone())),
            items,
            kind: RowKind::Ready {
                note,
                context,
                waves,
                budgets: rating.map(crate::difficulty::Rating::budget_line),
                xp: (!going && hard.unknown == 0 && (hard.xp > 0 || rating.is_some()))
                    .then(|| grouped_number(hard.xp)),
                difficulty: rating.map(|rating| rating.word.text()).or_else(|| {
                    let missing = hard.missing.as_ref().filter(|_| !going);
                    missing.map(crate::difficulty::Missing::short)
                }),
                reason,
                open,
                planned,
                plans: plans.into(),
            },
        }
    }

    fn group_rows(&self, rows: &mut Vec<ListRow>, page: &Encounters) {
        let any = self.groups.of(None);
        let own = self
            .templates
            .iter()
            .flat_map(|template| self.groups.of(Some(template.id)));
        let lost = |group: &RunGroup| group.encounter.is_some() && group.encounter_name.is_none();
        let orphans = self.groups.shared().iter().filter(|group| lost(group));
        for group in any.chain(own).chain(orphans) {
            let (owner, sides) = page.group_rules(group.encounter.filter(|_| !lost(group)));
            let under = match owner {
                Some(name) => format!("For {name}"),
                None if group.encounter.is_some() => "Encounter deleted".to_owned(),
                None => "For any encounter".to_owned(),
            };
            let path = &group.path;
            let note = Shown {
                path: path.clone(),
                id: group.id,
                group: true,
                name: group.name.clone(),
                print: self.groups.print(group.id),
            };
            let lost = match lost(group) {
                true => "Offered in no fight · ",
                false => "",
            };
            let warning = match (&group.problem, group.warnings.is_empty()) {
                (Some(_), _) => Some("Cannot join"),
                (None, false) => Some("Check members"),
                _ => None,
            };
            let faults = group.warnings.iter().map(|fault| {
                let packages = fault.kind == FaultKind::NotInPackages;
                (fault.text.clone(), fault.kind.tone(), packages)
            });
            let xp = group.xp_in(&sides);
            let problems = group.own_problems().into_iter().map(str::to_owned);
            let name = page.group_label(group);
            rows.push(ListRow {
                id: format!("group:{path}"),
                plain_name: (name != group.name).then(|| group.name.clone()),
                name,
                detail: Detail::Text(format!("{lost}{}", group.heading(xp))),
                creatures: group.member_summary(),
                sessions: String::new(),
                under,
                enter: Some(ListAction::OpenGroup(path.clone())),
                items: vec![
                    item("Edit group", ListAction::OpenGroup(path.clone()), None),
                    item("Duplicate", ListAction::Duplicate(note.clone()), None),
                    item("Delete group", ListAction::Remove(note.clone()), None),
                ],
                kind: RowKind::Group {
                    note,
                    xp: xp.total().map(grouped_number),
                    members: group.count_label(),
                    warning,
                    faults: faults.collect(),
                    problems: problems.collect(),
                },
            });
        }
    }

    fn past_row(
        &self,
        run: &SavedRunInfo,
        open: bool,
        under: String,
        now: Now,
        page: &Encounters,
    ) -> ListRow {
        let template = self.templates.of(run);
        let gone = if template.is_none() {
            " · Encounter deleted"
        } else {
            ""
        };
        let mut items = Vec::new();
        let encounter = template.map(|template| template.path.clone());
        if let (Some(template), Some(path)) = (template, &encounter) {
            items.push(another_fight(page, template.id, path.clone()));
            let mut edit = item("Edit encounter", ListAction::Edit(path.clone()), None);
            edit.key = None;
            items.push(edit);
            if !template.repeatable {
                items.push(item(
                    "Keep in Ready",
                    ListAction::KeepReady(template.id),
                    None,
                ));
            }
        }
        let target = run.target();
        let duplicate = target.duplicate_reason(page.saved_files());
        let closed = open.then_some("Close this fight before deleting its save.");
        items.push(item(
            DELETE_FIGHT,
            ListAction::Delete(target.clone()),
            closed.or(duplicate),
        ));
        ListRow {
            id: run_row_id(&target),
            name: run.encounter.clone(),
            plain_name: None,
            detail: match run.saved_at {
                Some(at) => Detail::Saved {
                    before: format!("{} · ", run.label),
                    at,
                    after: gone.into(),
                },
                None => Detail::Text(format!("{} · Date unknown{gone}", run.label)),
            },
            creatures: run.creatures.clone(),
            sessions: String::new(),
            under,
            enter: Some(ListAction::ReadHistory(run.path.clone())),
            items,
            kind: RowKind::Past {
                source: run.source,
                target,
                encounter,
                blocked: duplicate.or(now.start.filter(|_| !open)),
            },
        }
    }
}

/// Where the fight stands and when it was saved. Two fights of one name also tell their session.
fn run_detail(run: &SavedRunInfo, open: bool, twin: bool, told: &Told<'_>) -> Detail {
    let label = run.label.trim_end_matches('.');
    let mut parts: Vec<_> = label
        .split(" · ")
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect();
    if twin {
        let session = told.session_of(run);
        parts.extend(session.map(|(at, _)| told.sessions[at].label.clone()));
        let time = run.saved_at.map(splat_party::party::calendar_time);
        parts.push(time.unwrap_or_else(|| "Save time unknown".into()));
    } else if let Some(at) = run.saved_at {
        let mut parts = parts.into_iter();
        let before = parts
            .next()
            .map_or_else(|| "Saved ".to_owned(), |first| format!("{first} · Saved "));
        let after = parts.map(|part| format!(" · {part}")).collect();
        return Detail::Saved { before, at, after };
    } else if open {
        parts.push("Save time unknown".into());
    }
    Detail::Text(parts.join(" · "))
}

fn read_run(summary: FightSummary, rewards: Rewards) -> ReadRun {
    ReadRun {
        id: summary.id,
        rows: fight_lines(&summary),
        end_reason: summary.end_reason,
        log: summary.log,
        rewards,
    }
}

fn fight_lines(summary: &FightSummary) -> Vec<FightLine> {
    let muted = colors().muted;
    let number = design::or_unknown;
    let rows = summary.rows.iter().enumerate().map(|(at, row)| {
        let conditions: Vec<_> = row.conditions.iter().map(|c| c.words()).collect();
        let state = design::hp_word(row.hp, row.max_hp);
        let rest = [
            (summary.turn == Some(at)).then(|| ("Its turn".to_owned(), colors().text)),
            state.map(|(icon, word, color)| (format!("{icon}\u{a0}{word}"), color)),
            (!row.present).then(|| ("Absent".to_owned(), muted)),
            row.concentration
                .then(crate::encounter_run::view::concentration_mark),
            (!conditions.is_empty()).then(|| (conditions.join(", "), muted)),
        ];
        let hp = crate::combat_sync::fraction(number(row.hp), number(row.max_hp));
        FightLine {
            name: row.name.clone(),
            hp: format!("HP {hp}"),
            temp: (row.temporary_hp > 0).then(|| design::temp_hp_text(row.temporary_hp)),
            rest: rest.into_iter().flatten().collect(),
        }
    });
    rows.collect()
}
