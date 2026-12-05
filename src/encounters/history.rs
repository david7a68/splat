//! What the Encounters page shows where: what is in play, what is ready, and what has happened.
//! An encounter with an unfinished run leaves Ready until it ends, and one with an ended run is
//! retired: it leaves Ready and stays reachable from its runs in History. Keep in Ready
//! (`repeatable`) keeps it in Ready through both.
//! Nothing is written to the encounter note. The story's sessions come from the timeline.
#![warn(deprecated)] // Its parent allows old message functions; this file does not.
use crate::{
    encounter_run::{SavedRunInfo, Standing},
    timeline::{RunEvents, SessionLink},
};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use uuid::Uuid;

pub use splat_session_records::encounters::{Roster, Template, Templates};

pub(super) struct ReadyRow<'a> {
    pub template: &'a Template,
    /// A run of it has not ended, so Start fight is blocked in Ready.
    pub unfinished_run: bool,
}

pub(super) struct PastRun<'a> {
    pub run: &'a SavedRunInfo,
    /// The encounter to run again or edit, if it is still there.
    pub template: Option<&'a Template>,
}

/// Ended runs under one heading.
pub(super) struct PastSession<'a> {
    pub label: &'a str,
    pub runs: Rows<PastRun<'a>>,
}

/// Rows of the ledger as `arrange` made them (issue #1048). Only `arrange` adds to them, and
/// their one walk counts each row (`walks::rows_walked`): a search of them for each row of
/// another list shows in the count.
pub(super) struct Rows<T>(Vec<T>);

impl<T> Default for Rows<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T> Rows<T> {
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Each row, in order: a walk, and each row it passes is counted.
    pub fn iter(&self) -> impl Iterator<Item = &T> + '_ {
        self.0
            .iter()
            .inspect(|_| splat_session_records::walks::walked(1))
    }

    fn push(&mut self, row: T) {
        self.0.push(row);
    }
}

impl<T> FromIterator<T> for Rows<T> {
    fn from_iter<I: IntoIterator<Item = T>>(rows: I) -> Self {
        Self(rows.into_iter().collect())
    }
}

impl<'r, T> IntoIterator for &'r Rows<T> {
    type Item = &'r T;
    type IntoIter = Box<dyn Iterator<Item = &'r T> + 'r>;
    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}

/// One row by its place: no walk.
impl<T> std::ops::Index<usize> for Rows<T> {
    type Output = T;
    fn index(&self, at: usize) -> &T {
        &self.0[at]
    }
}

#[derive(Default)]
pub(super) struct Arranged<'a> {
    /// Unfinished runs, with the open one first. Ended runs always stay in History.
    pub in_progress: Rows<&'a SavedRunInfo>,
    /// The open run leads `in_progress`; the rows after it are in `Run::list`'s order, the
    /// run closed last first.
    pub open_first: bool,
    pub ready: Rows<ReadyRow<'a>>,
    pub history: Rows<PastSession<'a>>,
    pub unreadable: Rows<&'a SavedRunInfo>,
    /// The run list could not be read, and why: the lists say so, never that they are empty
    /// (AB1, R41).
    pub runs_unread: Option<&'a crate::encounter_run::RunFolderFault>,
}

impl Arranged<'_> {
    /// Q-o, round 30 G181: the order of the In progress rows, in the words its heading says.
    /// This is the only place that words it, from the rows as arranged. The words are about
    /// closed rows: none below two; with the open run first, they say so.
    pub fn in_progress_order(&self) -> Option<&'static str> {
        let closed = self.in_progress.len() - usize::from(self.open_first);
        match (closed >= 2, self.open_first) {
            (false, _) => None,
            (true, false) => Some("last closed first"),
            (true, true) => Some("open run first, then last closed first"),
        }
    }
    pub fn ended_count(&self) -> usize {
        self.history
            .0
            .iter()
            .map(|session| session.runs.len())
            .sum()
    }
}

const NO_SESSION: &str = "No session";

