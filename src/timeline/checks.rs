//! A journey's encounter checks: one roll on a marked table for each day or watch of a Travel
//! event, kept in that event's lines of `Timeline.md` by its offset from the journey's start.
//! The plan's Travel row and Timeline's detail column draw the same block from here.
use super::{Book, Check, DAY, Event, HOUR, Kind, clock_words, covers, read_duration};
use crate::design;
use crate::design::outcome::Sentence;
use crate::roll_table::{Per, Table};
use splat::execution::dice::Random;
use std::collections::BTreeMap;

/// A journey with more checks than this lists none: it is too long to roll here.
const MOST_CHECKS: usize = 31;
/// The most `Plan “…”` offers under one result.
pub const MOST_OFFERS: usize = 3;

/// What the DM asked for in a journey's checks. One press in a frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// `Roll for encounters`: the block, on the table that the earlier choices name.
    Start,
    /// A table from the menu, or `No checks`.
    Choose(Option<String>),
    /// A roll belongs to the journey and table shown when the DM made it.
    Roll(OnTable, Roll),
    /// `Clear` on a result: its label and its words.
    Clear(String, String),
    /// `Plan “<name>”` on a result that links an encounter or a group.
    Plan(Planned),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OnTable {
    journey: String,
    table: Option<String>,
}

impl OnTable {
    pub fn of(event: &Event) -> Self {
        Self {
            journey: event.id.clone(),
            table: event.checks_table.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Roll {
    /// A single offset, with a player's own roll when entered.
    One(u64, Option<i64>),
    /// Keep all open rows for the schedule check, but roll only empty fields.
    All(Batch),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Batch {
    waiting: Vec<u64>,
    empty: Vec<u64>,
}

impl Roll {
    pub fn offsets(&self) -> &[u64] {
        match self {
            Self::One(at, _) => std::slice::from_ref(at),
            Self::All(batch) => &batch.empty,
        }
    }
}

/// What `Plan “<name>”` acted on: the name, and the check the DM clicked it on, by its label
/// and words as read.
#[derive(Clone, Debug, PartialEq)]
pub struct Planned {
    pub name: String,
    pub check: (String, String),
}

impl Planned {
    /// The plan line's message.
    pub fn words(&self) -> String {
        plan_line_words(&self.name)
    }

    /// Whether this is the check the DM clicked.
    pub fn on(&self, check: &Check) -> bool {
        self.check.0 == check.label && self.check.1 == check.words
    }
}

/// The message of `Plan “<name>”`.
fn plan_line_words(name: &str) -> String {
    format!("“{name}” is in the plan.")
}

/// The mark that `Plan “<name>”` leaves at the end of its plan line, which no reader shows: the
/// journey, and the check as read (its offset, and the sum of its words). Starting the fight
/// reads it, so the fight is played at that check.
#[derive(Clone, Debug, PartialEq)]
pub struct RoadMark {
    journey: String,
    at: u64,
    sum: String,
}

const ROAD_MARK: &str = "<!-- splat:check ";

/// Why a fight planned from a check is not played at it, in the words of the run's notice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OffRoad {
    /// The check, or its journey, changed or went since the plan line; or the mark is not read.
    Changed,
    /// The journey is another session's: the line was carried over or copied.
    OtherSession,
    /// The note or `Timeline.md` cannot be read now.
    NotRead,
}

impl OffRoad {
    pub fn words(self) -> &'static str {
        match self {
            Self::Changed => "Its travel check changed, so this fight follows the last event.",
            Self::OtherSession => {
                "Its journey is in an earlier session, so this fight follows the last event."
            }
            Self::NotRead => {
                "Splat cannot read its travel check now, so this fight follows the last event."
            }
        }
    }
}

/// A plan line read for its mark: the line's own words, with the mark taken out and the text
/// before and after it kept byte for byte, and its mark, if it has one. Half a comment is no
/// mark and stays in the words; a whole one whose terms cannot be read is taken out of the
/// words and is no mark either: an ordinary line, an ordinary fight, and no notice.
pub struct MarkedLine {
    pub words: String,
    pub mark: Option<RoadMark>,
}

/// The one reader of a plan line's mark.
pub fn marked(line: &str) -> MarkedLine {
    let whole = line
        .split_once(ROAD_MARK)
        .and_then(|(before, rest)| Some((before, rest.split_once("-->")?)));
    let Some((before, (inner, after))) = whole else {
        return MarkedLine {
            words: line.to_owned(),
            mark: None,
        };
    };
    let term = |key: &str| {
        inner
            .split_whitespace()
            .find_map(|term| term.strip_prefix(key)?.strip_prefix('='))
    };
    let mark = (|| {
        Some(RoadMark {
            journey: term("journey")?.to_owned(),
            at: term("at")?.parse().ok()?,
            sum: term("sum")?.to_owned(),
        })
    })();
    MarkedLine {
        words: format!("{before}{after}"),
        mark,
    }
}

/// A note's words as readers show them: each line's words without its mark, byte for byte.
pub fn without_marks(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| marked(line).words)
        .collect()
}

impl RoadMark {
    /// The mark for a check of this journey, when its offset can be read.
    pub fn new(journey: &str, check: &Check) -> Option<Self> {
        Some(Self {
            journey: journey.to_owned(),
            at: check.at?,
            sum: words_sum(&check.words),
        })
    }

    /// The comment that ends the plan line.
    pub fn comment(&self) -> String {
        format!(
            "{ROAD_MARK}journey={} at={} sum={} -->",
            self.journey, self.at, self.sum
        )
    }

    /// Where the fight is played: in this session's journey at the check, while the journey
    /// still covers the check and the check is as the plan line read it. Else why not: the
    /// fight goes after the session's last event, as any fight does.
    pub fn place(
        &self,
        events: &[Event],
        session: Option<uuid::Uuid>,
    ) -> Result<super::Within, OffRoad> {
        let journey = events
            .iter()
            .find(|event| event.id == self.journey && event.kind == Kind::Travel)
            .ok_or(OffRoad::Changed)?;
        if !journey.is_in(session) {
            return Err(OffRoad::OtherSession);
        }
        let same = journey
            .checks
            .iter()
            .any(|check| check.at == Some(self.at) && words_sum(&check.words) == self.sum);
        (covers(journey, self.at) && same)
            .then(|| super::Within {
                journey: self.journey.clone(),
                at: self.at,
            })
            .ok_or(OffRoad::Changed)
    }

