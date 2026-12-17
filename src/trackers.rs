//! Trackers (F4 of the session-cycle design), the slice between fights: house rule notes in
//! play, their trackers and marks, the ledger's replay into values and the Due list, and the
//! acts that write the ledger. Splat counts and shows; a mark raises a notice and never acts.
//!
//! One owner for each fact: a definition is in its house rule note, a value and a notice are
//! entries of `Trackers.md`, and nothing else remembers an act.
#[path = "trackers/history.rs"]
pub mod history;
#[path = "trackers/view.rs"]
pub mod view;

use crate::design::outcome::Sentence;
use ledger::{Entry, Fault, Ledger, NoticeRef, Op, Roll};
pub use splat_campaign::trackers::*;
use splat_campaign::{campaign::Campaign, timeline};
use splat_content::content::Entry as Note;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use uuid::Uuid;

/// The ledger is read again this often, so an edit in Obsidian shows.
const CHECK_DISK_EVERY: Duration = Duration::from_secs(1);

/// The part of the Timeline that determines when day marks are due.
pub struct Clock<'a> {
    pub changes: u64,
    pub conflict: bool,
    pub moved_under_edit: Option<&'a str>,
    pub unreadable: Option<&'a str>,
    pub events: &'a [timeline::Event],
}

/// The house rule notes in play as the files hold them now: the list in the campaign's manifest
/// (`Campaign.md`, at `manifest` in its folder), and each note of the campaign read from its
/// file, where the content found it. A package's note is the content's. This is the one read of
/// the definitions: when the content changes, and at each act, so that an act never uses a
/// definition that changed on disk. It reads only those files, never the whole folder.
pub fn rules_on_disk(campaign: &Campaign, manifest: &str, index: &dyn RuleSource) -> Rules {
    let read = || -> Result<Vec<Uuid>, String> {
        let text = std::fs::read_to_string(campaign.path.join(manifest))
            .map_err(|error| splat_content::file_fault::cause(&error))?;
        let entry = Note::parse(manifest, &text)?;
        if entry.kind != "campaign" || entry.id != campaign.id {
            return Err("it is not this campaign’s manifest.".into());
        }
        read_in_play(entry.fields.get("splat_in_play"))
    };
    let ids = match read() {
        Ok(ids) => ids,
        Err(error) if error.starts_with("splat_in_play") => {
            return Rules {
                problems: vec![(None, error)],
                ..Rules::default()
            };
        }
        Err(error) => {
            return Rules::cannot_read(
                RulesFile::Manifest,
                format!("{manifest} cannot be read: {error}"),
            );
        }
    };
    if ids.is_empty() {
        return Rules::default();
    }
    let mut notes = Vec::new();
    let mut broken = Vec::new();
    for id in ids {
        let Some((entry, is_campaign_note)) = index.note(id) else {
            notes.push(Err((
                id,
                format!(
                    "A house rule note in play is not found: {id}. Switch it off in Campaign → Rules and runs."
                ),
            )));
            continue;
        };
        if !is_campaign_note {
            notes.push(Ok(entry.clone()));
            continue;
        }
        let path = &entry.path;
        let moved = format!(
            "{} is not where it was. Splat reads the notes again when its window gets focus.",
            entry.name
        );
        match std::fs::read_to_string(campaign.path.join(path)) {
            Ok(text) => match Note::parse(path, &text) {
                Ok(entry) if entry.id == id => notes.push(Ok(entry)),
                Ok(_) => notes.push(Err((id, moved))),
                Err(error) => {
                    broken.push(entry);
                    notes.push(Err((id, format!("{path} cannot be read: {error}"))));
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                notes.push(Err((id, moved)))
            }
            Err(error) => {
                broken.push(entry);
                notes.push(Err((
                    id,
                    format!(
                        "{path} cannot be read: {}",
                        splat_content::file_fault::cause(&error)
                    ),
                )));
            }
        }
    }
    read_rules(index.loot_sources(), notes, broken)
}

/// The one answer to "what is the day count now, or why is it not known": the view, the rail's
/// count and every act read it. Not known while `Timeline.md` cannot be read, while it changed
/// or cannot be read under an edit that waits to be saved, and while that waits for the DM's
/// choice; then no day notice shows, and the Timeline keeps the draft.
pub fn today(book: &Clock<'_>) -> Today {
    let why = book
        .unreadable
        .or(book.moved_under_edit)
        .or_else(|| book.conflict.then_some(timeline::CHANGED_UNDER_DRAFT));
    match why {
        Some(why) => Today::NotRead(why.to_owned()),
        None => Today::Day(timeline::day_now(book.events).unwrap_or(0)),
    }
}

/// The problem's words, at the line that leaves the actions out.
pub fn repeat_words(repeat: &Repeat) -> String {
    match repeat {
        Repeat::Line { word, .. } => crate::sentence!(
            "Two lines are named “{}”, and an action asks for an amount. Give each line its own name.",
            word
        )
        .to_string(),
        Repeat::Label { label, .. } => crate::sentence!(
            "Two actions are named “{}”, and one asks for an amount. Give each action its own name.",
            label
        )
        .to_string(),
    }
}

/// `"1d6: [4]"` reads as `Rolled 4 on 1d6`.
fn rolled(text: &str) -> String {
    match text.split_once(": [") {
        Some((dice, faces)) => {
            let total: i64 = faces
                .trim_end_matches(']')
                .split(',')
                .filter_map(|face| face.trim().parse::<i64>().ok())
                .sum();
            format!("Rolled {total} on {dice}")
        }
        None => format!("Rolled {text}"),
    }
}

/// The result line's words for one act, from the entries alone, so they read the same after a
/// restart.
pub fn result_words(
    rules: &Rules,
    ledger: &impl ChangeLookup,
    state: &State,
    entries: &[Entry],
) -> Sentence {
    let mut words = act_words(rules, ledger, state, entries);
    // Every way a notice leaves the Due list by a fall says so once: a press, a linked change,
    // or a ticked change of `Done`.
    for entry in entries {
        for at in state.lowered(&entry.id) {
            let name = short_name(
                rules,
                entry.tracker.as_deref().unwrap_or_default(),
                entry.instance.as_deref(),
                *at,
            );
            words = words.then(crate::sentence!("{} is no longer due.", name));
        }
    }
    words
}

/// The act's own words: the notice it ended or rolled on, or the values it left.
#[allow(
    clippy::disallowed_methods,
    reason = "a roll table’s row is the DM’s own words"
)]
fn act_words(
    rules: &Rules,
    ledger: &impl ChangeLookup,
    state: &State,
    entries: &[Entry],
) -> Sentence {
    let label = label(rules, ledger, entries);
    let mut done = None;
    // An act on a notice says what happened in a sentence; `Undo: <label>` keeps the label.
    if let Some(entry) = head(entries).filter(|e| e.notice.is_some())
        && let Some(notice) = &entry.notice
    {
        let short = notice_name(rules, ledger, notice);
        let ends = entries.iter().filter(|e| e.dismissed).count();
        if let (NoticeRef::Day { mark, .. }, true) = (notice, entry.dismissed && ends > 1) {
            return crate::sentence!("{} is dismissed for {ends} days.", rules.day_title(mark));
        }
        if entry.done {
            done = Some(crate::sentence!("{} is done.", short));
        }
        if entry.dismissed {
            return crate::sentence!("{} is dismissed.", short);
        }
        if let Some(Roll::Table(roll)) = &entry.roll {
            let name = roll
                .name
                .as_ref()
                .map_or(String::new(), |n| format!(" for {n}"));
            // The row's words are the DM's own table text.
            let table = rules.table_name(&roll.table);
            return Sentence::outside(format!(
                "Rolled {} on {table}{name}: {}",
                roll.value,
                roll.row.trim()
            ))
            .unwrap_or_else(|| crate::sentence!("Rolled {} on {table}{name}.", roll.value));
        }
    }
    // Each value it left is a sentence of its own; `Undo: <label>` below names the act.
    let values = entries
        .iter()
        .filter(|entry| entry.notice.is_none())
        .filter_map(|entry| {
            let after = state.value_after(&entry.id)?;
            Some(crate::sentence!(
                "{} changed to {after}.",
                line_name(rules, entry.tracker.as_deref()?, entry.instance.as_deref())
            ))
        })
        .reduce(Sentence::then);
    let mut words = done
        .into_iter()
        .chain(values)
        .reduce(Sentence::then)
        .unwrap_or_else(|| crate::sentence!("{}.", label));
    for entry in entries {
        if let Some(Roll::Dice(text)) = &entry.roll {
            words = words.then(match &entry.row {
                // The row's words are the DM's own table text.
                Some(row) => Sentence::outside(format!("{}: {row}", rolled(text)))
                    .unwrap_or_else(|| crate::sentence!("{}.", rolled(text))),
                None => crate::sentence!("{}.", rolled(text)),
            });
        }
    }
    let raised: Vec<(String, i64)> = entries
        .iter()
        .flat_map(|entry| {
            state.raised_by(&entry.id).iter().map(|at| {
                let name = short_name(
                    rules,
                    entry.tracker.as_deref().unwrap_or_default(),
                    entry.instance.as_deref(),
                    *at,
                );
                (name, *at)
            })
        })
        .collect();
    // Two notices with one name say their marks: `Bell at 20 and Bell at 40 are due.`
    let due: Vec<String> = raised
        .iter()
        .map(|(name, at)| {
            if raised.iter().filter(|(other, _)| other == name).count() > 1 {
                format!("{name} at {at}")
            } else {
                name.clone()
            }
        })
        .collect();
    match due.as_slice() {
        [] => {}
        [one] => words = words.then(crate::sentence!("{} is due.", one)),
        [many @ .., last] => {
            words = words.then(crate::sentence!("{} and {last} are due.", many.join(", ")));
        }
    }
    words
}

