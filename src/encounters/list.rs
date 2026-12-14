//! The encounter ledger and its local editor controls.
#![warn(deprecated)] // Its parent allows old message functions; this file does not.
use super::*;
use crate::encounter_run::{FightSummary, SavedRunInfo};
use std::collections::HashMap;
use std::path::Path;

/// A second Loot section, or one with more than a list, stays in the notes as written.
/// The preview and editor must show the same words.
pub(super) struct Notes {
    pub body: String,
    pub loot: Vec<String>,
    pub loot_owned: bool,
}

pub(super) fn notes_and_loot(prose: String) -> Notes {
    use splat::content::loot;
    let body = loot::without(&prose);
    let loot_owned = loot::only_items(&prose) && !loot::has_section(&body);
    if loot_owned {
        Notes {
            body,
            loot: loot::items(&prose),
            loot_owned,
        }
    } else {
        Notes {
            body: prose,
            loot: Vec::new(),
            loot_owned,
        }
    }
}

/// Why a Ready row's Start fight is blocked while its run is open (FJ7), and the link to it.
pub const FIGHT_OPEN: &str = "This fight is open.";

/// A Ready row's second line: its roster's words.
pub(super) fn ready_detail(template: &Template) -> &str {
    template
        .summary
        .as_ref()
        .map(|roster| roster.words.as_str())
        .filter(|words| !words.is_empty())
        .unwrap_or("No participants yet")
}

/// FJ7: whether a Ready row's run is open, and the short reason its Start is blocked; the long
/// form is on Start's hover. An open run also gets its link, at the reason.
pub(super) fn ready_reason(
    runs: &super::runs::RunsNow<'_>,
    row: &history::ReadyRow<'_>,
    live: Option<&SavedRunInfo>,
) -> (bool, Option<&'static str>) {
    let template = row.template;
    // The first of In progress that is this encounter's: In progress lists the unfinished runs
    // as they stand, the open run first, and `unfinished_for` finds the first in that order.
    let unfinished = runs.unfinished_for(template.id, &template.name);
    let open = unfinished.is_some_and(|run| live.is_some_and(|live| live.id == run.id));
    let reason = if open {
        Some(FIGHT_OPEN)
    } else if row.unfinished_run {
        Some("This fight is unfinished.")
    } else {
        template.start_blocked()
    };
    (open, reason)
}

/// A History row's second line: the outcome, the state, the date, and a deleted encounter, seen
/// at `now`; with the time its words next change (`None`: never).
pub(super) fn history_detail(past: &history::PastRun<'_>, now: u64) -> (String, Option<u64>) {
    let run = past.run;
    let (date, until) = run.saved_at.map_or_else(
        || ("Date unknown".to_owned(), None),
        |at| crate::encounter_run::saved_time(at, now),
    );
    let outcome = run
        .label
        .split(" · Ended")
        .next()
        .filter(|_| !run.label.starts_with("Ended"));
    let words = format!(
        "{}{} · {date}{}",
        outcome.map_or_else(String::new, |outcome| format!("{outcome} · ")),
        run_state_word(run, false),
        if past.template.is_none() {
            " · Encounter deleted"
        } else {
            ""
        }
    );
    (words, until)
}

pub use splat_session_records::encounters::run_state_word;

/// The In progress rows that share an encounter's words, counted once for each list (issue
/// #1048): a row's words ask how many others share its name, and of those how many share its
/// session or its save day. "Others" are rows of another file.
pub(super) struct Twins<'a> {
    named: HashMap<&'a str, usize>,
    sessions: Tally<'a, Uuid>,
    days: Tally<'a, u64>,
}

/// Rows by a name and a key, and by the name, a file and the key: the rows of other files with
/// the name and the key are the difference.
struct Tally<'a, K> {
    all: HashMap<(&'a str, K), usize>,
    at_path: HashMap<(&'a str, &'a Path, K), usize>,
}

impl<'a, K: std::hash::Hash + Eq + Copy> Tally<'a, K> {
    fn new() -> Self {
        Self {
            all: HashMap::new(),
            at_path: HashMap::new(),
        }
    }

    fn add(&mut self, run: &'a SavedRunInfo, key: K) {
        *self.all.entry((&run.encounter, key)).or_default() += 1;
        *self
            .at_path
            .entry((&run.encounter, &run.path, key))
            .or_default() += 1;
    }