    /// The day the fight is played on, for its plan row: `Day 2 · Road to the ford`, counted
    /// as the check's name is. `starts` is the clock of `events`.
    pub fn day_words(
        &self,
        events: &[Event],
        starts: &[Option<u64>],
        session: Option<uuid::Uuid>,
    ) -> Option<String> {
        let within = self.place(events, session).ok()?;
        let at = events.iter().position(|event| event.id == within.journey)?;
        let minute = starts
            .get(at)?
            .unwrap_or(0)
            .saturating_add(within.at * HOUR);
        Some(format!(
            "Day {} · {}",
            minute / DAY + 1,
            events[at].label(0)
        ))
    }
}

/// The sum of a check's words, so a mark tells a check rolled again or edited from the one the
/// DM planned from: 64 bits of SHA-256, short enough that the mark stays one line in the note
/// and long enough that two different words do not meet by chance. Two rolls with the same
/// words are the same check.
fn words_sum(words: &str) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(words.as_bytes()))[..16].to_owned()
}

/// Whether this journey shows its checks: the DM chose `Roll for encounters` on it.
pub fn shown(event: &Event) -> bool {
    event.kind == Kind::Travel && (event.checks_table.is_some() || !event.checks.is_empty())
}

/// Whether a row's menu offers `Roll for encounters`: a journey with no checks yet, in a
/// campaign that has a marked table.
pub fn offered(event: &Event, tables: &[Table]) -> bool {
    event.kind == Kind::Travel && !shown(event) && !tables.is_empty()
}

/// The table a journey's checks start on. One table: that one. Several: the table of the
/// journey with checks that is latest on the Timeline, while that table is there. Else no
/// table, and the DM chooses. Never a key's name or a file's order.
pub fn first_table(events: &[Event], id: &str, tables: &[Table]) -> String {
    if let [table] = tables {
        return table.key.clone();
    }
    events
        .iter()
        .rev()
        .filter(|event| event.id != id && event.kind == Kind::Travel)
        .find_map(|event| event.checks_table.as_ref().filter(|key| !key.is_empty()))
        .filter(|key| tables.iter().any(|table| table.key == **key))
        .cloned()
        .unwrap_or_default()
}

/// The chosen table, when the campaign still has it.
pub fn chosen<'a>(event: &Event, tables: &'a [Table]) -> Option<&'a Table> {
    let key = event
        .checks_table
        .as_deref()
        .filter(|key| !key.is_empty())?;
    tables.iter().find(|table| table.key == key)
}

/// The length in minutes, when the clock can read it. Zero is a length.
fn minutes(length: &str) -> Option<u64> {
    read_duration(length.trim())
}

/// The offsets of a journey's checks, in hours: one at each whole interval from the start, and
/// none at the end, so a length of zero has none. An empty length, or one the clock cannot read,
/// has one. Too many is a count.
pub fn offsets(length: &str, every: u64) -> Result<Vec<u64>, usize> {
    let Some(minutes) = minutes(length) else {
        return Ok(vec![0]);
    };
    let count = minutes.div_ceil(HOUR).div_ceil(every);
    if count > MOST_CHECKS as u64 {
        return Err(count as usize);
    }
    Ok((0..count).map(|at| at * every).collect())
}

/// A check's name, read from the clock: `Day 3` for a day, `Day 3, 08:00` for a watch or for
/// hours. A journey before the first day counts its own days from one.
pub fn name(start: Option<u64>, at: u64, per: &Per) -> String {
    let Some(offset) = at.checked_mul(HOUR) else {
        return format!("Check at {at}h");
    };
    let minute = start.unwrap_or(0).saturating_add(offset);
    match per {
        Per::Day | Per::NotRead(_) => format!("Day {}", minute / DAY + 1),
        Per::Watch | Per::Hours(_) => clock_words(minute),
    }
}

/// The Undo of `Encounter checks added to this journey.`
const UNDO_CHECKS: design::outcome::UndoStep = design::outcome::UndoStep::words("Undo checks");

/// The event owns this result in the book. Both pages read that one entry and
/// send back its ticket, so an old button cannot undo a newer roll.
pub struct Done {
    before: Checks,
    words: Sentence,
    undo: design::outcome::UndoStep,
}

/// The complete set of fields a checks action can write or restore.
struct Checks {
    table: Option<String>,
    rolls: Vec<Check>,
}

impl Checks {
    fn of(event: &Event) -> Self {
        Self {
            table: event.checks_table.clone(),
            rolls: event.checks.clone(),
        }
    }

    fn replace(self, event: &mut Event) -> Self {
        Self {
            table: std::mem::replace(&mut event.checks_table, self.table),
            rolls: std::mem::replace(&mut event.checks, self.rolls),
        }
    }
}

impl Done {
    pub(super) fn restore(self, event: &mut Event) {
        self.before.replace(event);
    }
}

/// The whole label is the button's name. The block shows its short form.
pub fn result_line(
    book: &Book,
    id: &str,
) -> Option<(design::outcome::plain::PlainLine<()>, String)> {
    use design::outcome::{PaneFrame, Said};
    let shown = book.checks_done(id)?;
    let done = shown.value().checks()?;
    let line = shown
        .outcome(&PaneFrame::new(), |_| {
            Said::new(done.words.clone())
                .undo(done.undo.clone().pressed_as(()))
                .into()
        })
        .into_plain();
    Some((line, done.undo.short()))
}