/// A tracker's line in a sentence: `Seals for Party`, or the tracker's name alone.
fn line_name(rules: &Rules, key: &str, instance: Option<&str>) -> String {
    let name = rules.def(key).map_or(key, |def| def.name.as_str());
    match instance {
        Some(instance) => format!("{name} for {instance}"),
        None => name.to_owned(),
    }
}

// ---------------------------------------------------------------------------------------------
// Rolls

/// The campaign and the session being played, which own the newest act's result. A campaign
/// switch hides the result; switching back shows it again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Played {
    root: PathBuf,
    session: Option<Uuid>,
}

crate::design::results::result_scope!(Played, root: std::path::Path);

/// Keep the entries as shown. An outside edit can keep their ids and change what Undo takes.
pub(crate) struct NewestAct(Played, Arc<[Entry]>);

impl crate::design::results::Kept for NewestAct {
    type Owner = Played;
    // No newest act left (all undone): it ends.
    // A read of the ledger works the newest act out again (`settle_result`).
    // Undo takes the act out of the ledger; the next act, if any, is recorded then.
    const ENDS: crate::design::results::Ends =
        crate::design::results::Ends::UNDO_UNTIL_OWNER_CHANGE;
    fn owner(&self) -> Played {
        self.0.clone()
    }
}