    /// How many rows of another file than `run`'s share its name and `key`.
    fn others(&self, run: &SavedRunInfo, key: K) -> usize {
        let all = self.all.get(&(run.encounter.as_str(), key)).copied();
        let here = self
            .at_path
            .get(&(run.encounter.as_str(), run.path.as_path(), key))
            .copied();
        all.unwrap_or(0) - here.unwrap_or(0)
    }
}

impl<'a> Twins<'a> {
    pub fn new(runs: &history::Rows<&'a SavedRunInfo>, told: &history::Told<'_>) -> Self {
        let mut twins = Self {
            named: HashMap::new(),
            sessions: Tally::new(),
            days: Tally::new(),
        };
        for &run in runs.iter() {
            *twins.named.entry(&run.encounter).or_default() += 1;
            if let Some(session) = told.session_of(run) {
                twins.sessions.add(run, session.id);
            }
            if let Some(at) = run.saved_at {
                twins.days.add(run, at / 86_400);
            }
        }
        twins
    }
}

/// A duplicate name uses its session first, and has only one save time. Seen at `now`; with
/// the time its words next change (`None`: never, as a date or a time of day never does).
pub(super) fn paused_run_detail(
    run: &SavedRunInfo,
    twins: &Twins<'_>,
    open: bool,
    told: &history::Told<'_>,
    now: u64,
) -> (String, Option<u64>) {
    let duplicates = twins
        .named
        .get(run.encounter.as_str())
        .copied()
        .unwrap_or(0);
    let session = told.session_of(run);
    let mut parts = if open {
        Vec::new()
    } else {
        run.label
            .trim_end_matches('.')
            .split(" · ")
            .filter(|part| !part.is_empty() && !part.starts_with("Saved "))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let needs_date =
        duplicates > 1 && session.is_none_or(|session| twins.sessions.others(run, session.id) > 0);
    if duplicates > 1
        && let Some(session) = session
    {
        parts.push(session.label.clone());
    }
    let mut until = None;
    if needs_date {
        let time = run
            .saved_at
            .map(|at| {
                if twins.days.others(run, at / 86_400) > 0 {
                    splat_party::party::calendar_time(at)
                } else {
                    crate::encounter_run::calendar_date(at)
                }
            })
            .unwrap_or_else(|| "Save time unknown".into());
        parts.push(time);
    } else if let Some(at) = run.saved_at {
        let (words, changes) = crate::encounter_run::saved_time(at, now);
        parts.insert(usize::from(!parts.is_empty()), format!("Saved {words}"));
        until = changes;
    } else if open {
        parts.push("Save time unknown".into());
    }
    (parts.join(" · "), until)
}

/// Why an encounter with a saved run cannot be removed: its runs name it, and History reads
/// it through them.
pub const KEPT_BY_RUNS: &str = "Its saved fights keep it. Delete them first.";

/// Whether a run of this encounter is saved: unfinished, ended, or in a file that cannot be read
/// but names it. Only an encounter with none can be removed (`removal_blocked`).
pub(super) fn has_saved_run(
    templates: &Templates,
    runs: &super::runs::RunsNow<'_>,
    row: &history::ReadyRow<'_>,
) -> bool {
    row.unfinished_run || removal_blocked(templates, runs, row.template).is_some()
}

/// Why the file of the encounter `template` may not be removed: a saved run of it keeps it, and
/// History reads it through them. The ONE test: Remove and the Undo of a Duplicate both ask it.
pub(super) fn removal_blocked(
    templates: &Templates,
    runs: &super::runs::RunsNow<'_>,
    template: &Template,
) -> Option<&'static str> {
    // A run is this encounter's when `Templates::of` gives it this one: by the id its save names
    // (the first row with that id), or by its saved name (the only row with it).
    let is = |found: Option<&Template>| found.is_some_and(|found| found.path == template.path);
    let by_id = is(templates.first_with_id(template.id));
    let by_name = is(templates.named_once(&template.name));
    ((by_id && (runs.unfinished_of(template.id).is_some() || runs.ended_of(template.id)))
        || (by_name
            && (runs.ended_unsourced(&template.name)
                || runs.unsourced_unfinished(&template.name).is_some())))
    .then_some(KEPT_BY_RUNS)
}

/// The ended run read in History.
pub(super) struct Reading<'a> {
    pub path: &'a Path,
    pub summary: &'a FightSummary,
    /// Why it cannot go on, when it is not the fight that was played last.
    pub not_last: Option<&'static str>,
}