/// Change one journey's checks and record the inverse before saving. Every
/// change must return a result with Undo. No change keeps the previous result.
pub fn apply(book: &mut Book, id: &str, act: &Act, tables: &[Table]) -> Result<bool, String> {
    use design::outcome::{UndoStep, Verb};
    let index = book
        .position(id)
        .ok_or("This journey is gone from the Timeline.")?;
    let event = &book.events()[index];
    if event.kind != Kind::Travel {
        return Err("This event is no longer a journey.".into());
    }
    // Stage the whole change. A failed roll cannot leave a half-written batch.
    let mut next = Checks::of(event);
    let mut random = Random::seeded(crate::hermetic::new_uuid().as_u128() as u64);
    let mut add = |table: &Table, at: u64, typed: Option<i64>| -> Result<(), String> {
        let (value, row) = table.roll(typed)?.draw(&mut random)?;
        // The words as the table has them, links and all, so the result can still name them.
        let row = table.linked_words(value).map_or(row, str::to_owned);
        let place = next
            .rolls
            .iter()
            .position(|check| check.at.is_some_and(|other| other > at))
            .unwrap_or(next.rolls.len());
        next.rolls
            .insert(place, Check::new(at, format!("{value} · {row}")));
        Ok(())
    };
    let (words, undo) = match act {
        Act::Start => {
            if !offered(event, tables) {
                return Ok(false);
            }
            next.table = Some(first_table(book.events(), id, tables));
            (
                crate::sentence!("Encounter checks added to this journey."),
                UNDO_CHECKS,
            )
        }
        Act::Choose(Some(key)) => {
            next.table = Some(key.clone());
            (
                crate::sentence!("Changed the encounter table."),
                UndoStep::of(Verb::Change, "table"),
            )
        }
        Act::Choose(None) if !event.checks.is_empty() => {
            return Err("Clear the results first.".to_owned());
        }
        Act::Choose(None) => {
            next.table = None;
            (
                crate::sentence!("Removed encounter checks."),
                UndoStep::of(Verb::Remove, "encounter checks"),
            )
        }
        Act::Roll(owner, roll) => {
            let table = chosen(event, tables).ok_or("Choose a table first.")?;
            let schedule = offsets(&book.length.words(event), table.per.hours());
            let open = waiting(event, schedule.as_deref().unwrap_or_default());
            let current = match roll {
                Roll::One(at, _) => open.contains(at),
                Roll::All(batch) => batch.waiting == open,
            };
            if *owner != OnTable::of(event) || !current {
                return Err("The travel checks changed. Check the journey and roll again.".into());
            }
            match roll {
                Roll::One(at, typed) => add(table, *at, *typed)?,
                Roll::All(batch) => {
                    for at in &batch.empty {
                        add(table, *at, None)?;
                    }
                }
            }
            let rolled = design::count(roll.offsets().len(), "travel check", "travel checks");
            // The Undo names what its result names (M9): `Undo roll 3 travel checks`.
            (
                crate::sentence!("{} rolled.", rolled.clone()),
                UndoStep::of(Verb::Roll, rolled),
            )
        }
        Act::Clear(label, words) => {
            let at = next
                .rolls
                .iter()
                .position(|check| check.label == *label && check.words == *words)
                .ok_or("That check changed on disk.")?;
            next.rolls.remove(at);
            (
                crate::sentence!("Check cleared."),
                UndoStep::of(Verb::Clear, label.clone()),
            )
        }
        Act::Plan(_) => return Ok(false),
    };
    if event.checks_table == next.table && event.checks == next.rolls {
        return Ok(false);
    }
    let before = next.replace(&mut book.events[index]);
    book.touch();
    book.record_checks(
        id,
        Done {
            before,
            words,
            undo,
        },
    );
    book.save();
    Ok(true)
}

/// What one open block needs from its page.
pub struct View<'a> {
    pub event: &'a Event,
    /// The clock's minute at the journey's start, when a day sets it.
    pub start: Option<u64>,
    /// The length as the DM typed it, saved or not.
    pub length: &'a str,
    pub tables: &'a [Table],
    /// For a name that a result links: nothing when it is not an encounter or a group, else
    /// whether the plan has a row still to come for it.
    pub planned: &'a dyn Fn(&str) -> Option<bool>,
    /// Round 29 G142: the check just rolled, by its offset: its row (the result and its offer
    /// lines) scrolls least into view, once.
    pub reveal: Option<u64>,
}

/// What the DM typed in one block: a roll for each line, and the last line's fault.
#[derive(Default)]
pub struct State {
    owner: OnTable,
    typed: BTreeMap<u64, String>,
    select_error: Option<u64>,
    problem: Option<(Option<u64>, String)>,
}

impl State {
    /// A number typed for one table must never roll on another.
    pub fn follow(&mut self, owner: OnTable) {
        if self.owner != owner {
            *self = Self {
                owner,
                ..Default::default()
            };
        }
    }

    /// An act that could not happen says why on its line.
    pub fn failed(&mut self, act: &Act, error: String) {
        let at = match act {
            Act::Roll(_, Roll::One(at, _)) => Some(*at),
            _ => None,
        };
        self.problem = Some((at, error));
    }

    pub fn clear_problem(&mut self) {
        self.problem = None;
    }

    /// The roll typed for the line at `at`, so far.
    pub fn typed(&self, at: u64) -> &str {
        self.typed.get(&at).map_or("", String::as_str)
    }

    /// Make the same choice for the label and the press. A typed value, even
    /// one that needs correction, reserves its row for the DM.
    pub fn batch(&self, waiting: &[u64]) -> Option<Roll> {
        if waiting.len() < 2 {
            return None;
        }
        let empty: Vec<_> = waiting
            .iter()
            .copied()
            .filter(|&at| self.typed(at).trim().is_empty())
            .collect();
        (!empty.is_empty()).then(|| {
            Roll::All(Batch {
                waiting: waiting.to_vec(),
                empty,
            })
        })
    }

    /// The DM typed in the line at `at`.
    pub fn set_typed(&mut self, owner: &OnTable, at: u64, words: &str) {
        if *owner != self.owner {
            return;
        }
        if self.problem().is_some_and(|(line, _)| line == Some(at)) {
            self.clear_problem();
        }
        words.clone_into(self.typed.entry(at).or_default());
    }