/// The line a typed value set: its campaign, session, tracker and line. Each line keeps its own
/// typed value's Undo, so an act on another line leaves it (`Trackers::set_results`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetLine {
    root: PathBuf,
    session: Option<Uuid>,
    tracker: String,
    instance: Option<String>,
}

impl crate::design::results::Owner for SetLine {
    type Scope = std::path::Path;
    fn scope(&self) -> &std::path::Path {
        &self.root
    }
}

/// A typed value's result: its line, and the entries its Undo takes out (the `set` and what it
/// raised). It ends at its Undo, at the next entry on its line, and when the ledger no longer
/// holds its entries (`set_holds`).
#[derive(Clone)]
pub struct SetKept(SetLine, Arc<[Entry]>);

impl crate::design::results::Kept for SetKept {
    type Owner = SetLine;
    const ENDS: crate::design::results::Ends = crate::design::results::Ends {
        // A later entry on its line, or its entries gone (`Trackers::end_moved_sets`).
        owner_changed: crate::design::results::OwnerChanged::Ends,
        // A read of the ledger checks it again (`end_moved_sets`).
        disk_changed: crate::design::results::DiskChanged::Stays,
        press: crate::design::results::Press::Undo,
    };
    fn owner(&self) -> SetLine {
        self.0.clone()
    }
}

/// A direct set writes exactly one entry. Its line keeps it only while it
/// is the latest change there and still matches the entry as written.
type Latest<'a> = HashMap<(&'a str, Option<&'a str>), &'a Entry>;

fn latest(ledger: &Ledger) -> Latest<'_> {
    ledger
        .changes
        .iter()
        .filter_map(|entry| {
            Some((
                (entry.tracker.as_deref()?, entry.instance.as_deref()),
                entry,
            ))
        })
        .collect()
}

fn set_holds(latest: &Latest<'_>, line: &SetLine, entries: &[Entry]) -> bool {
    let key = (line.tracker.as_str(), line.instance.as_deref());
    matches!(entries, [set] if latest.get(&key).copied() == Some(set))
}

/// A fault of the trackers' files or of a write, by kind. The kind decides its severity in one
/// `match` (`Fault::severity`), and its words in one place, so every view that draws it (the
/// Trackers view, a house rule note's reader, the footer) gives it one tone and one wording.
#[derive(Clone, Debug, PartialEq)]
pub enum TrackerFault {
    /// `Trackers.md` cannot be read: the system's words.
    LedgerUnreadable(String),
    /// `Campaign.md` or a house rule note in play cannot be read: the reader's words.
    NotesUnreadable(String),
    /// The day count is not known: the Timeline's words.
    ClockNotRead(String),
    /// A write of `Trackers.md` failed: the system's words.
    NotSaved(String),
    /// The Timeline did not save the event that `Add to Timeline` made: its words.
    TimelineNotSaved(String),
    /// A problem of the problems list: a member or a note the DM must fix before it counts.
    Problem(String),
    /// An act that wrote nothing (ruling M7): the act, its cause and the next step, in the tone
    /// of its cause.
    Refused(crate::design::results::Refusal),
}

impl crate::design::outcome::Fault for TrackerFault {
    fn severity(&self) -> crate::design::outcome::Severity {
        use crate::design::outcome::Severity;
        match self {
            Self::LedgerUnreadable(_) | Self::NotesUnreadable(_) | Self::ClockNotRead(_) => {
                Severity::CannotRead
            }
            Self::NotSaved(_) | Self::TimelineNotSaved(_) => Severity::NotSaved,
            Self::Problem(_) => Severity::NeedsFixing,
            Self::Refused(refusal) => match refusal.tone() {
                crate::design::Tone::Error => Severity::CannotRead,
                _ => Severity::NeedsFixing,
            },
        }
    }

    #[allow(
        clippy::disallowed_methods,
        reason = "the faults carry the system’s and the Timeline’s words"
    )]
    fn cause(&self) -> Sentence {
        use crate::sentence;
        // Each kind's words come from outside the app; blank words fall back to the app's own.
        let outside = |words: String, blank: Sentence| Sentence::outside(words).unwrap_or(blank);
        match self {
            Self::LedgerUnreadable(error) => outside(
                format!("{} cannot be read: {error}", ledger::FILE),
                sentence!("{} cannot be read.", ledger::FILE),
            )
            .then(sentence!(
                "The history in the file is safe. Splat writes nothing to it until it can be read."
            )),
            Self::NotesUnreadable(error) => outside(
                error.clone(),
                sentence!("A house rule note cannot be read."),
            )
            .then(sentence!(
                "Splat shows no tracker and records nothing until it can be read. It reads the notes again when its window gets focus."
            )),
            Self::ClockNotRead(why) => outside(
                why.clone(),
                sentence!("The Timeline cannot be read."),
            )
            .then(view::DAY_MARKS_WAIT),
            Self::NotSaved(error) => outside(
                format!("{} was not saved: {}", ledger::FILE, error.trim_end_matches('.')),
                sentence!("{} was not saved.", ledger::FILE),
            )
            .then(sentence!("Nothing was recorded.")),
            Self::TimelineNotSaved(words) => {
                outside(words.clone(), sentence!("The timeline was not saved."))
            }
            Self::Problem(problem) => {
                outside(problem.clone(), sentence!("A tracker cannot be used."))
            }
            Self::Refused(refusal) => refusal.words(),
        }
    }
}

/// Why the last act wrote nothing. It shows on the result line, at the bottom edge of the view,
/// until the next act or until the ledger is read again: never beside a row that can go away.
#[derive(Clone, Debug, PartialEq)]
pub enum Unrecorded {
    /// The act does not fit the files on disk now: what was not done, why, and the next step.
    Refused(crate::design::results::Refusal),
    /// The save failed. Nothing waits: the DM presses again.
    NotSaved(String),
}