/// The story as the ledger reads it: each run's events (`RunEvents`), and the sessions in their
/// order and by id (the first link of each), made once for each ledger build (issue #1048).
pub(super) struct Told<'a> {
    pub events: RunEvents<'a>,
    pub sessions: &'a [SessionLink],
    by_id: HashMap<Uuid, &'a SessionLink>,
}

impl<'a> Told<'a> {
    pub fn new(events: RunEvents<'a>, sessions: &'a [SessionLink]) -> Self {
        let mut by_id = HashMap::new();
        for link in sessions {
            by_id.entry(link.id).or_insert(link);
        }
        Self {
            events,
            sessions,
            by_id,
        }
    }

    pub fn session(&self, id: Uuid) -> Option<&'a SessionLink> {
        self.by_id.get(&id).copied()
    }

    /// The session of the first event that records `run`, if that event names one that exists.
    pub fn session_of(&self, run: &SavedRunInfo) -> Option<&'a SessionLink> {
        let (_, event) = self.events.of_run(run.id?).next()?;
        self.session(event.session?)
    }
}

/// `runs` is the list on disk, newest first. `open` is the open run as it is now. It replaces
/// its own file's row, and it may have no file in the list yet.
pub(super) fn arrange<'a>(
    templates: &'a Templates,
    runs: impl IntoIterator<Item = &'a SavedRunInfo>,
    open: Option<&'a SavedRunInfo>,
    told: &Told<'a>,
) -> Arranged<'a> {
    // The open run stands over its own row: its id, or its file (`runs::covers`).
    let on_disk = runs
        .into_iter()
        .filter(|run| open.is_none_or(|open| !super::runs::covers(open, run)));
    let mut page = Arranged::default();
    if let Some(open) = open.filter(|run| run.standing == Standing::Unfinished) {
        page.in_progress.push(open);
    }
    page.open_first = !page.in_progress.is_empty();
    let mut unfinished = BTreeSet::new();
    if let Some(open) = open
        && open.standing == Standing::Unfinished
        && let Some(template) = templates.of(open)
    {
        unfinished.insert(template.id);
    }
    let mut past = Vec::new();
    past.extend(
        open.filter(|run| run.standing == Standing::Ended)
            .map(|run| PastRun {
                run,
                template: templates.of(run),
            }),
    );
    for run in on_disk {
        let template = templates.of(run);
        match run.standing {
            Standing::Unreadable => page.unreadable.push(run),
            Standing::Unfinished => {
                page.in_progress.push(run);
                unfinished.extend(template.map(|template| template.id));
            }
            Standing::Ended => {
                past.push(PastRun { run, template });
            }
        }
    }
    // A retired encounter: one with an ended run (CONTEXT.md).
    let played: BTreeSet<Uuid> = past
        .iter()
        .filter_map(|past| past.template.map(|template| template.id))
        .collect();
    page.ready = templates
        .iter()
        .filter(|template| {
            template.repeatable
                || !(unfinished.contains(&template.id) || played.contains(&template.id))
        })
        .map(|template| ReadyRow {
            template,
            unfinished_run: unfinished.contains(&template.id),
        })
        .collect();
    page.history = by_session(past, told);
    page
}

