//! The list: fights in progress, encounters ready to play, groups, and played fights.

use super::*;
use crate::encounter_run::{
    DeletedRun, FightSummary, RunTarget, SavedRunInfo, Standing, UnreadRunFile, WordsClock,
    grouped_number, saved_time,
};
use crate::file_batch::{FileAct, Print, Refusal};
use crate::timeline::{Book, SessionLink};
use splat_content::matching::NameList;
use splat_session_records::encounters::{PlanNames, PlannedIn};
use splat_session_records::rewards::Rewards;

/// The note a row was drawn from. An act on it takes only that file.
#[derive(Clone, Debug)]
pub struct Shown {
    pub path: String,
    id: Uuid,
    group: bool,
    name: String,
    print: Option<Print>,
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
    OpenGroup(String),
    Remove(Shown),
    Duplicate(Shown),
}

/// A command of a row, in its menu and by key.
#[derive(Clone)]
pub struct RowItem {
    pub words: &'static str,
    pub action: ListAction,
    pub key: Option<ItemKey>,
    pub blocked: Option<String>,
    pub removes: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ItemKey {
    Enter,
    Start,
}

fn item(words: &'static str, action: ListAction, blocked: Option<&str>) -> RowItem {
    let key = match words {
        _ if matches!(action, ListAction::StartDraft(_)) => Some(ItemKey::Start),
        START_FIGHT => Some(ItemKey::Start),
        "Resume" | "Edit group" | "Edit encounter" => Some(ItemKey::Enter),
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
    /// `run:`, `encounter:` or `group:`, then the path.
    pub id: String,
    pub name: String,
    /// The name alone, when `name` also shows the folder.
    plain_name: Option<String>,
    pub detail: String,
    /// The heading it stands under.
    pub under: String,
    pub enter: Option<ListAction>,
    pub items: Vec<RowItem>,
    pub kind: RowKind,
}

impl ListRow {
    pub fn start_blocked(&self) -> Option<String> {
        self.items
            .iter()
            .find(|item| item.key == Some(ItemKey::Start))?
            .blocked
            .clone()
    }
}

pub enum RowKind {
    Draft {
        id: Uuid,
        group: bool,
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
    },
    Group {
        note: Shown,
        xp: Option<String>,
        members: String,
        summary: String,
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

pub struct Ledger {
    pub issues: Vec<String>,
    /// Runs, unread run files, ready encounters, groups, then played fights.
    pub rows: Vec<ListRow>,
    pub runs_order: Option<&'static str>,
    pub runs_unread: Option<String>,
    pub history_empty: Option<&'static str>,
    /// A played encounter could be kept in Ready.
    pub played: bool,
    names: NameList,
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

    /// The rows whose names hold `words`, in list order.
    pub fn find(&self, words: &str) -> Vec<usize> {
        let words = words.trim().to_lowercase();
        if words.is_empty() {
            return (0..self.rows.len()).collect();
        }
        let shown = self.names.holding(&words);
        let mut found: Vec<_> = (0..shown.len()).filter_map(|at| shown.at(at)).collect();
        found.sort_unstable();
        found
    }

    pub fn row_of(&self, id: &str) -> Option<usize> {
        self.rows.iter().position(|row| row.id == id)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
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

pub enum Reveal {
    Note(Uuid, EncounterSection),
    Run(PathBuf),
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
    pub revision: Option<(Revision, u64, Revision)>,
}

/// All that a change of the list can come from.
#[derive(PartialEq, Eq)]
pub(super) struct LedgerInputs {
    snapshot: Option<Revision>,
    runs: Option<Revision>,
    open: Option<SavedRunInfo>,
    story: (Revision, u64, Revision),
    loading: bool,
    start_blocked: Option<&'static str>,
    clock: u64,
}

/// A played fight, read from its file.
pub struct ReadRun {
    pub id: Uuid,
    pub end_reason: String,
    pub rows: Vec<FinalRow>,
    pub log: Vec<String>,
    pub rewards: Rewards,
}

pub struct FinalRow {
    pub name: String,
    pub hp: String,
    pub temp: Option<String>,
    pub rest: Vec<(String, crate::design::Color)>,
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
}

/// What a row needs from outside: why a start or an edit cannot run now, and the clock.
#[derive(Clone, Copy)]
struct Now {
    start: Option<&'static str>,
    loading: Option<&'static str>,
    clock: u64,
}

const KEPT_BY_RUNS: &str = "Its saved fights keep it. Delete them first.";
const DELETE_FIGHT: &str = "Delete the saved fight";
const CHANGED: &str = "This encounter changed. Reload from disk before keeping it in Ready.";

impl Encounters {
    pub fn saved_runs(&self) -> SavedRuns {
        let live = self.run.as_ref();
        let live = live.and_then(crate::encounter_run::Run::live_info);
        self.saved_files().with_open(live)
    }

    /// Why the list cannot open another editor now.
    pub fn new_blocked(&self) -> Option<&'static str> {
        self.reading.busy().then_some(STILL_READING)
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

    pub fn list_body(&mut self, story: &Story<'_>) -> Body {
        if matches!(self.reveal, Some(Reveal::Note(..))) && self.reading.busy() {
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
            clock: self.ledger_clock.at(crate::hermetic::now()),
        };
        let revision = snapshot.revision;
        let inputs = story.revision.map(|story| LedgerInputs {
            snapshot: Some(revision),
            runs: Some(snapshot.runs.read.revision()),
            open: runs.open().cloned(),
            story,
            loading: now.loading.is_some(),
            start_blocked: now.start,
            clock: now.clock,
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
        let (ledger, until) = snapshot.ledger(&runs, story, &names, now, self);
        self.ledger_clock = WordsClock::new(now.clock, until);
        self.ledger.forget();
        Body::Ledger(Arc::clone(self.ledger.get_or(key, || Arc::new(ledger))))
    }

    pub fn preview(&self, path: &str) -> Option<&Preview> {
        self.snapshot.as_ref()?.previews.get(path)
    }

    /// The saved fight at `path`, when it still is the ended one that the row showed.
    pub fn read_fight(&self, target: &RunTarget, active: &Campaign) -> Result<ReadRun, String> {
        let saved = splat_campaign::encounter_run::read_saved(&target.path, active.id)?;
        let summary = splat_campaign::encounter_run::saved_summary(&saved);
        if !summary.ended || Some(summary.id) != target.id {
            return Err("This saved fight changed. Reload from disk.".into());
        }
        Ok(read_run(summary, Rewards::from_saved(&saved)))
    }

    fn is_open(&self, target: &RunTarget) -> bool {
        self.run.as_ref().and_then(|run| run.path()) == Some(&target.path)
    }

    pub(super) fn checked_run(
        &self,
        target: &RunTarget,
        active: &Campaign,
    ) -> Result<&SavedRunInfo, String> {
        let folder = self.run_directory(active);
        target.verify(self.saved_files(), folder.as_deref(), active.id)
    }

    /// The list does not follow the saves of the open fight: only another file is checked.
    fn go_on(
        &mut self,
        target: &RunTarget,
        active: &Campaign,
        act: fn(&mut Self, &Path, &Campaign),
    ) -> Result<(), String> {
        if !self.is_open(target) {
            self.checked_run(target, active)?;
        }
        act(self, &target.path, active);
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
            ListAction::Resume(target) => self.go_on(&target, active, Self::open_saved_run),
            ListAction::ContinueFight(target) => {
                self.go_on(&target, active, Self::continue_saved_run)
            }
            ListAction::ReadHistory(path) => {
                self.reveal = Some(Reveal::Run(path));
                Ok(())
            }
            ListAction::Delete(target) => self.delete_run(&target, active),
            ListAction::KeepReady(id) => self.keep_ready(id, active),
            ListAction::Remove(shown) => self.remove_note(shown, active),
            ListAction::Duplicate(shown) => self.duplicate(&shown, active),
        };
        if let Err(error) = done {
            self.fail(error);
        }
    }

    fn delete_run(&mut self, target: &RunTarget, active: &Campaign) -> Result<(), String> {
        if self.is_open(target) {
            return Err("Close this fight before deleting its save.".into());
        }
        let deleted = DeletedRun::delete(self.checked_run(target, active)?)?;
        self.read_runs_again(active);
        self.acts.done(
            format!("run:{}", target.path.display()),
            deleted.message(),
            format!("Undo delete run “{}”", deleted.encounter),
            move |world| {
                deleted.restore()?;
                if let Some(active) = world.active.clone() {
                    world.read_runs_again(&active);
                }
                Ok(())
            },
        );
        Ok(())
    }

    fn remove_note(&mut self, shown: Shown, active: &Campaign) -> Result<(), String> {
        let path = note_path(&active.path, &shown.path)?;
        let refused = || Refusal::Changed.words(&path);
        let print = shown.print.ok_or_else(refused)?;
        let act = FileAct::delete_seen(&path, &print)?;
        let noun = if shown.group { "group" } else { "encounter" };
        let name = &shown.name;
        let words = format!("Deleted {noun} “{name}”.");
        let undo = format!("Undo delete {noun} {name}");
        self.acts
            .done(format!("note:{}", shown.id), words, undo, move |world| {
                let back = |why: String| format!("The {noun} did not come back: {why}");
                world.can_come_back(shown.id, &shown.path).map_err(back)?;
                act.undo().map_err(back)?;
                world.read_after_write();
                Ok(())
            });
        self.read_after_write();
        Ok(())
    }

    /// Reads the campaign, and names the file that has the id or the path of a deleted note now.
    fn can_come_back(&mut self, id: Uuid, path: &str) -> Result<(), String> {
        let (campaign, catalogue) = self.read_now()?;
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
        let files = disk::Files::new(&campaign.path, snapshot)?;
        if let Some(file) = files.claiming(id).first() {
            return Err(format!("{file} has its id now."));
        }
        let mut notes = catalogue.entries.values().filter(|e| e.private);
        if notes.any(|e| e.entry.path == path) {
            return Err(format!("{path} is another note now."));
        }
        Ok(())
    }

    fn duplicate(&mut self, shown: &Shown, active: &Campaign) -> Result<(), String> {
        let snapshot = self.snapshot.as_ref().ok_or(STILL_READING)?;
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
        let folder = folder.new_note_directory(active)?;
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
        let (id, copy) = crate::content_workspace::fresh_copy(&text, &source, &name)?;
        #[allow(clippy::disallowed_methods, reason = "creates a note in a free file")]
        let wrote = splat_content_ui::file_act::save_entry(&active.path, &path, None, &copy)?.1;
        let act = wrote.into_act();
        let words = format!("Made “{name}” from “{}”.", source.name);
        let words = match left {
            0 => words,
            1 => format!("{words} One group stayed with the original."),
            n => format!("{words} {n} groups stayed with the original."),
        };
        let noun = if group { "group" } else { "encounter" };
        let undo = format!("Undo copy {noun} {name}");
        self.read_after_write();
        self.edit_file(&path, group, active)?;
        self.focus_name = true;
        self.acts
            .done(format!("note:{id}"), words, undo, move |world| {
                world.unmake(id, &name, || act.undo())
            });
        Ok(())
    }

    /// Takes back the file of an act that made it, or puts it there again. The file stays while it
    /// has other work.
    fn unmake(
        &mut self,
        id: Uuid,
        name: &str,
        step: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        let open = self.open.id() == Some(id);
        if self.has_draft(id) {
            return Err(creature::unsaved(name));
        }
        if self.saved_runs().any_of(id) {
            return Err(format!("{name} stays. {KEPT_BY_RUNS}"));
        }
        step()?;
        if open {
            self.leave();
        }
        self.read_after_write();
        Ok(())
    }

    /// Makes an encounter with only the party and a name, and gives the link to it. The open
    /// editor keeps its work.
    pub fn make_named(&mut self, name: &str) -> Result<String, String> {
        let (campaign, _) = self.read_now()?;
        let snapshot = self.snapshot.as_mut().ok_or(STILL_READING)?;
        let taken = |known: &NameIndex| known.taken(name, Uuid::nil());
        if taken(&snapshot.encounter_names) || taken(&snapshot.group_names) {
            return Err(format!(
                "An encounter or a group is named {name}. Choose it, or type another name."
            ));
        }
        let mut made = Encounter::for_party(snapshot);
        name.clone_into(&mut made.name);
        if let Some(fault) = made.fault(snapshot) {
            return Err(fault.words);
        }
        let mut act = made.save(&campaign, snapshot)?;
        snapshot.put_saved(&made)?;
        self.asks.push(Ask::CampaignWritten);
        let link = splat_session_records::encounters::file_link(&made.path, &made.name);
        let (id, name, path) = (made.id, name.to_owned(), made.path.clone());
        self.acts.swap(
            format!("note:{id}"),
            format!("Made the encounter “{name}”."),
            format!("Undo create {name}"),
            move |world| {
                if act.files().iter().all(|file| file.after.is_none()) {
                    let back = |why| format!("The encounter did not come back: {why}");
                    world.can_come_back(id, &path).map_err(back)?;
                }
                world.unmake(id, &name, || act.swap())
            },
        );
        link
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
        let act = draft.save(active, snapshot)?;
        let name = draft.name.clone();
        let words = format!("Kept “{name}” in Ready.");
        let undo = format!("Undo change to Ready status for {name}");
        self.acts
            .done(format!("note:{id}"), words, undo, move |world| {
                act.undo()?;
                world.read_after_write();
                Ok(())
            });
        self.read_after_write();
        Ok(())
    }
}

impl Open {
    fn list_row(&self, id: Uuid, start: Option<Start>) -> ListRow {
        let group = self.group.is_some();
        let name = self.title().expect("an editor").1;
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
        } else if changes().any(|d| d.change.is_some()) || matches!(self.saved, Some(Err(_))) {
            "Draft · File changed"
        } else {
            "Draft"
        };
        let mut items = vec![item("Resume", ListAction::Draft(id), None)];
        if let Some(start) = start {
            let mut action = item(start.word, ListAction::StartDraft(id), None);
            action.blocked = start.blocked().map(str::to_owned);
            items.push(action);
        }
        ListRow {
            id: format!("draft:{id}"),
            name: if name.trim().is_empty() {
                "Untitled".into()
            } else {
                name
            },
            plain_name: None,
            detail: detail.into(),
            under: String::new(),
            enter: Some(ListAction::Draft(id)),
            items,
            kind: RowKind::Draft { id, group },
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
    ) -> (Ledger, Option<u64>) {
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
        let open = runs.open();
        let is_open = |run: &SavedRunInfo| open.is_some_and(|open| open.covers(run));
        let on_disk = runs
            .rows()
            .filter(|run| open.is_none_or(|open| !open.covers(run)));
        let (going, ended): (Vec<_>, Vec<_>) = open
            .into_iter()
            .chain(on_disk)
            .partition(|run| run.standing == Standing::Unfinished);
        let mut until: Option<u64> = None;
        let mut soonest = |(words, at): (String, Option<u64>)| {
            until = until.into_iter().chain(at).min();
            words
        };
        let mut twins: HashMap<&str, usize> = HashMap::new();
        for run in &going {
            *twins.entry(&run.encounter).or_default() += 1;
        }
        let mut rows: Vec<_> = going
            .iter()
            .map(|run| {
                let twin = twins[&*run.encounter] > 1;
                let detail = soonest(run_detail(run, is_open(run), twin, &told, now.clock));
                self.run_row(run, is_open(run), detail, now, page)
            })
            .collect();
        rows.extend(self.runs.unread_files.values().map(|file| ListRow {
            id: format!("unread:{}", file.path.display()),
            name: file.name.to_string(),
            plain_name: None,
            detail: String::new(),
            under: String::new(),
            enter: None,
            items: Vec::new(),
            kind: RowKind::Unread(file.clone()),
        }));
        for template in self.templates.iter() {
            if in_ready(template, runs) {
                let going = runs.unfinished_of(template.id).is_some();
                let open = open.is_some_and(|run| run.source == template.id) && going;
                let plans =
                    story
                        .planned
                        .links_of(template.id, &template.name, &template.path, names);
                let kept = runs.any_of(template.id);
                rows.push(self.ready_row(template, (going, open, kept), plans, page));
            }
        }
        self.group_rows(&mut rows);
        let waiting = &page.waiting;
        if !waiting.is_empty() {
            let owned: HashSet<_> = waiting.values().flat_map(Open::owned_edits).collect();
            rows.retain(|row| match &row.kind {
                RowKind::Ready { note, .. } | RowKind::Group { note, .. } => {
                    !waiting.contains_key(&note.id) && !owned.contains(&note.id)
                }
                _ => true,
            });
            rows.splice(
                0..0,
                waiting
                    .iter()
                    .map(|(&id, open)| open.list_row(id, page.start_of(open, runs))),
            );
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
            let row = self.past_row(run, is_open(run), under.to_owned(), &mut soonest, now, page);
            kept |= row
                .items
                .iter()
                .any(|item| matches!(item.action, ListAction::KeepReady(_)));
            rows.push(row);
        }
        let closed = going.iter().filter(|run| !is_open(run)).count();
        let unread = self.runs.unread.as_ref();
        let names = rows
            .iter()
            .map(|row| row.plain_name.as_ref().unwrap_or(&row.name).as_str());
        let ledger = Ledger {
            issues: self.issues.clone(),
            names: NameList::new(names),
            rows,
            runs_order: (closed > 1).then_some(if closed < going.len() {
                "open fight, then most recently closed"
            } else {
                "most recently closed first"
            }),
            runs_unread: unread.map(|fault| fault.list_words(false)),
            history_empty: history_empty.then_some("No ended fights yet."),
            played: kept,
        };
        (ledger, until)
    }

    fn run_row(
        &self,
        run: &SavedRunInfo,
        open: bool,
        detail: String,
        now: Now,
        page: &Encounters,
    ) -> ListRow {
        let path = self.templates.of(run).map(|template| template.path.clone());
        let another = path
            .clone()
            .map(|path| another_fight(page, run.source, path));
        let target = run.target();
        let blocked = page.resume_blocked(&target);
        let delete = (!open).then(|| {
            item(
                DELETE_FIGHT,
                ListAction::Delete(target.clone()),
                now.loading,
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
            id: format!("run:{}", run.path.display()),
            name: run.encounter.clone(),
            plain_name: None,
            detail,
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

    /// The name of an encounter, with its folder when another one has the same name.
    fn template_label(&self, row: &Template) -> Option<String> {
        let same = self.templates.named_count(&row.name) > 1;
        same.then(|| plan::label_with_file(&row.name, &row.path))
    }

    fn ready_row(
        &self,
        template: &Template,
        (going, open, kept): (bool, bool, bool),
        (planned, plans): (Option<String>, Vec<(String, Uuid)>),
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
        let detail = detail.unwrap_or_else(|| "No participants yet".into());
        let label = self.template_label(template);
        let rating = hard.rating.as_ref().filter(|_| !going);
        let items = vec![
            item(
                START_FIGHT,
                ListAction::Run(path.clone()),
                start_blocked.as_deref(),
            ),
            item("Edit encounter", ListAction::Edit(path.clone()), None),
            item("Duplicate", ListAction::Duplicate(note.clone()), None),
            item(
                "Delete encounter",
                ListAction::Remove(note.clone()),
                kept.then_some(KEPT_BY_RUNS),
            ),
        ];
        ListRow {
            id: format!("encounter:{path}"),
            plain_name: label.as_ref().map(|_| template.name.clone()),
            name: label.unwrap_or_else(|| template.name.clone()),
            detail: detail.clone(),
            under: String::new(),
            enter: Some(ListAction::Edit(path.clone())),
            items,
            kind: RowKind::Ready {
                note,
                context: hard.form().filter(|_| !going).unwrap_or(detail),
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

    fn group_rows(&self, rows: &mut Vec<ListRow>) {
        let any = self.groups.of(None);
        let any = any.map(|group| (group, "For any encounter".to_owned()));
        let own = self.templates.iter().flat_map(|template| {
            let groups = self.groups.of(Some(template.id));
            groups.map(move |group| {
                let label = self.template_label(template);
                let name = label.as_deref().unwrap_or(&template.name);
                (group, format!("For {name}"))
            })
        });
        let lost = |group: &RunGroup| group.encounter.is_some() && group.encounter_name.is_none();
        let orphans = self.groups.shared().iter().filter(|group| lost(group));
        let orphans = orphans.map(|group| (group, "Encounter deleted".to_owned()));
        for (group, under) in any.chain(own).chain(orphans) {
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
            let known = group.xp_unknown.is_empty();
            let problems = group.own_problems().into_iter().map(str::to_owned);
            rows.push(ListRow {
                id: format!("group:{path}"),
                name: group.name.clone(),
                plain_name: None,
                detail: format!("{lost}{}", group.heading()),
                under,
                enter: Some(ListAction::OpenGroup(path.clone())),
                items: vec![
                    item("Edit group", ListAction::OpenGroup(path.clone()), None),
                    item("Duplicate", ListAction::Duplicate(note.clone()), None),
                    item("Delete group", ListAction::Remove(note.clone()), None),
                ],
                kind: RowKind::Group {
                    note,
                    xp: known.then(|| grouped_number(group.xp)),
                    members: group.count_label(),
                    summary: group.member_summary(),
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
        soonest: &mut impl FnMut((String, Option<u64>)) -> String,
        now: Now,
        page: &Encounters,
    ) -> ListRow {
        let template = self.templates.of(run);
        let when = run.saved_at.map(|at| saved_time(at, now.clock));
        let when = soonest(when.unwrap_or_else(|| ("Date unknown".into(), None)));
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
        let closed = open.then_some("Close this fight before deleting its save.");
        items.push(item(DELETE_FIGHT, ListAction::Delete(run.target()), closed));
        ListRow {
            id: format!("run:{}", run.path.display()),
            name: run.encounter.clone(),
            plain_name: None,
            detail: format!("{} · {when}{gone}", run.label),
            under,
            enter: Some(ListAction::ReadHistory(run.path.clone())),
            items,
            kind: RowKind::Past {
                source: run.source,
                target: run.target(),
                encounter,
                blocked: now.start.filter(|_| !open),
            },
        }
    }
}

/// Where the fight stands and when it was saved. Two fights of one name also tell their session.
fn run_detail(
    run: &SavedRunInfo,
    open: bool,
    twin: bool,
    told: &Told<'_>,
    now: u64,
) -> (String, Option<u64>) {
    let label = if open {
        ""
    } else {
        run.label.trim_end_matches('.')
    };
    let mut parts: Vec<_> = label
        .split(" · ")
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect();
    let mut until = None;
    if twin {
        let session = told.session_of(run);
        parts.extend(session.map(|(at, _)| told.sessions[at].label.clone()));
        let time = run.saved_at.map(splat_party::party::calendar_time);
        parts.push(time.unwrap_or_else(|| "Save time unknown".into()));
    } else if let Some(at) = run.saved_at {
        let (words, changes) = saved_time(at, now);
        parts.insert(usize::from(!parts.is_empty()), format!("Saved {words}"));
        until = changes;
    } else if open {
        parts.push("Save time unknown".into());
    }
    (parts.join(" · "), until)
}

fn read_run(summary: FightSummary, rewards: Rewards) -> ReadRun {
    let muted = colors().muted;
    let number = |n: Option<i64>| n.map_or_else(|| "?".to_owned(), |n| n.to_string());
    let rows = summary.rows.iter().map(|row| {
        let conditions: Vec<_> = row.conditions.iter().map(|c| c.words()).collect();
        let state = design::hp_word(row.hp, row.max_hp);
        let rest = [
            state.map(|(icon, word, color)| (format!("{icon}\u{a0}{word}"), color)),
            (!row.present).then(|| ("Absent".to_owned(), muted)),
            row.concentration
                .then(crate::encounter_run::view::concentration_mark),
            (!conditions.is_empty()).then(|| (conditions.join(", "), muted)),
        ];
        let hp = crate::combat_sync::fraction(number(row.hp), number(row.max_hp));
        FinalRow {
            name: row.name.clone(),
            hp: format!("HP {hp}"),
            temp: (row.temporary_hp > 0).then(|| design::temp_hp_text(row.temporary_hp)),
            rest: rest.into_iter().flatten().collect(),
        }
    });
    ReadRun {
        id: summary.id,
        end_reason: summary.end_reason.clone(),
        rows: rows.collect(),
        log: summary.log.clone(),
        rewards,
    }
}