/// A tracker name, label or key as the refusal names it; one with no words is `that tracker`.
pub fn named(words: &str) -> crate::design::results::Name {
    use crate::design::results::{Fallback, Name};
    Name::new(words).unwrap_or_else(|| Name::fallback(Fallback::ThatTracker))
}

/// The bounded answer to an act that wrote nothing (rulings M7, M13): `act` with the domain's
/// cause, and the one next step. At the tracker's own limit it ends at its cause; a fault in the
/// tracker rules sends the DM to the house rule notes; a stale file to the file it read.
pub fn refusal(
    act: crate::design::results::FailedAct,
    cause: splat_campaign::trackers::Refused,
) -> crate::design::results::Refusal {
    use crate::design::results::{Cause, File, Limit, Part as P, Recovery, Refusal, Step};
    use splat_campaign::trackers::{Part, Refused};
    let check = |file| Recovery::First(Step::Check(file));
    let rules = || check(File::HouseRuleNote);
    let part = |part: Part| match part {
        Part::Notice => (P::Notice, File::Trackers),
        Part::Mark => (P::Mark, File::HouseRuleNote),
        Part::Table => (P::Table, File::HouseRuleNote),
        Part::Name => (P::TrackerName, File::HouseRuleNote),
        Part::Action => (P::Action, File::HouseRuleNote),
        Part::Entry => (P::Entry, File::Trackers),
        Part::EntryBefore => (P::EntryBefore, File::Trackers),
        Part::DayCount => (P::DayCount, File::Timeline),
    };
    let (cause, recovery) = match cause {
        Refused::BelowMin { tracker, min } => {
            return Refusal::at_limit(
                act,
                Limit::Min {
                    tracker: named(&tracker),
                    min,
                },
            );
        }
        Refused::EveryNameRolled => return Refusal::at_limit(act, Limit::EveryNameRolled),
        Refused::NoLine {
            tracker,
            line: Some(line),
        } => (
            Cause::NoLine {
                tracker: named(&tracker),
                line: named(&line),
            },
            Recovery::First(Step::AddLine {
                tracker: named(&tracker),
                line: named(&line),
            }),
        ),
        Refused::NoLine { line: None, .. } => (Cause::PartChanged(P::Action), rules()),
        Refused::UnknownTracker(key) => (Cause::UnknownTracker(named(&key)), rules()),
        Refused::NoAmount(tracker) => (Cause::NoAmount(named(&tracker)), rules()),
        Refused::BadAmount(tracker) => (Cause::BadAmount(named(&tracker)), rules()),
        Refused::UnknownTable(key) => (Cause::UnknownTable(named(&key)), rules()),
        Refused::TableCannotRoll(key) => (Cause::TableCannotRoll(named(&key)), rules()),
        Refused::NoRow { table, total } => (
            Cause::NoRow {
                table: named(&table),
                total,
            },
            rules(),
        ),
        Refused::NoNumber => (Cause::NoNumber, Recovery::First(Step::TypeAmount)),
        Refused::Changed(changed) => {
            let (changed, file) = part(changed);
            (Cause::PartChanged(changed), check(file))
        }
        Refused::NoLongerDue => (Cause::NoLongerDue, check(File::Trackers)),
        Refused::Gone(gone) => (
            Cause::PartGone(part(gone).0, File::Trackers),
            check(File::Trackers),
        ),
        Refused::LedgerChanged => (Cause::Changed(File::Trackers), check(File::Trackers)),
        Refused::RulesChanged => (Cause::Changed(File::HouseRuleNote), rules()),
        // The file that cannot be read, and the next step there (PR 661 review, P2).
        Refused::RulesUnreadable(RulesFile::Manifest) => (
            Cause::Unreadable(File::CampaignNote),
            check(File::CampaignNote),
        ),
        Refused::RulesUnreadable(RulesFile::HouseRuleNote) => {
            (Cause::Unreadable(File::HouseRuleNote), rules())
        }
        Refused::TimelineUnreadable => (
            Cause::Unreadable(File::Timeline),
            Recovery::First(Step::FixTimeline),
        ),
        Refused::DependsOn(name) => (
            Cause::DependsOn(named(&name)),
            Recovery::First(Step::Remove(named(&name))),
        ),
    };
    Refusal::new(act, cause, recovery)
}

/// `Add to Timeline` made this event for this entry. Its `Undo add` is the Timeline's own result
/// for that event (`timeline::Added`), held by its ticket: it shows while that result stands
/// (`Timeline::added_by`), so it ends at the next act on the event, a change of the event in
/// the file, or the end of the session, never by time. A press goes the Timeline's way
/// (`Book::undo_added`, the Timeline's own press): a refusal stays on the result, and shows here too.
#[derive(Debug)]
pub struct Added {
    pub entry: String,
    pub event: String,
    /// The event's title: what its `Undo add` names.
    pub title: String,
    /// The Timeline's words while this event is not saved in `Timeline.md`.
    pub not_saved: Option<String>,
    /// The Timeline's result for the add (`Results::record_ticketed`).
    pub ticket: crate::design::results::Ticket,
    /// Why its last Undo was refused, as the Timeline's result holds it.
    pub refused: Option<crate::design::results::Refusal>,
}