#[cfg(test)]
mod iter_2_c_tests {
    use super::*;
    use crate::timeline::{Book, Kind, SessionLink};

    /// T12.12: Remove is offered only for an encounter with no saved run: none unfinished,
    /// none ended.
    #[test]
    fn remove_is_offered_only_for_an_encounter_with_no_saved_run() {
        use crate::encounter_run::Standing;
        let template = |name: &str| Template {
            path: format!("Encounters/{name}.md"),
            id: Uuid::new_v4(),
            name: name.into(),
            summary: Some(super::super::history::Roster::new(
                crate::difficulty::Summary {
                    members: vec![crate::difficulty::Member::new(1, "Wolf", false)],
                    ..Default::default()
                },
                1,
                &Default::default(),
            )),
            difficulty: Default::default(),
            repeatable: true,
            seen: None,
        };
        let templates = ["Fresh", "Paused", "Ended"].map(template);
        let run = |at: usize, standing| SavedRunInfo {
            id: Some(Uuid::new_v4()),
            source: Some(templates[at].id),
            ..SavedRunInfo::fixture(
                format!("run-{at}.json"),
                templates[at].name.clone(),
                standing,
            )
        };
        let runs = [run(1, Standing::Unfinished), run(2, Standing::Ended)];
        let rows = super::super::runs::Rows::new(runs.to_vec());
        let now = super::super::runs::RunsNow::new(None, &rows);
        let templates = Templates::new(templates.into());
        let mut book = Book::default();
        let told = history::Told::new(book.run_events(), &[]);
        let page = history::arrange(&templates, now.rows(), None, &told);
        let offered: Vec<_> = page
            .ready
            .iter()
            .filter(|row| !has_saved_run(&templates, &now, row))
            .map(|row| row.template.name.as_str())
            .collect();
        assert_eq!(offered, ["Fresh"]);
    }

    #[test]
    fn paused_duplicates_use_session_then_one_save_time() {
        let runs = [1, 2].map(|n| SavedRunInfo {
            id: Some(Uuid::from_u128(n)),
            label: "Setup · Paused · Last: Added a wolf · Saved just now".into(),
            setup: true,
            saved_at: Some(1_767_229_200 + n as u64 * 60),
            ..SavedRunInfo::fixture(
                format!("run-{n}.json"),
                "Bridge Ambush",
                crate::encounter_run::Standing::Unfinished,
            )
        });
        let refs = runs.iter().collect::<Vec<_>>();
        let sessions = [1, 2].map(|n| SessionLink {
            id: Uuid::from_u128(n),
            label: format!("Session {n}"),
            mentions: vec![],
        });
        let mut book = Book::default();
        for (run, session) in runs.iter().zip(&sessions) {
            book.add(Kind::Encounter, Some(session.id));
            book.events_mut().last_mut().unwrap().run = run.id;
        }
        // Issue #1048: only words that change with time give the time they change.
        let detail = |book: &mut Book, runs: &[&SavedRunInfo]| {
            let sessions: &[SessionLink] = if book.events().is_empty() {
                &[]
            } else {
                &sessions
            };
            let told = history::Told::new(book.run_events(), sessions);
            let rows: history::Rows<&SavedRunInfo> = runs.iter().copied().collect();
            let now = crate::hermetic::now();
            paused_run_detail(runs[0], &Twins::new(&rows, &told), false, &told, now)
        };
        let (words, until) = detail(&mut book, &refs);
        assert!(words.contains("Session 1"));
        assert_eq!(words.matches("Saved ").count(), 1);
        assert!(!words.contains("2026-01-01"));
        assert!(words.contains("Last: Added a wolf"));
        assert!(until.is_some(), "an age changes");
        book.events_mut()[1].set_own_session(Some(sessions[0].id));
        let (words, until) = detail(&mut book, &refs);
        assert!(words.contains("Session 1 · 2026-01-01"));
        assert!(!words.contains("Saved "));
        assert_eq!(until, None, "a session and a date never change");
        let (words, until) = detail(&mut Book::default(), &refs);
        assert_eq!(words.matches("2026-01-01").count(), 1);
        assert!(!words.contains("Saved "));
        assert_eq!(until, None, "a time of day never changes");
        let (words, until) = detail(&mut Book::default(), &[&runs[0]]);
        assert_eq!(words.matches("Saved ").count(), 1);
        assert!(!words.contains("2026-01-01"));
        assert!(until.is_some(), "an age changes");
    }
}