    /// Enter in the line at `at`: its typed roll, when it is a whole number; else its line says
    /// why. Only accepting the roll clears these words.
    pub fn enter(&mut self, owner: &OnTable, at: u64) -> Option<Act> {
        if *owner != self.owner {
            return None;
        }
        let typed = self.typed.entry(at).or_default();
        match design::parse_signed(typed) {
            Some(value) => Some(Act::Roll(owner.clone(), Roll::One(at, Some(value)))),
            None if typed.trim().is_empty() => None,
            None => {
                self.problem = Some((Some(at), "Type a whole number.".into()));
                None
            }
        }
    }

    pub fn submitted(&mut self, owner: &OnTable, at: u64) {
        if *owner != self.owner {
            return;
        }
        if self.problem().is_some_and(|(line, _)| line == Some(at)) {
            self.select_error = Some(at);
        } else {
            self.typed.remove(&at);
        }
    }

    pub fn select_error(&mut self, at: u64) -> bool {
        self.select_error.take_if(|line| *line == at).is_some()
    }

    /// The fault of the last act: on the line at its offset, or (`None`) on the block.
    pub fn problem(&self) -> Option<(Option<u64>, &str)> {
        self.problem
            .as_ref()
            .map(|(at, words)| (*at, words.as_str()))
    }
}

/// A journey's checks block as rows, before any drawing: each line (its name, its result or
/// none, its offset), the results that are no longer on a line (with their names), why a roll is
/// blocked, how many checks a journey too long to roll has, and the lines that wait for a roll.
pub struct Block<'a> {
    pub table: Option<&'a Table>,
    pub rows: Vec<(String, Option<&'a Check>, u64)>,
    pub outside: Vec<(String, &'a Check)>,
    pub blocked: Option<&'static str>,
    pub too_many: Option<usize>,
    pub waiting: Vec<u64>,
}

/// Both drawing and acting use the same open slots, including a pending length.
fn waiting(event: &Event, schedule: &[u64]) -> Vec<u64> {
    schedule
        .iter()
        .copied()
        .filter(|at| !event.checks.iter().any(|check| check.at == Some(*at)))
        .collect()
}

/// The block's rows (`Block`), worked out from the journey as the DM sees it.
pub fn block<'a>(view: &View<'a>) -> Block<'a> {
    let table = chosen(view.event, view.tables);
    let per = table.map_or(Per::Day, |table| table.per.clone());
    let every = per.hours();
    let length = minutes(view.length);
    let blocked = match table {
        None => Some("Choose a table first."),
        Some(table) if table.problem.is_some() => Some("Cannot roll"),
        Some(_) => None,
    };
    let named = |at: u64| {
        if length.is_none() && at == 0 {
            "This journey".to_owned()
        } else {
            name(view.start, at, &per)
        }
    };
    let schedule = offsets(view.length, every);
    let listed = schedule.as_deref().unwrap_or_default();
    let placed = |check: &Check| {
        check.at.is_some_and(|at| match &schedule {
            Ok(listed) => listed.contains(&at),
            Err(_) => super::check_fits(at, every, length),
        })
    };
    // Each result on its line, or a line to roll, in the journey's order.
    let mut rows: Vec<(String, Option<&Check>, u64)> = Vec::new();
    for at in listed {
        let results: Vec<&Check> = view
            .event
            .checks
            .iter()
            .filter(|check| check.at == Some(*at))
            .collect();
        if results.is_empty() {
            rows.push((named(*at), None, *at));
        }
        rows.extend(
            results
                .into_iter()
                .map(|check| (named(*at), Some(check), *at)),
        );
    }
    if schedule.is_err() {
        let mut far: Vec<&Check> = view.event.checks.iter().filter(|c| placed(c)).collect();
        far.sort_by_key(|check| check.at);
        rows.extend(far.into_iter().map(|check| {
            let at = check.at.unwrap_or_default();
            (named(at), Some(check), at)
        }));
    }
    let outside = view
        .event
        .checks
        .iter()
        .filter(|check| !placed(check))
        .map(|check| {
            let label = check
                .at
                .map_or_else(|| check.label.clone(), |at| name(view.start, at, &per));
            (label, check)
        })
        .collect();
    let waiting = waiting(view.event, listed);
    Block {
        table,
        rows,
        outside,
        blocked,
        too_many: schedule.err(),
        waiting,
    }
}

/// A repeated heading needs its file. A repeated heading in one file also needs its key.
pub fn table_labels(tables: &[Table]) -> Vec<String> {
    let mut names = std::collections::HashMap::new();
    let mut files = std::collections::HashMap::new();
    for table in tables {
        *names.entry(table.name()).or_insert(0) += 1;
        *files.entry((table.name(), &table.path)).or_insert(0) += 1;
    }
    tables
        .iter()
        .map(|table| {
            let name = table.name();
            if names[name] == 1 {
                name.to_owned()
            } else if files[&(name, &table.path)] == 1 {
                format!("{name} · {}", table.path)
            } else {
                format!("{name} · {} · {}", table.path, table.key)
            }
        })
        .collect()
}

/// The table menu's word: the chosen table's name, `Table not found`, or `Choose a table`; and
/// the dice words after it (`1d20 each day`) once a table is chosen.
pub fn table_words(view: &View<'_>) -> (String, Option<String>) {
    let table = chosen(view.event, view.tables);
    let word = match (table, view.event.checks_table.as_deref()) {
        (Some(table), _) => view
            .tables
            .iter()
            .position(|entry| entry.key == table.key)
            .map(|at| table_labels(view.tables).swap_remove(at))
            .unwrap_or_else(|| table.name().to_owned()),
        (None, None) if !shown(view.event) => "No checks".to_owned(),
        (None, Some(key)) if !key.is_empty() => "Table not found".to_owned(),
        _ => "Choose a table".to_owned(),
    };
    (
        word,
        table.map(|table| format!("{} {}", table.dice, table.per.words())),
    )
}