/// Sessions newest first, and in each one the latest event first. The rest go last, newest
/// first: a run with no event, an event with no session, or a session whose note is gone.
fn by_session<'a>(past: Vec<PastRun<'a>>, told: &Told<'a>) -> Rows<PastSession<'a>> {
    // Each run's place: its last event that names a session that exists. Two files can hold
    // one run id (a sync conflict's copy): the Timeline is asked once for each id.
    let mut places: HashMap<Uuid, Option<(Uuid, usize)>> = HashMap::new();
    let mut place = |run: &SavedRunInfo| {
        let id = run.id?;
        *places.entry(id).or_insert_with(|| {
            told.events.of_run(id).rev().find_map(|(index, event)| {
                let session = event.session.filter(|id| told.session(*id).is_some())?;
                Some((session, index))
            })
        })
    };
    let mut placed: BTreeMap<Uuid, Vec<(usize, PastRun<'a>)>> = BTreeMap::new();
    let mut rest = Vec::new();
    for run in past {
        match place(run.run) {
            Some((session, index)) => placed.entry(session).or_default().push((index, run)),
            None => rest.push(run),
        }
    }
    let mut history = Rows::default();
    for link in told.sessions {
        if let Some(mut runs) = placed.remove(&link.id) {
            runs.sort_by_key(|(index, _)| std::cmp::Reverse(*index));
            history.push(PastSession {
                label: &link.label,
                runs: runs.into_iter().map(|(_, run)| run).collect(),
            });
        }
    }
    if !rest.is_empty() {
        history.push(PastSession {
            label: NO_SESSION,
            runs: rest.into_iter().collect(),
        });
    }
    history
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::{Book, Event, Kind};

    /// No story: no events, no sessions.
    fn no_story() -> Told<'static> {
        Told::new(Box::leak(Box::<Book>::default()).run_events(), &[])
    }
    use std::path::PathBuf;

    fn template(name: &str) -> Template {
        Template {
            path: format!("Encounters/{name}.md"),
            id: Uuid::new_v4(),
            name: name.into(),
            summary: None,
            difficulty: Default::default(),
            repeatable: false,
            seen: None,
        }
    }
    fn run(from: &Template, standing: Standing) -> SavedRunInfo {
        SavedRunInfo {
            source: Some(from.id),
            ..old_run(&from.name, standing)
        }
    }
    /// A save from before runs recorded their encounter.
    fn old_run(name: &str, standing: Standing) -> SavedRunInfo {
        // Each run has its own file, named by its id, as `Run::configure_storage` names it.
        let id = Uuid::new_v4();
        SavedRunInfo {
            path: PathBuf::from(format!("{name}/{id}.json")),
            id: Some(id),
            source: None,
            encounter: name.into(),
            label: String::new(),
            standing,
            setup: false,
            saved_at: None,
            unsent: Vec::new(),
            seen: None,
        }
    }
    fn event(run: &SavedRunInfo, session: Option<Uuid>) -> Event {
        Event {
            id: Uuid::new_v4().to_string(),
            kind: Kind::Encounter,
            title: String::new(),
            duration: String::new(),
            place: String::new(),
            notes: String::new(),
            result: String::new(),
            session,
            run: run.id,
            marker: String::new(),
            restores: false,
            continued_in: None,
            played_order: 0,
            checks_table: None,
            checks: Vec::new(),
            within: None,
            extra: Default::default(),
        }
    }
    fn link(label: &str) -> SessionLink {
        SessionLink {
            id: Uuid::new_v4(),
            label: label.into(),
            mentions: Vec::new(),
        }
    }
    fn ready_names<'a>(page: &'a Arranged<'a>) -> Vec<&'a str> {
        page.ready
            .iter()
            .map(|row| row.template.name.as_str())
            .collect()
    }

    #[test]
    fn recovery_copies_keep_their_encounter_without_guessing_between_duplicates() {
        let mut templates = Templates::new(vec![template("Bridge")]);
        let saved = old_run("Bridge · saved 03:00:00 (2)", Standing::Unfinished);
        assert_eq!(templates.of(&saved).unwrap().id, templates[0].id);
        let mut second = template("Bridge");
        second.path = "Encounters/Bridge 2.md".into();
        templates.put(second);
        assert!(templates.of(&saved).is_none());
        let mut saved = saved;
        saved.source = Some(templates[1].id);
        assert_eq!(templates.of(&saved).unwrap().id, templates[1].id);
    }

    /// T6: a played encounter is retired (CONTEXT.md): it leaves Ready, and History keeps its
    /// run. Keep in Ready brings it back.
    #[test]
    fn an_ended_run_retires_its_encounter_unless_it_is_kept_in_ready() {
        let mut templates = Templates::new(vec![template("Bridge"), template("Mill")]);
        let runs = [run(&templates[0], Standing::Ended)];
        let page = arrange(&templates, &runs, None, &no_story());
        assert_eq!(
            ready_names(&page),
            ["Mill"],
            "a played encounter is retired"
        );
        assert_eq!(page.ended_count(), 1);
        assert!(
            page.history[0].runs[0].template.is_some(),
            "History keeps it"
        );
        let mut kept = template("Bridge");
        (kept.id, kept.path) = (templates[0].id, templates[0].path.clone());
        kept.repeatable = true;
        templates.put(kept);
        let page = arrange(&templates, &runs, None, &no_story());
        assert_eq!(
            ready_names(&page),
            ["Bridge", "Mill"],
            "Keep in Ready brings it back"
        );
    }

    #[test]
    fn an_unfinished_run_appears_only_in_progress() {
        let templates = Templates::new(vec![template("Bridge")]);
        let runs = [run(&templates[0], Standing::Unfinished)];
        let page = arrange(&templates, &runs, None, &no_story());
        assert_eq!(page.in_progress.len(), 1);
        assert!(page.ready.is_empty());
    }

    #[test]
    fn a_repeatable_encounter_stays_ready() {
        let mut road = template("Road");
        road.repeatable = true;
        let templates = Templates::new(vec![road]);
        let runs = [run(&templates[0], Standing::Unfinished)];
        let page = arrange(&templates, &runs, None, &no_story());
        assert_eq!(ready_names(&page), ["Road"]);
        assert!(
            page.ready[0].unfinished_run,
            "starting again must be blocked"
        );
        assert_eq!(page.in_progress.len(), 1);
    }

    /// A new run is in no list yet. An ending, and its undo, show before the run closes.
    #[test]
    fn the_open_run_counts_as_it_is_now_and_not_as_its_file_says() {
        let templates = Templates::new(vec![template("Bridge")]);
        let saved = run(&templates[0], Standing::Ended);

        let mut live = run(&templates[0], Standing::Unfinished);
        live.id = saved.id;
        live.path = saved.path.clone();
        let runs = [saved];
        let page = arrange(&templates, &runs, Some(&live), &no_story());
        assert!(page.ready.is_empty(), "undo restores the unfinished run");
        assert_eq!(page.ended_count(), 0);
        assert_eq!(page.in_progress.len(), 1, "one row, not two");

        let brand_new = run(&templates[0], Standing::Ended);
        let page = arrange(&templates, &[], Some(&brand_new), &no_story());
        assert!(page.ready.is_empty(), "it ended while open: it is retired");
        assert!(page.in_progress.is_empty());
        assert_eq!(page.ended_count(), 1);
        assert_eq!(page.history[0].runs[0].run.id, brand_new.id);

        let other = [run(&templates[0], Standing::Unfinished)];
        let page = arrange(&templates, &other, Some(&brand_new), &no_story());
        assert!(page.ready.is_empty(), "another run is still unfinished");
        assert_eq!(page.in_progress[0].id, other[0].id);
        assert_eq!(page.ended_count(), 1);

        // #955 R7: the open run stands over the row of its own file, read as its fight, and over
        // no other. Another fight a sync put at its file stays listed until Replace (which is
        // news to the list, and its read finds the open run there), and a second file with the
        // run's id (a conflict copy) stays listed, with the listing's words for it.
        let mut there_before = run(&templates[0], Standing::Unfinished);
        there_before.path = live.path.clone();
        let mut copy = live.clone();
        copy.path = live.path.with_file_name("copy.json");
        let on_disk = [there_before.clone(), copy.clone()];
        let page = arrange(&templates, &on_disk, Some(&live), &no_story());
        let ids = |page: &Arranged<'_>| {
            let mut ids: Vec<_> = page
                .in_progress
                .iter()
                .map(|run| (run.id, run.path.clone()))
                .collect();
            ids.sort();
            ids
        };
        let mut all = vec![
            (live.id, live.path.clone()),
            (there_before.id, there_before.path.clone()),
            (copy.id, copy.path.clone()),
        ];
        all.sort();
        assert_eq!(
            ids(&page),
            all,
            "the other fight at its file and the conflict copy stay listed"
        );
        let mut own = live.clone();
        own.standing = Standing::Ended;
        let own = [own];
        let page = arrange(&templates, &own, Some(&live), &no_story());
        assert_eq!(
            ids(&page),
            [(live.id, live.path.clone())],
            "the row of its own file is the open run's"
        );

        // Q-o (round 30 G181, review F1): the heading's order words follow the rows as
        // arranged. Close B, then A, and open B again: B leads as the open run, so
        // "last closed first" would be false.
        let [a, b, c] = std::array::from_fn(|_| run(&templates[0], Standing::Unfinished));
        let on_disk = [a.clone(), b.clone()];
        let page = arrange(&templates, &on_disk, None, &no_story());
        assert_eq!(page.in_progress_order(), Some("last closed first"));
        let page = arrange(&templates, &on_disk, Some(&b), &no_story());
        assert_eq!(page.in_progress[0].id, b.id, "the open run leads");
        assert_eq!(
            page.in_progress_order(),
            None,
            "one closed row after the open run has no order"
        );
        let on_disk = [a.clone(), b.clone(), c];
        let page = arrange(&templates, &on_disk, Some(&b), &no_story());
        assert_eq!(page.in_progress.len(), 3);
        assert_eq!(
            page.in_progress_order(),
            Some("open run first, then last closed first")
        );
        let one = [a];
        let page = arrange(&templates, &one, None, &no_story());
        assert_eq!(page.in_progress_order(), None, "one row has no order");
    }

    #[test]
    fn an_old_save_matches_by_name_only_when_one_encounter_has_it() {
        let single = Templates::new(vec![template("Bridge")]);
        let runs = [old_run("Bridge", Standing::Unfinished)];
        let page = arrange(&single, &runs, None, &no_story());
        assert!(ready_names(&page).is_empty());
        assert!(single.of(page.in_progress[0]).is_some());

        let twins = Templates::new(vec![template("New encounter"), template("New encounter")]);
        let runs = [old_run("New encounter", Standing::Unfinished)];
        let page = arrange(&twins, &runs, None, &no_story());
        assert_eq!(page.ready.len(), 2, "a shared name proves nothing");
        assert!(twins.of(page.in_progress[0]).is_none());
    }

    #[test]
    fn a_run_whose_encounter_is_gone_does_not_borrow_another_by_name() {
        let gone = template("Bridge");
        let templates = Templates::new(vec![template("Bridge")]);
        let runs = [run(&gone, Standing::Ended)];
        let page = arrange(&templates, &runs, None, &no_story());
        assert_eq!(ready_names(&page), ["Bridge"]);
        assert!(page.history[0].runs[0].template.is_none());
    }

    #[test]
    fn unreadable_runs_stand_apart() {
        let runs = [SavedRunInfo {
            id: None,
            ..old_run("", Standing::Unreadable)
        }];
        let none = Templates::default();
        let page = arrange(&none, &runs, None, &no_story());
        assert_eq!(page.unreadable.len(), 1);
        assert!(page.in_progress.is_empty());
        assert_eq!(page.ended_count(), 0);
    }

    #[test]
    fn history_follows_the_sessions_and_the_order_of_their_events() {
        let t = template("Bridge");
        let [first, second, later, no_event, no_session, lost_note] =
            std::array::from_fn(|_| run(&t, Standing::Ended));
        let (newer, older) = (link("Session 2"), link("Session 1"));
        let events = [
            event(&first, Some(older.id)),
            event(&second, Some(older.id)),
            event(&later, Some(newer.id)),
            event(&no_session, None),
            event(&lost_note, Some(Uuid::new_v4())),
        ];
        // The list on disk has its own order, and the timeline's story decides.
        let runs = [first, later, second, no_event, no_session, lost_note];
        let sessions = [newer, older];
        let templates = Templates::new(vec![t]);
        let mut book = Book::default();
        book.events_mut().extend(events);
        let told = Told::new(book.run_events(), &sessions);
        let page = arrange(&templates, &runs, None, &told);
        let words: Vec<_> = page
            .history
            .iter()
            .map(|session| (session.label, session.runs.len()))
            .collect();
        assert_eq!(
            words,
            [("Session 2", 1), ("Session 1", 2), (NO_SESSION, 3)],
            "a session whose note is gone keeps its runs in view"
        );
        assert_eq!(
            page.history[1].runs[0].run.id, runs[2].id,
            "the later event first"
        );
    }
}
