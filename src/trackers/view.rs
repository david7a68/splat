//! The words of the trackers: results, refusals, the Due rows and the quick actions.
use super::{
    ActionRef, Amount, Change, ChangeLookup, Definition, Does, Notice, Part, Refused, Rules,
    RulesFile, Says, State, head, mark_of, notice_name, place_name, roll_range, short_name,
};
use crate::design::{parse_signed, signed};
use crate::trackers::ledger::{Action, Entry, NoticeAct, NoticeRef};
use splat_campaign::and_list;
use std::collections::HashMap;
use std::sync::Arc;

/// Where the DM pressed: the Trackers view, or a DM screen tile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AskedIn {
    #[default]
    Trackers,
    Tile {
        grid: String,
        tile: String,
    },
}

pub struct Asking {
    pub asked: Asked,
    pub typed: String,
    pub(super) original: String,
    pub invalid: bool,
    pub(super) from: AskedIn,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Amount(ActionRef),
    Value(TrackerLine),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackerLine {
    pub tracker: String,
    pub line: Option<String>,
}

pub(super) fn line_object(tracker: &str, line: Option<&str>) -> String {
    format!("{tracker}/{}", line.unwrap_or_default())
}

/// A notice's identity in an element id or a result.
pub fn notice_id(notice: &NoticeRef) -> String {
    match notice {
        NoticeRef::Value { change, at } => format!("{change}-{at}"),
        NoticeRef::Day { mark, day } => format!("{mark}-day-{day}"),
    }
}

pub const RULES_ROUTE: &str = "Campaign → Rules and runs";
pub const MAKE_HOUSE_RULE: &str = "Make a house rule note";
pub const HOUSE_RULE_HELP: &str = "A house rule note holds trackers, such as renown or a countdown. Make one with an example tracker to start.";

pub(super) fn refusal(cause: Refused) -> String {
    let note = "Check the house rule note.";
    match cause {
        Refused::BelowMin { tracker, min } => format!("{tracker} cannot go below {min}."),
        Refused::EveryNameRolled => "Each name has its roll.".into(),
        Refused::NoLine {
            tracker,
            line: Some(line),
        } => format!("{tracker} has no line for {line}. {note}"),
        Refused::UnknownTracker(key) => format!("No tracker in play has the key “{key}”. {note}"),
        Refused::NoAmount(tracker) | Refused::BadAmount(tracker) => {
            format!("{tracker} cannot use this amount. {note}")
        }
        Refused::UnknownTable(table) | Refused::TableCannotRoll(table) => {
            format!("The roll table “{table}” cannot be rolled. {note}")
        }
        Refused::NoRow { table, total } => {
            format!("The roll table “{table}” has no row for {total}. {note}")
        }
        Refused::NoNumber => "Type a whole number.".into(),
        Refused::NoLine { line: None, .. }
        | Refused::RulesChanged
        | Refused::Changed(Part::Mark | Part::Table | Part::Name | Part::Action) => {
            "The house rule note changed. Check it, then press again.".into()
        }
        Refused::Changed(Part::DayCount) => {
            "The campaign day changed. Check the notices, then press again.".into()
        }
        Refused::Changed(_) | Refused::NoLongerDue | Refused::Gone(_) | Refused::LedgerChanged => {
            "Trackers.md changed. Check the new values, then press again.".into()
        }
        Refused::RulesUnreadable(RulesFile::Manifest) => "Campaign.md cannot be read.".into(),
        Refused::RulesUnreadable(RulesFile::HouseRuleNote) => {
            "A house rule note cannot be read.".into()
        }
        Refused::TimelineUnreadable => {
            "The Timeline cannot be read, so the campaign day is not known.".into()
        }
        Refused::DependsOn(name) => format!("Undo or delete “{name}” first."),
    }
}

/// `"1d6: [4]"` reads as `Rolled 4 on 1d6`.
fn rolled(text: &str) -> String {
    let Some((dice, faces)) = text.split_once(": [") else {
        return format!("Rolled {text}");
    };
    let faces = faces.trim_end_matches(']').split(',');
    let total: i64 = faces
        .filter_map(|face| face.trim().parse::<i64>().ok())
        .sum();
    format!("Rolled {total} on {dice}")
}

/// The names of marks. Marks that share a name also show their values.
fn told_apart(marks: Vec<(String, i64)>) -> Vec<String> {
    let same = |name| marks.iter().filter(|(other, _)| other == name).count() > 1;
    let shown = marks.iter().map(|(name, at)| match same(name) {
        true => format!("{name} at {at}"),
        false => name.clone(),
    });
    shown.collect()
}

/// What one act did: the notice it ended or rolled on, the values it left, and the notices that
/// came or went with them.
pub(super) fn result_words(
    rules: &Rules,
    ledger: &impl ChangeLookup,
    state: &State,
    entries: &[Entry],
) -> String {
    let mut words = Vec::new();
    if let Some(Action::Notice { notice, act }) = head(entries).map(|entry| &entry.action) {
        let name = notice_name(rules, ledger, notice);
        let ends = entries.iter().filter(|entry| entry.dismissed()).count();
        words.push(match (act, notice) {
            (NoticeAct::Done, _) => format!("{name} is done."),
            (NoticeAct::Dismissed, NoticeRef::Day { mark, .. }) if ends > 1 => {
                format!("{} is dismissed for {ends} days.", rules.day_title(mark))
            }
            (NoticeAct::Dismissed, _) => format!("{name} is dismissed."),
            (NoticeAct::Roll(roll), _) => {
                let table = rules.table_name(&roll.table);
                let name = roll.name.as_ref();
                let name = name.map_or(String::new(), |name| format!(" for {name}"));
                format!(
                    "Rolled {} on {table}{name}: {}",
                    roll.value,
                    roll.row.trim()
                )
            }
        });
    }
    let (mut raised, mut lowered) = (Vec::new(), Vec::new());
    for entry in entries {
        let Some(change) = entry.change() else {
            continue;
        };
        let (key, line) = (change.tracker.as_str(), change.instance.as_deref());
        if let Some(after) = state.value_after(&entry.id) {
            let name = rules.def(key).map_or(key, |def| def.name.as_str());
            let line = line.map_or(String::new(), |line| format!(" for {line}"));
            words.push(format!("{name}{line} changed to {after}."));
        }
        if let Some(roll) = &change.roll {
            words.push(match &change.row {
                Some(row) => format!("{}: {row}", rolled(roll)),
                None => format!("{}.", rolled(roll)),
            });
        }
        let named = |at: &i64| (short_name(rules, key, line, *at), *at);
        raised.extend(state.raised_by(&entry.id).iter().map(named));
        lowered.extend(state.lowered(&entry.id).iter().map(named));
    }
    let [raised, lowered] = [raised, lowered].map(told_apart);
    if !raised.is_empty() {
        let are = if raised.len() > 1 { "are" } else { "is" };
        words.push(format!("{} {are} due.", and_list(&raised)));
    }
    for name in lowered {
        words.push(format!("{name} is no longer due."));
    }
    words.join(" ")
}

/// A proposed change's own identity: its tracker, its line, what it does, and which of the equal
/// changes it is.
pub type ChangeKey = (String, Option<String>, String, usize);
pub type Tick = (NoticeRef, ChangeKey);
/// The next roll of a notice on a table: the notice, the table, the rolls made before it, and the
/// name it is for.
pub type RollKey = (NoticeRef, String, usize, Option<String>);

fn ticks(notice: &Notice, mark: Says<'_>) -> Vec<Tick> {
    let mut seen = HashMap::new();
    mark.changes
        .iter()
        .map(|change| {
            let tracker = change.tracker.clone().unwrap_or_else(|| notice.key.clone());
            let does = format!("{:?} {:?}", change.add, change.set);
            let same = (tracker, change.instance.clone(), does);
            let count = seen.entry(same.clone()).or_insert(0);
            let nth = *count;
            *count += 1;
            (notice.id.clone(), (same.0, same.1, same.2, nth))
        })
        .collect()
}

fn change_words(rules: &Rules, key: &str, line: Option<&str>, change: &Change) -> String {
    let key = change.tracker.as_deref().unwrap_or(key);
    let lines = rules.def(key).is_some_and(|def| !def.per.is_empty());
    let line = change.instance.as_deref().or(line).filter(|_| lines);
    let amount = match (&change.add, change.set) {
        (_, Some(set)) => format!("set to {set}"),
        (Some(Amount::Number(n)), None) => signed(*n),
        (Some(Amount::Words(words)), None) => match words.trim() {
            "ask" => "+amount".into(),
            "-ask" => "−amount".into(),
            _ => format!("+{words}"),
        },
        (None, None) => String::new(),
    };
    format!("{} {amount}", place_name(rules, key, line))
}

/// All changes of an action that changes more than its own line.
pub fn effects(rules: &Rules, action: &ActionRef) -> Option<String> {
    let Does::Changes { changes, .. } = &action.does else {
        return None;
    };
    let elsewhere = |change: &Change| {
        let key = change.tracker.as_ref().unwrap_or(&action.tracker);
        *key != action.tracker || change.instance.is_some() && change.instance != action.line
    };
    let line = action.line.as_deref();
    let words = |change| change_words(rules, &action.tracker, line, change);
    (changes.len() > 1 || changes.iter().any(elsewhere))
        .then(|| changes.iter().map(words).collect::<Vec<_>>().join(", "))
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuickAction {
    pub reference: ActionRef,
    pub asks: bool,
    pub tracker: String,
    pub effects: Option<String>,
}

pub fn line_actions(
    rules: &Rules,
    key: &str,
    def: &Definition,
    line: Option<&str>,
) -> Vec<QuickAction> {
    let action = |quick| {
        let reference = ActionRef::of(key, line, quick);
        QuickAction {
            effects: effects(rules, &reference),
            asks: quick.asks(),
            tracker: def.name.clone(),
            reference,
        }
    };
    def.quick.iter().map(action).collect()
}

pub(super) fn quick_actions(rules: &Rules) -> Arc<[QuickAction]> {
    let mut actions = Vec::new();
    for tracker in &rules.trackers {
        let Ok(def) = &tracker.def else { continue };
        for line in def.instances() {
            actions.extend(line_actions(rules, &tracker.key, def, line));
        }
    }
    actions.into()
}

#[derive(Clone)]
pub struct DueRoll {
    pub label: String,
    pub key: RollKey,
    range: (i64, i64),
    pub notes: Vec<String>,
    pub blocked: Option<&'static str>,
    pub results: Vec<String>,
}

impl DueRoll {
    pub(super) fn number(&self, typed: &str) -> Option<i64> {
        let (low, high) = self.range;
        parse_signed(typed).filter(|n| (low..=high).contains(n))
    }

    pub fn warning(&self, typed: &str) -> Option<String> {
        let (low, high) = self.range;
        (!typed.trim().is_empty() && self.number(typed).is_none())
            .then(|| format!("Enter a whole number from {low} to {high}."))
    }
}

#[derive(Clone)]
pub struct DueRow {
    pub notice: Notice,
    pub words: String,
    /// The words under a day mark's own heading.
    pub under_heading: Option<String>,
    pub rolls: Vec<DueRoll>,
    /// The results of rolls on a table that the mark no longer has.
    pub other_results: Vec<String>,
    pub checks: Vec<(String, Tick)>,
    pub short: String,
    pub finish: String,
    pub dismiss_series: Option<String>,
}

pub(super) fn due_rows(rules: &Rules, state: &State) -> Vec<DueRow> {
    let open = state.due.iter();
    let mut rows: Vec<_> = open
        .filter_map(|notice| Some(due_row(rules, notice, mark_of(rules, notice)?)))
        .collect();
    let mut names = HashMap::<String, usize>::new();
    for row in &rows {
        *names.entry(row.short.clone()).or_default() += 1;
    }
    for row in &mut rows {
        if names[&row.short] > 1
            && let NoticeRef::Value { at, .. } = &row.notice.id
        {
            let key = &row.notice.key;
            let tracker = rules.def(key).map_or(key, |def| &def.name);
            row.short = format!("{} at {at} · {tracker}", row.short);
            row.words = format!("{tracker} at {at}: {}", row.words);
        }
    }
    rows
}

fn due_row(rules: &Rules, notice: &Notice, mark: Says<'_>) -> DueRow {
    let name = |key| rules.table_name(key);
    let mut rolls = Vec::new();
    for (at, table) in mark.tables.iter().enumerate() {
        let (key, names) = (table.key(), table.names());
        let count = notice.rolls.iter().filter(|r| r.table == key).count();
        let next = names.get(count);
        let mut label = format!("Roll {}", name(key));
        let mut notes = Vec::new();
        if let Some(next) = next {
            notes.push(format!("Next {next} · {count} of {} rolled", names.len()));
        }
        let mut same = mark.tables.iter().filter(|t| name(t.key()) == name(key));
        if same.nth(1).is_some() {
            let source = rules.tables.as_ref().and_then(|tables| tables.table(key));
            let dice = source.map_or(String::new(), |source| format!(", {}", source.dice));
            label.push_str(&format!(" ({}{dice})", at + 1));
            if !names.is_empty() {
                notes.push(format!("For {}", names.join(", ")));
            }
        }
        let all_rolled = !names.is_empty() && next.is_none();
        rolls.push(DueRoll {
            label,
            key: (notice.id.clone(), key.to_owned(), count, next.cloned()),
            range: roll_range(rules, key).unwrap_or((i64::MIN, i64::MAX)),
            notes,
            blocked: all_rolled.then_some("Each name has its roll."),
            results: Vec::new(),
        });
    }
    let mut other_results = Vec::new();
    for roll in &notice.rolls {
        let table = || name(&roll.table);
        let words = format!(
            "{}: {} · {}",
            roll.name.as_deref().unwrap_or_else(table),
            roll.value,
            roll.row
        );
        match rolls.iter_mut().find(|due| due.key.1 == roll.table) {
            Some(due) => due.results.push(words),
            None => other_results.push(words),
        }
    }
    let words = |change| change_words(rules, &notice.key, notice.instance.as_deref(), change);
    let checks = mark.changes.iter().map(words);
    let days = notice.days.len();
    let mut row = DueRow {
        words: match &notice.instance {
            Some(name) => format!("{name}: {}", mark.say),
            None => mark.say.to_owned(),
        },
        under_heading: None,
        rolls,
        other_results,
        checks: checks.zip(ticks(notice, mark)).collect(),
        short: notice.name(rules),
        finish: "Done".into(),
        dismiss_series: None,
        notice: notice.clone(),
    };
    if let NoticeRef::Day { mark: key, day } = &notice.id {
        let title = rules.day_title(key);
        let mut body = format!("Day {day}: {}", mark.say);
        if days > 1 {
            body = format!("{days} days due. Next: Day {day}. {}", mark.say);
            row.finish = format!("Done: Day {day}");
            row.dismiss_series = Some(format!("Dismiss {days} days of {title}"));
        }
        row.words = format!("{title} · {body}");
        row.under_heading = Some(body);
    }
    row
}