/// The names a result links that the plan can take (an encounter or a group), at most
/// `MOST_OFFERS`, each with whether the plan has a row still to come for it.
pub fn offers(check: &Check, view: &View<'_>) -> Vec<(String, bool)> {
    let mut names = crate::sessions::linked_names(&check.words);
    names.retain(|name| (view.planned)(name).is_some());
    names
        .into_iter()
        .take(MOST_OFFERS)
        .map(|name| {
            let planned = (view.planned)(&name) == Some(true);
            (name, planned)
        })
        .collect()
}

/// The span of the journey on the clock, for the line under **How long**.
pub fn span(start: Option<u64>, length: &str) -> Option<String> {
    let start = start?;
    let end = start.saturating_add(minutes(length).filter(|minutes| *minutes > 0)?);
    Some(format!("{} to {}", clock_words(start), clock_words(end)))
}

/// **How long** keeps the words and original length for each journey. Opening
/// the app does not give a recovered field focus or trigger its blur action.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LengthDraft {
    typing: Option<String>,
    lines: BTreeMap<String, (String, String)>,
}

impl Book {
    pub fn recover(&mut self, drafts: &mut splat_content::recovery::Drafts) {
        if self.path().is_none() {
            return;
        }
        self.recover_failed_edits(drafts);
        let (lengths, saved) = drafts.claim(
            &self.draft_editor,
            splat_content::recovery::Kind::JOURNEY_LENGTHS,
        );
        if let Some(lines) = saved {
            self.length.lines = lines;
        }
        lengths.changes(drafts, !self.length.lines.is_empty(), || &self.length.lines);
    }
}

/// What a length's field did to its event this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Taken {
    /// Nothing reached the event.
    Nothing,
    /// The event took the typed length.
    Length,
    /// The event took the typed length, but the file had changed its length meanwhile: saving
    /// waits for the DM's choice, as for any edit made on both sides.
    OverDisk,
}

impl LengthDraft {
    pub fn draft(&self, id: &str) -> Option<&(String, String)> {
        self.lines.get(id)
    }

    pub fn discard(&mut self, id: &str, seen: &(String, String)) -> bool {
        if self.draft(id) != Some(seen) {
            return false;
        }
        self.lines.remove(id);
        if self.typing.as_deref() == Some(id) {
            self.typing = None;
        }
        true
    }

    pub fn restore(&mut self, id: String, draft: (String, String)) -> bool {
        if self.pending(&id) {
            return false;
        }
        self.lines.insert(id, draft);
        true
    }

    pub fn journeys(&self) -> impl Iterator<Item = &str> {
        self.lines.keys().map(String::as_str)
    }

    /// The words in view for this event: the typed ones while it has a draft.
    pub fn pending(&self, id: &str) -> bool {
        self.lines.contains_key(id)
    }

    pub fn words(&self, event: &Event) -> String {
        self.lines
            .get(&event.id)
            .map_or(&event.duration, |(words, _)| words)
            .clone()
    }

    /// The event takes the typed words.
    fn take(&mut self, event: &mut Event) -> Taken {
        let Some((words, base)) = self.lines.remove(&event.id) else {
            return Taken::Nothing;
        };
        if self.typing.as_ref() == Some(&event.id) {
            self.typing = None;
        }
        if words == event.duration {
            return Taken::Nothing;
        }
        let outside = event.duration != base;
        event.duration = words;
        if outside {
            Taken::OverDisk
        } else {
            Taken::Length
        }
    }

    /// Words typed in **How long** of `event` while it has focus: the draft holds them, with the
    /// length the event had when the typing began (for a field drawn by another UI).
    pub fn type_words(&mut self, event: &Event, words: &str) {
        self.typing = Some(event.id.clone());
        let (typed, _) = self
            .lines
            .entry(event.id.clone())
            .or_insert_with(|| (String::new(), event.duration.clone()));
        words.clone_into(typed);
    }
}

/// Enter in **How long** of the journey `id`, or focus gone elsewhere: the event takes the typed
/// length, as the field does when it loses focus.
pub fn commit_length(book: &mut Book, id: &str) {
    if book.length.lines.contains_key(id)
        && let Some(at) = book.position(id)
    {
        let taken = book.length.take(&mut book.events[at]);
        note_taken(book, taken);
    }
}

/// Note what a length's field did: a new length is an edit; one typed over a newer length
/// from the file waits for the DM's choice.
fn note_taken(book: &mut Book, taken: Taken) {
    match taken {
        Taken::Nothing => {}
        Taken::Length => book.touch(),
        Taken::OverDisk => book.edited_over_disk(),
    }
}