/// The trackers of the active campaign: the definitions in play, the ledger as read, and the
/// acts' results. The shell owns one, beside Lookup, and the rail reads its count.
#[derive(Default)]
pub struct Trackers {
    draft_editor: splat_content::recovery::Editor,
    campaign: Option<Campaign>,
    /// Where the campaign's manifest is, as the content found it, or why it cannot be read.
    manifest: Option<Result<String, String>>,
    /// The content the definitions were read from.
    index: Option<Arc<dyn RuleSource>>,
    next_id: Option<fn() -> Uuid>,
    pub rules: Rules,
    pub ledger: Ledger,
    /// Why `Trackers.md` cannot be read. Then no value and no notice shows.
    pub unreadable: Option<String>,
    /// The bytes read or written last; `None` before the first read.
    baseline: Option<Option<Vec<u8>>>,
    pub state: State,
    /// First open notice by the change that raised it, for links on kept result lines.
    first_due: HashMap<String, NoticeRef>,
    /// The entries that `Undo` takes back now: worked out when the ledger or the session changes.
    newest: Arc<[Entry]>,
    /// Entries written together, before any later actions on their notices.
    press_len: usize,
    /// The newest act's label and the result line's words, worked out with `newest`.
    pub(crate) result: Option<(String, Sentence)>,
    /// The newest act as a kept result, for the footer's order: recorded when `newest` changes,
    /// so the store issues its order then and never at a draw.
    pub(crate) results: crate::design::Results<Played, NewestAct>,
    /// Each line's typed value, with its own Undo (`SetKept`).
    pub(crate) set_results: crate::design::Results<SetLine, SetKept>,
    set_rows: crate::design::results::FooterIndex<(Played, crate::design::memo::Revision)>,
    last_check: Option<Instant>,
    /// Why the last act wrote nothing, with the view that asked for that act: only that view
    /// shows it (`view::reason`). The next act replaces it, a change of `Trackers.md` read from
    /// disk ends it, and a tile's answer ends when the DM screen's tiles are hidden
    /// (`Trackers::tiles_hidden`).
    reason: Option<(view::AskedIn, Unrecorded)>,
    /// Timeline owns the Undo. Keep its ticket with each ledger entry.
    pub additions: HashMap<(PathBuf, String), Added>,
    /// Read the Timeline's indexed event results once per change, including a save retry.
    pub additions_seen: Option<(crate::design::memo::Revision, u64, bool)>,
    /// The session being played, for the stamp and for Undo.
    pub played: Option<Uuid>,
    /// `Add to Timeline` for this entry, with this title: the shell has the Timeline.
    pub wants_timeline: Option<(String, String, String)>,
    /// The event of the current Add, when its Show event link was pressed.
    pub wants_event: Option<String>,
    /// The campaign's day count, as the Timeline held it when its count of changes was
    /// `clock_seen`. The shell reads it again at each act, so an act uses the day at the click.
    today: Today,
    clock_seen: Option<(u64, bool, Option<String>)>,
    /// `Undo add` of this event.
    pub wants_undo_add: Option<(String, String)>,
    pub(crate) view: view::ViewState,
    /// Counts each `settle`; its revision moves on with it, so the view measures its columns
    /// and fits its names again only when a value or a definition changed.
    pub(crate) revision: crate::design::memo::Revised<u64>,
    /// `Campaign → Rules and runs` in the empty state: the shell shows that page.
    pub wants_rules: bool,
    /// `Make a house rule note`, from the empty state or from Rules and runs: the shell makes
    /// it and puts it in play.
    pub wants_house_rule_note: bool,
    /// Each tracker's history, by key: worked out when the ledger or the definitions change.
    history: HashMap<String, Vec<history::Row>>,
    /// The problems list, each with the house rule note it belongs to: worked out with the
    /// history.
    problems: Vec<(Option<Uuid>, String)>,
    /// The last `Remove` in a tracker's history, for its one Undo, by its entries' IDs.
    removed: crate::design::Results<history::HistoryOwner, history::Removed>,
    removed_rows: crate::design::results::FooterIndex<(PathBuf, Uuid)>,
    /// Why the last `Remove` or its Undo wrote nothing, for the reader of that note.
    history_reason: Option<(Uuid, Unrecorded)>,
}

impl Trackers {
    pub fn with_ids(next_id: fn() -> Uuid) -> Self {
        Self {
            next_id: Some(next_id),
            ..Self::default()
        }
    }

    /// Follow the campaign, its content and the ledger on disk. Called each frame; it reads the
    /// manifest only when the content changes, and the ledger at most once a second, and only
    /// while a note is in play.
    pub fn poll(
        &mut self,
        index: Option<Arc<dyn RuleSource>>,
        campaign: Option<&Campaign>,
        played: Option<Uuid>,
        timeline: Clock<'_>,
    ) {
        if self.played != played {
            self.played = played;
            self.settle_result();
        }
        let key = |campaign: &Campaign| (campaign.id, campaign.path.clone());
        if campaign.map(key) != self.campaign.as_ref().map(key) {
            *self = Self {
                campaign: campaign.cloned(),
                played,
                next_id: self.next_id,
                // The kept acts are scoped by campaign: another campaign does not see them, and
                // switching back finds each with its order.
                results: std::mem::take(&mut self.results),
                set_results: std::mem::take(&mut self.set_results),
                removed: std::mem::take(&mut self.removed),
                additions: std::mem::take(&mut self.additions),
                ..Self::default()
            };
        }
        let Some(campaign) = campaign else { return };
        self.follow_clock(timeline);
        if let Some(index) = index
            && self
                .index
                .as_ref()
                .is_none_or(|old| old.generation() != index.generation())
        {
            self.manifest = Some(index.manifest(campaign));
            self.index = Some(index);
            self.rules = self.rules_now();
            self.settle();
            self.last_check = None;
        }
        if self.rules.in_play()
            && self
                .last_check
                .is_none_or(|at| at.elapsed() >= CHECK_DISK_EVERY)
        {
            self.last_check = Some(Instant::now());
            self.read_disk();
        }
    }

