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
            (true, false) => Some("most recently closed first"),
            (true, true) => Some("open fight, then most recently closed"),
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
        self.session(event.own_session()?)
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
                let session = event
                    .own_session()
                    .filter(|id| told.session(*id).is_some())?;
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
            id: Some(id),
            ..SavedRunInfo::fixture(format!("{name}/{id}.json"), name, standing)
        }
    }
    fn event(run: &SavedRunInfo, session: Option<Uuid>) -> Event {
        let mut event = Event::new(Uuid::new_v4().to_string(), Kind::Encounter, session);
        event.run = run.id;
        event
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

    #[test]
    fn ready_in_progress_and_history_follow_the_saved_fights() {
        let populated = |name| Template {
            summary: Some(Roster::new(Default::default(), 1, &Default::default())),
            ..template(name)
        };
        let bridge = populated("Bridge");
        let paused = run(&bridge, Standing::Unfinished);
        let ended = run(&bridge, Standing::Ended);
        let book = Book::default();
        let told = Told::new(book.run_events(), &[]);
        // Each row gives the saved fights, whether Bridge can start with Keep in Ready
        // off and on (None means absent), and the past or paused fight in each list.
        for (saved, ready, paused_id, ended_id) in [
            (&[][..], [Some(true), Some(true)], None, None),
            (&[&paused], [None, Some(false)], Some(paused.id), None),
            (&[&ended], [None, Some(true)], None, Some(ended.id)),
            (
                &[&paused, &ended],
                [None, Some(false)],
                Some(paused.id),
                Some(ended.id),
            ),
        ] {
            let files = super::super::runs::Rows::new(saved.iter().copied().cloned().collect());
            let runs = super::super::runs::RunsNow::new(None, &files);
            for (repeatable, bridge_ready) in [false, true].into_iter().zip(ready) {
                let templates = Templates::new(vec![
                    Template {
                        id: bridge.id,
                        repeatable,
                        ..populated("Bridge")
                    },
                    populated("Mill"),
                ]);
                let page = arrange(&templates, runs.rows(), None, &told);
                let ready: Vec<_> = page
                    .ready
                    .iter()
                    .map(|row| {
                        let (_, blocked) = super::super::list::ready_reason(&runs, row, None);
                        (row.template.name.as_str(), blocked.is_none())
                    })
                    .collect();
                let expected: Vec<_> = bridge_ready
                    .map(|can_start| ("Bridge", can_start))
                    .into_iter()
                    .chain([("Mill", true)])
                    .collect();
                let in_progress: Vec<_> = page.in_progress.iter().map(|run| run.id).collect();
                let history: Vec<_> = page
                    .history
                    .iter()
                    .flat_map(|session| &session.runs)
                    .map(|past| (past.run.id, past.template.map(|template| template.id)))
                    .collect();
                let ended = ended_id.map(|id| (id, Some(bridge.id)));
                let context =
                    format!("paused {paused_id:?}, ended {ended_id:?}, Keep in Ready {repeatable}");
                assert_eq!(ready, expected, "{context}");
                assert_eq!(in_progress, paused_id.as_slice(), "{context}");
                assert_eq!(history, ended.as_slice(), "{context}");
                assert_eq!(page.ended_count(), ended.as_slice().len(), "{context}");
            }
        }
    }

    #[test]
    fn the_open_fight_stands_over_its_own_file_and_identity() {
        let templates = Templates::new(vec![template("Bridge")]);
        let mut open = run(&templates[0], Standing::Unfinished);
        open.label = "Fight open".into();
        let ended_open = SavedRunInfo {
            standing: Standing::Ended,
            label: "Won · Ended".into(),
            ..open.clone()
        };
        let paused_file = SavedRunInfo {
            label: "Round 2 · Paused".into(),
            ..open.clone()
        };
        let ended_file = SavedRunInfo {
            label: "Won last time · Ended".into(),
            ..ended_open.clone()
        };
        let other = run(&templates[0], Standing::Unfinished);
        let replacement = SavedRunInfo {
            path: open.path.clone(),
            label: "Replacement · Paused".into(),
            ..other.clone()
        };
        let copy = SavedRunInfo {
            path: open.path.with_file_name("copy.json"),
            label: "Copy 2 · Paused".into(),
            ..open.clone()
        };
        let book = Book::default();
        let told = Told::new(book.run_events(), &[]);
        let row = |run: &SavedRunInfo| (run.id, run.path.clone(), run.label.clone());
        for (name, open, saved, expected_in_progress, expected_history) in [
            (
                "Undo of an ending",
                &open,
                &[&ended_file][..],
                &[&open][..],
                &[][..],
            ),
            (
                "End before first save",
                &ended_open,
                &[],
                &[],
                &[&ended_open],
            ),
            (
                "An unrelated unfinished fight",
                &ended_open,
                &[&other],
                &[&other],
                &[&ended_open],
            ),
            (
                "The ended fight's own paused file",
                &ended_open,
                &[&paused_file],
                &[],
                &[&ended_open],
            ),
            (
                "A replacement file and a conflict copy",
                &open,
                &[&replacement, &copy],
                &[&open, &replacement, &copy],
                &[],
            ),
        ] {
            let page = arrange(&templates, saved.iter().copied(), Some(open), &told);
            let in_progress: Vec<_> = page.in_progress.iter().map(|run| row(run)).collect();
            let history: Vec<_> = page
                .history
                .iter()
                .flat_map(|session| session.runs.iter())
                .map(|past| row(past.run))
                .collect();
            let expected_in_progress: Vec<_> =
                expected_in_progress.iter().map(|run| row(run)).collect();
            let expected_history: Vec<_> = expected_history.iter().map(|run| row(run)).collect();
            assert!(page.ready.is_empty(), "{name}");
            assert_eq!(in_progress, expected_in_progress, "{name}");
            assert_eq!(history, expected_history, "{name}");
        }
    }

    #[test]
    fn the_in_progress_heading_describes_the_order_of_closed_fights() {
        let templates = Templates::new(vec![template("Bridge")]);
        // Q-o (round 30 G181, review F1): the heading's order words follow the rows as
        // arranged. Close B, then A, and open B again: B leads as the open run, so
        // "most recently closed first" would be false.
        let [a, b, c] = std::array::from_fn(|_| run(&templates[0], Standing::Unfinished));
        let on_disk = [a.clone(), b.clone()];
        let page = arrange(&templates, &on_disk, None, &no_story());
        assert_eq!(page.in_progress_order(), Some("most recently closed first"));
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
            Some("open fight, then most recently closed")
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