/// A length typed for a journey whose held field is no longer in view: its event takes it, as
/// the field would have when it lost focus. `open` is the place in the list of the event whose
/// form is in view, as the page resolved it; a page that goes out of view settles with none.
/// Only a journey that shows its checks holds a typed length, so a draft for an event without
/// them settles too. A frame that keeps the draft reads that one event, never the list.
pub fn settle_length(book: &mut Book, open: Option<usize>) {
    let held = open
        .and_then(|at| book.events().get(at))
        .filter(|event| shown(event))
        .map(|event| event.id.as_str());
    if let Some(id) = book.length.typing.as_deref()
        && Some(id) != held
    {
        let id = id.to_owned();
        commit_length(book, &id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roll_table::RollRow;

    /// F9, W5-D1: the plan line's mark names the journey and the check as read. It places the
    /// fight only while that journey of this session still covers that check, unchanged; else
    /// it says why. The one reader keeps the line's words before and after the mark.
    #[test]
    fn w5_d1_a_road_mark_places_the_fight_only_at_the_check_it_read() {
        let session = Some(uuid::Uuid::from_u128(1));
        let mut road = journey("t-road", Some("road"));
        road.set_own_session(session);
        road.duration = "2 days".into();
        road.checks = vec![Check::new(
            24,
            "16 · [[Wolf Pack]] wait near mile 53628.".into(),
        )];
        let mark = RoadMark::new("t-road", &road.checks[0]).unwrap();
        let line = format!("- [[Wolf Pack]] {}", mark.comment());
        let read = marked(&line);
        assert_eq!(
            (read.words.as_str(), read.mark),
            ("- [[Wolf Pack]] ", Some(mark.clone()))
        );
        // Review of PR 284, finding 1: the DM's words after the mark are the line's words.
        let read = marked(&format!("{line} Bring silver weapons."));
        assert_eq!(read.words, "- [[Wolf Pack]]  Bring silver weapons.");
        assert_eq!(read.mark, Some(mark.clone()));
        // Half a mark is no mark: the line's words as they are.
        let half = "- [[Wolf Pack]] <!-- splat:check journey=t-road at=24";
        assert_eq!(
            (marked(half).words.as_str(), marked(half).mark),
            (half, None)
        );
        assert_eq!(marked("- [[Wolf Pack]]").mark, None);
        let unread = marked("- [[Wolf Pack]] <!-- splat:check at=x -->");
        assert_eq!(
            (unread.words.as_str(), unread.mark),
            ("- [[Wolf Pack]] ", None),
            "a whole mark that cannot be read is no mark, and no reader shows it"
        );
        let within = super::super::Within {
            journey: "t-road".into(),
            at: 24,
        };
        let day = event_with(Kind::Day);
        let events = |road: &Event| vec![day.clone(), road.clone()];
        let starts = |road: &Event| super::super::clock(&events(road));
        assert_eq!(mark.place(&events(&road), session), Ok(within));
        assert_eq!(
            mark.day_words(&events(&road), &starts(&road), session)
                .as_deref(),
            Some("Day 2 · Travel")
        );
        assert_eq!(
            mark.day_words(&events(&road), &[Some(0), Some(u64::MAX)], session),
            Some(format!("Day {} · Travel", u64::MAX / DAY + 1))
        );
        // Rolled again, or edited in Obsidian: other words. Finding 4: these two words share
        // the first eight digits of their sum.
        let mut changed = road.clone();
        changed.checks[0].words = "16 · [[Wolf Pack]] wait near mile 92050.".into();
        // Cleared.
        let mut cleared = road.clone();
        cleared.checks.clear();
        // Shortened, so the check is outside the journey now.
        let mut short = road.clone();
        short.duration = "1 day".into();
        // Finding 4: a check at offset zero of a journey made zero long.
        let mut zero = road.clone();
        zero.duration = "0 hours".into();
        zero.checks = vec![Check::new(0, "16 · [[Wolf Pack]] wait.".into())];
        let zero_mark = RoadMark::new("t-road", &zero.checks[0]).unwrap();
        assert!(!covers(&zero, 0) && covers(&road, 0) && !covers(&road, 48));
        let mut unknown = zero.clone();
        unknown.duration = String::new();
        assert!(
            covers(&unknown, 0),
            "the one check of a journey of no known length"
        );
        assert!(zero_mark.place(&events(&unknown), session).is_ok());
        // Another session's journey: a fight carried over is played tonight.
        let mut other = road.clone();
        other.set_own_session(Some(uuid::Uuid::from_u128(2)));
        for (case, mark, road, why) in [
            ("rolled again", &mark, changed, OffRoad::Changed),
            ("cleared", &mark, cleared, OffRoad::Changed),
            ("shortened", &mark, short, OffRoad::Changed),
            ("zero long", &zero_mark, zero, OffRoad::Changed),
            ("another session", &mark, other, OffRoad::OtherSession),
        ] {
            assert_eq!(mark.place(&events(&road), session), Err(why), "{case}");
            assert_eq!(
                mark.day_words(&events(&road), &starts(&road), session),
                None,
                "{case}"
            );
        }
        assert_eq!(
            mark.place(&[day], session),
            Err(OffRoad::Changed),
            "the journey is gone"
        );
    }

    fn event_with(kind: Kind) -> Event {
        let mut event = journey("t-day", None);
        event.kind = kind;
        event
    }

    fn table(key: &str, heading: &str, per: Per) -> Table {
        Table {
            key: key.into(),
            dice: "1d20".into(),
            path: "Road.md".into(),
            heading: Some(heading.into()),
            per,
            problem: None,
            rows: vec![
                RollRow {
                    min: 1,
                    max: 14,
                    text: "Nothing stirs.".into(),
                },
                RollRow {
                    min: 15,
                    max: 20,
                    text: "Wolf Pack pick up the trail.".into(),
                },
            ],
            markup: vec![
                "Nothing stirs.".into(),
                "[[Wolf Pack]] pick up the trail.".into(),
            ],
        }
    }

    fn journey(id: &str, key: Option<&str>) -> Event {
        let mut event = Event::new(id.into(), Kind::Travel, None);
        event.checks_table = key.map(str::to_owned);
        event
    }

    #[test]
    fn t11_9_one_check_at_each_whole_interval_and_none_at_the_end() {
        assert_eq!(offsets("2 days", 24), Ok(vec![0, 24]));
        assert_eq!(offsets("2 days", 8), Ok(vec![0, 8, 16, 24, 32, 40]));
        assert_eq!(offsets("36 hours", 24), Ok(vec![0, 24]));
        for length in ["", "a while"] {
            assert_eq!(offsets(length, 24), Ok(vec![0]), "{length}");
        }
        // Shorter than one interval: the check at its start. Zero: none, as none is at the end.
        assert_eq!(offsets("1 hour", 24), Ok(vec![0]));
        assert_eq!(offsets("0 days", 24), Ok(vec![]));
        assert_eq!(offsets("10 days", 1), Err(240));
        assert_eq!(offsets("2 days", 1 << 62), Ok(vec![0]));
        assert_eq!(
            name(None, 1 << 62, &Per::Day),
            "Check at 4611686018427387904h"
        );
        let last = clock_words(u64::MAX);
        assert_eq!(
            (
                name(Some(u64::MAX), 1, &Per::Watch),
                span(Some(u64::MAX), "1 hour")
            ),
            (last.clone(), Some(format!("{last} to {last}")))
        );
        assert_eq!(name(Some(2 * DAY + 8 * HOUR), 24, &Per::Day), "Day 4");
        assert_eq!(
            name(Some(2 * DAY + 8 * HOUR), 8, &Per::Watch),
            "Day 3, 16:00"
        );
        assert_eq!(name(None, 24, &Per::Day), "Day 2");
        assert_eq!(
            span(Some(2 * DAY + 8 * HOUR), "2 days").as_deref(),
            Some("Day 3, 08:00 to Day 5, 08:00")
        );
    }

    #[test]
    fn t11_9_a_length_typed_over_a_newer_one_from_disk_waits_for_a_choice() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Book::default();
        book.open(Some(dir.path()));
        let id = book.add(Kind::Travel, None);
        book.save();
        let mut draft = LengthDraft::default();
        draft.type_words(&book.events()[0], "2 days");
        // Typed against the length the event had: an edit.
        let taken = draft.clone().take(&mut book.events()[0].clone());
        book.length = draft;
        assert_eq!(taken, Taken::Length);
        // Recovery restores the field. Only the DM commits the recovered words.
        let mut drafts = splat_content::recovery::Drafts::default();
        book.recover(&mut drafts);
        drafts.restart();
        let mut book = Book::default();
        book.open(Some(dir.path()));
        book.recover(&mut drafts);
        drafts.finish();
        let moved = tempfile::tempdir().unwrap();
        splat_campaign::file_batch::move_new(
            book.path().unwrap(),
            &moved.path().join(super::super::FILE),
        )
        .unwrap();
        book.open(Some(moved.path()));
        book.events_mut()[0].duration = "3 days".into();
        book.recover(&mut drafts);
        settle_length(&mut book, None);
        assert_eq!(book.length.words(&book.events()[0]), "2 days");
        assert_eq!(book.events()[0].duration, "3 days");
        assert!(!book.unsaved());
        commit_length(&mut book, &id);
        book.recover(&mut drafts);
        // The held field is gone. Its words now belong to the unresolved file edit.
        assert_eq!(
            drafts.keys(""),
            [splat_content::recovery::key::TIMELINE_FAILED]
        );
        assert_eq!(book.length, LengthDraft::default());
        assert!(book.conflict() && book.events()[0].duration == "2 days");
        // With its form open, a journey that shows its checks holds the typed length. One whose
        // checks went (an edit in Obsidian) holds none: its field changes the event as typed.
        let mut typed = LengthDraft::default();
        typed.type_words(&book.events()[0], "4 days");
        book.events_mut()[0].checks_table = Some("road".into());
        book.length = typed.clone();
        settle_length(&mut book, Some(0));
        assert_eq!(book.length, typed);
        book.events_mut()[0].checks_table = None;
        settle_length(&mut book, Some(0));
        assert_eq!(book.length, LengthDraft::default());
        assert_eq!(book.events()[0].duration, "4 days");
    }

    /// V4, V22: the table menu says the chosen table's name, and the dice words after it say the
    /// dice and the interval (the GPUI form draws them after `·` or on a line of their own).
    #[test]
    fn t11_9_the_table_menu_and_its_dice_words() {
        let tables = [table("road", "On the road", Per::Day)];
        let event = journey("journey", Some("road"));
        let view = View {
            event: &event,
            start: None,
            length: "",
            tables: &tables,
            planned: &|_| None,
            reveal: None,
        };
        assert_eq!(
            table_words(&view),
            ("On the road".to_owned(), Some("1d20 each day".to_owned()))
        );
        let mut other = table("ice", "On the road", Per::Day);
        other.path = "Ice.md".into();
        let duplicates = [
            tables[0].clone(),
            table("dusk", "On the road", Per::Day),
            other,
        ];
        assert_eq!(
            table_labels(&duplicates),
            [
                "On the road · Road.md · road",
                "On the road · Road.md · dusk",
                "On the road · Ice.md"
            ]
        );
        let event = journey("journey", Some("gone"));
        let view = View {
            event: &event,
            ..view
        };
        assert_eq!(table_words(&view), ("Table not found".to_owned(), None));
    }

    #[test]
    fn t11_10_the_first_table_follows_the_four_cases_never_a_key_or_file_order() {
        let road = table("road", "On the road", Per::Day);
        let sea = table("sea", "At sea", Per::Watch);
        let alone = [road.clone()];
        let both = [road.clone(), sea.clone()];
        let earlier = [
            journey("a", Some("sea")),
            journey("b", Some("road")),
            journey("c", Some("")),
            journey("this", None),
        ];
        // One marked table: that one, whatever came before.
        assert_eq!(first_table(&earlier, "this", &alone), "road");
        // Several: the latest journey on the Timeline with a chosen table.
        assert_eq!(first_table(&earlier, "this", &both), "road");
        let mut moved = earlier.clone();
        moved.swap(0, 1);
        assert_eq!(first_table(&moved, "this", &both), "sea");
        // Several and no earlier choice, or an earlier choice whose table is gone: none.
        assert_eq!(first_table(&earlier[2..], "this", &both), "");
        assert_eq!(
            first_table(&earlier, "this", &[sea, table("x", "X", Per::Day)]),
            ""
        );
    }

    #[test]
    fn t11_9_acts_keep_results_through_a_new_length_and_undo_their_own_step() {
        let dir = tempfile::tempdir().unwrap();
        let mut book = Book::default();
        book.open(Some(dir.path()));
        let id = book.add(Kind::Travel, None);
        let other = book.add(Kind::Travel, None);
        book.events_mut()[0].duration = "3 days".into();
        let tables = [table("road", "On the road", Per::Day)];
        let result = |book: &Book| result_line(book, &id).unwrap().0;
        let ticket = |book: &Book| result(book).press_undo().unwrap().ticket.unwrap();
        assert!(apply(&mut book, &id, &Act::Start, &tables).unwrap());
        let started = ticket(&book);
        assert_eq!(
            result(&book).words,
            "Encounter checks added to this journey."
        );
        assert_eq!(book.events()[0].checks_table.as_deref(), Some("road"));
        let road = OnTable::of(&book.events()[0]);
        let batch = Act::Roll(road.clone(), State::default().batch(&[0, 24]).unwrap());
        let third = |value| Act::Roll(road.clone(), Roll::One(48, Some(value)));
        assert!(
            apply(&mut book, &id, &batch, &tables).is_err(),
            "a stale Roll all missed day three"
        );
        let journey = book.events()[0].clone();
        book.length.type_words(&journey, "2 days");
        assert!(
            apply(&mut book, &id, &third(16), &tables).is_err(),
            "day three is outside the draft"
        );
        crate::hermetic::closed::repeatable_uuids(5);
        assert!(apply(&mut book, &id, &batch, &tables).unwrap());
        let rolled = ticket(&book);
        assert!(
            apply(&mut book, &id, &batch, &tables).is_err(),
            "a second press cannot duplicate rolls"
        );
        book.length.type_words(&journey, "3 days");
        commit_length(&mut book, &id);
        assert_eq!(result(&book).words, "2 travel checks rolled.");
        assert_ne!(started, rolled, "a later act ends the earlier Undo");
        book.undo_checks(started);
        assert_eq!(
            book.events()[0].checks.len(),
            2,
            "an old press changes nothing"
        );
        assert_eq!(ticket(&book), rolled, "the roll still has its Undo");
        let saved = std::fs::read_to_string(dir.path().join(super::super::FILE)).unwrap();
        assert!(saved.contains("  - Check at 24h: \""), "{saved}");
        // A typed roll that no row has says so, and changes nothing.
        let typed = apply(&mut book, &id, &third(25), &tables);
        assert_eq!(typed, Err("1d20 rolled 25, and no row has it.".to_owned()));
        assert!(apply(&mut book, &id, &third(16), &tables).unwrap());
        let entered = ticket(&book);
        assert_eq!(
            book.events()[0].checks[2].words,
            "16 · [[Wolf Pack]] pick up the trail."
        );
        // An unrelated act B on another journey, then Undo of A: only A's step goes.
        apply(&mut book, &other, &Act::Start, &tables).unwrap();
        let roll = Act::Roll(road.clone(), Roll::One(0, None));
        assert!(apply(&mut book, &other, &roll, &tables).is_err());
        assert!(book.events()[1].checks.is_empty());
        assert_eq!(ticket(&book), entered);
        book.undo_checks(entered);
        assert_eq!(book.events()[0].checks.len(), 2);
        assert_eq!(book.events()[1].checks_table.as_deref(), Some("road"));
        // A shorter journey deletes no result, also through the file; the result past its end
        // is no longer one of its lines. `No checks` waits until the results are cleared.
        book.events_mut()[0].duration = "1 day".into();
        book.touch();
        book.save();
        book.reload();
        assert_eq!(
            (
                book.events()[0].duration.as_str(),
                book.events()[0].checks.len()
            ),
            ("1 day", 2)
        );
        assert_eq!(offsets("1 day", 24), Ok(vec![0]));
        let refused = apply(&mut book, &id, &Act::Choose(None), &tables);
        assert_eq!(refused, Err("Clear the results first.".to_owned()));
        for check in book.events()[0].checks.clone() {
            assert!(
                apply(
                    &mut book,
                    &id,
                    &Act::Clear(check.label, check.words),
                    &tables,
                )
                .unwrap()
            );
            let cleared = result(&book);
            assert_eq!(
                (
                    cleared.words.as_str(),
                    cleared.undo.unwrap().label.starts_with("Undo clear ")
                ),
                ("Check cleared.", true)
            );
        }
        let cleared = ticket(&book);
        assert!(!apply(&mut book, &id, &Act::Choose(Some("road".into())), &tables).unwrap());
        assert_eq!(ticket(&book), cleared, "choosing the same table keeps Undo");
        let path = dir.path().join(super::super::FILE);
        let before = std::fs::read(&path).unwrap();
        assert!(apply(&mut book, &id, &Act::Choose(None), &tables).unwrap());
        assert!(!shown(&book.events()[0]));
        assert!(offered(&book.events()[0], &tables) && !offered(&book.events()[0], &[]));
        let disabled = ticket(&book);
        book.undo_checks(disabled);
        assert_eq!(book.events()[0].checks_table.as_deref(), Some("road"));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert!(result_line(&book, &id).is_none());
        let tables = [table("sea", "At sea", Per::Day)];
        assert!(apply(&mut book, &id, &Act::Choose(Some("sea".into())), &tables).unwrap());
        assert_eq!(book.events()[0].checks_table.as_deref(), Some("sea"));
        let choice = ticket(&book);
        let mut field = State::default();
        field.follow(road.clone());
        field.set_typed(&road, 0, "16");
        let stale = field.enter(&road, 0).unwrap();
        assert!(apply(&mut book, &id, &stale, &tables).is_err());
        assert_eq!(ticket(&book), choice);
        let sea = OnTable::of(&book.events()[0]);
        field.follow(sea.clone());
        assert!(field.typed(0).is_empty());
        field.set_typed(&sea, 0, "8");
        field.set_typed(&road, 0, "4");
        assert!(field.enter(&road, 0).is_none());
        field.submitted(&road, 0);
        assert_eq!(field.typed(0), "8");
        let mut outside = Book::default();
        outside.open(Some(dir.path()));
        outside.edit_event(&id, |event| event.notes = "Outside edit".into());
        outside.save();
        let changed = std::fs::read(&path).unwrap();
        assert_ne!(changed, before);
        book.undo_checks(choice);
        assert_eq!(
            std::fs::read(&path).unwrap(),
            changed,
            "a changed event stops Undo"
        );
        assert_eq!(book.events()[0].checks_table.as_deref(), Some("sea"));
        assert!(book.checks_done(&id).unwrap().refusal().is_some());
    }
}