    /// Follow the campaign's day count. The Timeline's count of changes says when it can have
    /// moved, so the day is worked out again only then, never in each frame.
    pub fn follow_clock(&mut self, timeline: Clock<'_>) {
        let seen = (
            timeline.changes,
            timeline.conflict,
            timeline.moved_under_edit.map(str::to_owned),
        );
        if self.clock_seen.as_ref() == Some(&seen) {
            return;
        }
        self.clock_seen = Some(seen);
        let today = today(&timeline);
        if today != self.today {
            self.today = today;
            self.settle();
        }
    }

    /// `Trackers.md` of the campaign, while one is open.
    pub fn ledger_path(&self) -> Option<PathBuf> {
        self.campaign
            .as_ref()
            .map(|campaign| ledger::path(&campaign.path))
    }

    /// Take the file's text when it changed. A file that cannot be read shows nothing old.
    pub fn read_disk(&mut self) {
        let Some(path) = self.ledger_path() else {
            return;
        };
        let bytes = match ledger::read_bytes(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.unreadable = Some(error);
                self.baseline = None;
                return;
            }
        };
        if self.baseline.as_ref() == Some(&bytes) {
            return;
        }
        // The file changed: the words of the last act that wrote nothing are old.
        self.reason = None;
        self.history_reason = None;
        match ledger::parse_bytes(bytes.as_deref()) {
            Ok(ledger) => {
                self.ledger = ledger;
                self.unreadable = None;
            }
            Err(error) => {
                self.ledger = Ledger::default();
                self.unreadable = Some(error);
            }
        }
        self.baseline = Some(bytes);
        self.settle();
    }

    /// Is a house rule note in play? With none, nothing about trackers shows anywhere.
    pub fn in_play(&self) -> bool {
        self.rules.in_play()
    }

    /// A rule, ledger change or schedule left out of the count can hide notices.
    pub fn due_incomplete(&self) -> bool {
        !self.rules.problems.is_empty()
            || !self.state.missing_lines.is_empty()
            || !self.state.overflowed.is_empty()
            || !self.state.too_many_days.is_empty()
    }

    /// The open notices, or none while the ledger or the definitions cannot be read.
    pub fn due(&self) -> usize {
        if self.in_play() && self.unreadable.is_none() && self.rules.unreadable.is_none() {
            self.state.due.len()
        } else {
            0
        }
    }

    pub fn campaign_root(&self) -> Option<PathBuf> {
        Some(self.campaign.as_ref()?.path.clone())
    }

    pub fn addition_key(&self, entry: &str) -> Option<(PathBuf, String)> {
        Some((self.campaign_root()?, entry.to_owned()))
    }

    pub fn added(&self) -> Option<&Added> {
        self.added_for(&self.newest.first()?.id)
    }

    pub fn added_for(&self, entry: &str) -> Option<&Added> {
        self.additions.get(&self.addition_key(entry)?)
    }

    /// The newest act of the session being played, with the entries one Undo takes back.
    pub fn newest(&self) -> &[Entry] {
        &self.newest
    }

    pub(crate) fn last_press_entries(&self) -> &[Entry] {
        &self.newest[..self.press_len]
    }

    /// A new settle: the count, and so its revision, moves on.
    pub(crate) fn count_settle(&mut self) {
        self.revision.revise(|settles| {
            *settles += 1;
            crate::design::memo::Changed::Yes
        });
    }

    /// Work the values, the notices, the histories and the newest act out of the ledger again.
    fn settle(&mut self) {
        self.state = replay(&self.rules, &self.ledger, &self.today);
        self.view.follow_resolutions(&self.ledger);
        self.first_due.clear();
        for notice in &self.state.due {
            self.view.reopen(&self.rules, notice);
            if let NoticeRef::Value { change, .. } = &notice.id {
                self.first_due
                    .entry(change.clone())
                    .or_insert_with(|| notice.id.clone());
            }
        }
        self.history = history::rows(&self.rules, &self.ledger, &self.state);
        self.problems = history::problems(&self.rules, &self.state);
        self.settle_result();
    }

    /// The newest act of the session being played, and the result line's words for it.
    fn settle_result(&mut self) {
        // The newest act's owner changes with it, also on a switch of the session played: a view
        // that keeps what it worked out by the revision works it out again.
        self.count_settle();
        self.newest = undo_target(&self.ledger, self.played).into();
        self.view.review = None;
        self.press_len = self
            .newest
            .iter()
            .take_while(|entry| entry.same_press(&self.newest[0]))
            .count();
        self.result = (!self.newest.is_empty()).then(|| {
            let press = self.last_press_entries();
            (
                label(&self.rules, &self.ledger, press),
                result_words(&self.rules, &self.ledger, &self.state, press),
            )
        });
        self.end_moved_sets();
        let Some(owner) = self.played_owner() else {
            return;
        };
        // Only a new act records, which issues its order. Selecting a session or a campaign again
        // finds its act kept, with the order it had.
        if self.result.is_none() {
            // Only a ledger as read can say the session has no act left; before the first read
            // (a campaign switched back) the kept act stays.
            if self.baseline.is_some() {
                self.results.owner_changed(&owner);
            }
        } else if self
            .results
            .get(&owner)
            .is_none_or(|shown| shown.value().1 != self.newest)
        {
            self.results.record(NewestAct(owner, self.newest.clone()));
        }
    }

    /// A typed value's result ends when the ledger as read no longer holds it as written, or
    /// holds a later entry on its line. Before the first read nothing ends.
    fn end_moved_sets(&mut self) {
        let (Some(campaign), Some(_), None) = (&self.campaign, &self.baseline, &self.unreadable)
        else {
            return;
        };
        if !self.set_results.is_empty() {
            let latest = latest(&self.ledger);
            self.set_results.end_unreachable(|SetKept(line, entries)| {
                line.root != campaign.path || set_holds(&latest, line, entries)
            });
        }
    }

    /// The typed value just written on `tracker`'s `instance`: the newest act, kept as that
    /// line's own result.
    fn record_set(&mut self, tracker: &str, instance: Option<&str>) {
        let Some(campaign) = &self.campaign else {
            return;
        };
        let line = SetLine {
            root: campaign.path.clone(),
            session: self.played,
            tracker: tracker.to_owned(),
            instance: instance.map(str::to_owned),
        };
        self.set_results.record(SetKept(line, self.newest.clone()));
    }

    /// `Undo` of a line's typed value: only while the ledger holds that value as written and
    /// nothing later on its line; else it writes nothing and says why.
    fn undo_set(&mut self, SetKept(line, expected): SetKept, from: &view::Asker) {
        // A different set on the same line may have replaced the one pressed before dispatch.
        if self
            .set_results
            .get(&line)
            .is_none_or(|shown| shown.value().1 != expected)
        {
            return;
        }
        let today = self.today.clone();
        let failed = crate::design::results::FailedAct::NotUndone {
            act: named(&label(&self.rules, &self.ledger, &expected)),
        };
        self.commit_played(from, failed, |rules, ledger, _| {
            if !set_holds(&latest(ledger), &line, &expected) {
                return Err(Refused::LedgerChanged);
            }
            let op = Op::Remove(expected.to_vec());
            if let Some(name) = orphaned(rules, &today, ledger, &ledger.apply(&op)?) {
                return Err(Refused::DependsOn(name));
            }
            Ok(op)
        });
    }

    /// The campaign and the session being played: the owner of the newest act's result.
    pub(crate) fn played_owner(&self) -> Option<Played> {
        self.campaign.as_ref().map(|campaign| Played {
            root: campaign.path.clone(),
            session: self.played,
        })
    }

    /// The press `from` made for its owner ([`view::Asker`]): the session it records under, while
    /// its campaign and session are the ones played now; else why it records nothing. The one
    /// reader of a write's session: no write reads the session played by itself.
    fn session_of(
        &self,
        from: &view::Asker,
        failed: &crate::design::results::FailedAct,
    ) -> Result<Option<Uuid>, Unrecorded> {
        match (&from.owner, self.played_owner()) {
            (Some(owner), Some(now)) if *owner == now => Ok(owner.session),
            // No campaign: the write finds no file, and says nothing (`commit`).
            (None, None) => Ok(None),
            _ => Err(Unrecorded::Refused(crate::design::results::Refusal::new(
                failed.clone(),
                crate::design::results::Cause::SessionChanged,
                crate::design::results::Recovery::PressAgain,
            ))),
        }
    }

    /// An act built from the values and notices of the file on disk, pressed by `from` (its view
    /// and its owner). Why it wrote nothing shows on that view's result line, and on no other.
    fn act(&mut self, act: Act<'_>, from: &view::Asker) {
        let today = self.today.clone();
        let next_id = self.next_id.unwrap_or(Uuid::new_v4);
        // What the act was, for its refusal: the action, the table, or the notice pressed.
        let failed = match &act {
            Act::Press { action, .. } => crate::design::results::FailedAct::NotRecorded {
                act: named(action.label),
            },
            Act::Roll { table, .. } => crate::design::results::FailedAct::NotRolled {
                table: named(self.rules.table_name(table)),
            },
            Act::Done { drawn, .. } | Act::Dismiss { drawn } | Act::DismissAll { drawn } => {
                crate::design::results::FailedAct::NotRecorded {
                    act: named(&drawn.name(&self.rules)),
                }
            }
            Act::Set { key, instance, .. } => crate::design::results::FailedAct::NotRecorded {
                // The act's label once recorded (`label`): `<tracker> change`.
                act: named(&format!(
                    "{} change",
                    place_name(&self.rules, key, *instance)
                )),
            },
        };
        self.commit_played(from, failed, |rules, ledger, session| {
            act.build(rules, ledger, &today, session, next_id)
        });
    }

    fn commit_played(
        &mut self,
        from: &view::Asker,
        failed: crate::design::results::FailedAct,
        build: impl FnOnce(&Rules, &Ledger, Option<Uuid>) -> Result<Op, Refused>,
    ) {
        let result = match self.session_of(from, &failed) {
            Ok(session) => self.commit(failed, |rules, ledger| build(rules, ledger, session)),
            Err(reason) => Err(Some(reason)),
        };
        if let Err(Some(reason)) = result {
            self.reason = Some((from.from.clone(), reason));
        }
    }

    /// The definitions in play as the files hold them now.
    fn rules_now(&self) -> Rules {
        match (&self.campaign, &self.manifest, &self.index) {
            (Some(campaign), Some(Ok(manifest)), Some(index)) => {
                rules_on_disk(campaign, manifest, index.as_ref())
            }
            (_, Some(Err(error)), _) => Rules::cannot_read(
                RulesFile::Manifest,
                format!("Campaign.md cannot be read: {error}"),
            ),
            _ => Rules::default(),
        }
    }

    /// Every act passes here. It reads the definitions in play and the ledger as the files hold
    /// them now. When a definition changed since the view drew it, or cannot be read, the act
    /// writes nothing and says why, and the view draws what the files hold. `Err(None)`: the
    /// ledger cannot be read, which the view and the reader say in place of the history.
    fn commit(
        &mut self,
        failed: crate::design::results::FailedAct,
        build: impl FnOnce(&Rules, &Ledger) -> Result<Op, Refused>,
    ) -> Result<(), Option<Unrecorded>> {
        let Some(campaign) = self.campaign.clone() else {
            return Err(None);
        };
        let rules = self.rules_now();
        let changed = !rules.same_definitions(&self.rules);
        let result = ledger::commit(&ledger::path(&campaign.path), |ledger| {
            if rules.unreadable.is_some() {
                return Err(Refused::RulesUnreadable(
                    rules.unreadable_file.unwrap_or(RulesFile::HouseRuleNote),
                ));
            }
            if changed {
                return Err(Refused::RulesChanged);
            }
            build(&rules, ledger)
        });
        let done = self.finish(failed, result);
        if changed {
            self.rules = rules;
            self.settle();
        }
        done
    }

    fn finish(
        &mut self,
        failed: crate::design::results::FailedAct,
        result: Result<(Vec<u8>, Ledger, Op), Fault>,
    ) -> Result<(), Option<Unrecorded>> {
        match result {
            Ok((bytes, ledger, op)) => {
                self.view.recorded(&op);
                self.baseline = Some(Some(bytes));
                self.ledger = ledger;
                self.unreadable = None;
                self.settle();
                // The newest act's words replace why an older one wrote nothing.
                self.reason = None;
                self.history_reason = None;
                Ok(())
            }
            Err(Fault::NotRead(error)) => {
                self.unreadable = Some(error);
                self.baseline = None;
                Err(None)
            }
            Err(Fault::Refused(cause)) => {
                // The view draws again from the file, and says why nothing was recorded.
                self.read_disk();
                Err(Some(Unrecorded::Refused(refusal(failed, cause))))
            }
            // Nothing waits: the value, the Due rows and the result line show what the file
            // holds now, also an edit made in Obsidian a moment before.
            Err(Fault::NotSaved(error)) => {
                self.read_disk();
                Err(Some(Unrecorded::NotSaved(error)))
            }
        }
    }

    /// A quick action, on the line of `instance`, named by its label alone: the tests' press. An
    /// amount is typed on Trackers, so a failed act opens Trackers' field again with it.
    #[cfg(feature = "test-support")]
    pub fn press(&mut self, key: &str, instance: Option<&str>, label: &str, asked: Option<i64>) {
        let from = self.asker(view::AskedIn::Trackers);
        self.press_at(key, instance, label.into(), asked, &from);
        if let Some(amount) = asked
            && self.reason.is_some()
            && let Some(quick) = self
                .rules
                .def(key)
                .and_then(|def| def.quick.iter().find(|quick| quick.label == label))
        {
            let action = ActionRef::of(key, instance, quick);
            self.view
                .ask_again(view::Asked::Amount(action), amount, from);
        }
    }

    /// A quick action, named by its label and, from a reference, what it does, asked for in
    /// view `from`. A view's press comes here through `view::Act::Press`, which opens its amount
    /// field again when the act recorded nothing.
    pub fn press_at(
        &mut self,
        key: &str,
        instance: Option<&str>,
        action: QuickRef<'_>,
        asked: Option<i64>,
        from: &view::Asker,
    ) {
        self.act(
            Act::Press {
                key,
                instance,
                action,
                asked,
            },
            from,
        );
    }

    /// The DM typed the value of a tracker's line: one `set` entry, with the Undo of any act.
    pub fn set_value(&mut self, key: &str, instance: Option<&str>, value: i64, from: &view::Asker) {
        self.act(
            Act::Set {
                key,
                instance,
                value,
            },
            from,
        );
    }

    /// A notice's `Roll <table>`: for the next name when the table names its rolls.
    pub fn roll_notice(&mut self, drawn: &Notice, table: &str, from: &view::Asker) {
        self.act(
            Act::Roll {
                drawn,
                table,
                typed: None,
            },
            from,
        );
    }

    /// `Done`: the ticked proposed changes and the notice's end, as one act.
    pub fn done(&mut self, drawn: &Notice, ticked: &[bool], from: &view::Asker) {
        self.act(Act::Done { drawn, ticked }, from);
    }

    /// `Dismiss`: the notice ends, and nothing is applied.
    pub fn dismiss(&mut self, drawn: &Notice, from: &view::Asker) {
        self.act(Act::Dismiss { drawn }, from);
    }

    /// `Dismiss all` on a day mark's row: each of its open days ends, as one act, and nothing is
    /// applied. The days must be the ones the row showed.
    pub fn dismiss_all(&mut self, drawn: &Notice, from: &view::Asker) {
        self.act(Act::DismissAll { drawn }, from);
    }

    /// `Undo: <label>`: these entries, exactly as the line named them, leave the ledger. When a
    /// later entry about a notice would then count for nothing, it writes nothing and names it.
    pub fn undo(&mut self, expected: &[Entry], from: &view::Asker) {
        let today = self.today.clone();
        let failed = crate::design::results::FailedAct::NotUndone {
            act: named(&label(&self.rules, &self.ledger, expected)),
        };
        self.commit_played(from, failed, |rules, ledger, session| {
            undo_op(rules, &today, ledger, session, expected)
        });
    }

    /// What a press in view `from` carries now, at the DM's event: the view, and the campaign
    /// and session played ([`view::Asker`]).
    pub fn asker(&self, from: view::AskedIn) -> view::Asker {
        view::Asker {
            from,
            owner: self.played_owner(),
        }
    }
}

#[cfg(feature = "test-support")]
#[path = "trackers/test_support.rs"]
mod test_support;
