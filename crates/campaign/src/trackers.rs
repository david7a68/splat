pub mod ledger;
mod record;
pub use record::{Act, ActionRef, QuickRef, find_quick, roll_range};

use crate::loot::Sources;
use ledger::{Action, Entry, Ledger, NoticeAct, NoticeRef, Op, TableRoll};
use serde::Deserialize;
use serde_yaml_ng::Value;
use splat_content::dice::Dice;
use std::{collections::HashMap, sync::Arc};
use uuid::Uuid;

pub const IMPLEMENTATION: &str = "splat:house_rules";

pub trait RuleSource {
    fn manifest(&self, campaign: &crate::campaign::Campaign) -> Result<String, String>;
    fn note(&self, id: Uuid) -> Option<(&crate::content::Entry, bool)>;
    fn loot_sources(&self) -> Arc<Sources>;
    fn generation(&self) -> u64;
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub name: String,
    #[serde(default)]
    pub start: Start,
    #[serde(default)]
    pub min: Option<i64>,
    #[serde(default)]
    pub goal: Option<i64>,
    #[serde(default)]
    pub per: Vec<String>,
    #[serde(default)]
    pub pin: bool,
    #[serde(default)]
    pub quick: Vec<Quick>,
    #[serde(default)]
    pub marks: Vec<Mark>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(
    untagged,
    expecting = "set start to a whole number or give each named item its own whole number."
)]
pub enum Start {
    Value(i64),
    Per(HashMap<String, i64>),
}

impl Default for Start {
    fn default() -> Self {
        Self::Value(0)
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Quick {
    pub label: String,
    #[serde(flatten)]
    pub does: Does,
}

#[derive(Clone, Debug, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Change {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracker: Option<String>,
    #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add: Option<Amount>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<i64>,
}

#[derive(Clone, Debug, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(
    untagged,
    deny_unknown_fields,
    expecting = "an action needs exactly one of add, set or changes"
)]
pub enum Does {
    Add {
        add: Amount,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        table: Option<String>,
    },
    Set {
        set: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        table: Option<String>,
    },
    Changes {
        changes: Vec<Change>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        table: Option<String>,
    },
}

impl Does {
    fn table(&self) -> Option<&str> {
        match self {
            Self::Add { table, .. } | Self::Set { table, .. } | Self::Changes { table, .. } => {
                table.as_deref()
            }
        }
    }

    fn changes(&self) -> std::borrow::Cow<'_, [Change]> {
        let (add, set) = match self {
            Self::Add { add, .. } => (Some(add.clone()), None),
            Self::Set { set, .. } => (None, Some(*set)),
            Self::Changes { changes, .. } => return changes.as_slice().into(),
        };
        vec![Change {
            tracker: None,
            instance: None,
            add,
            set,
        }]
        .into()
    }
}

impl Quick {
    pub fn asks(&self) -> bool {
        let asks = |amount: &Amount| matches!(amount.read(), Ok(Add::Ask { .. }));
        match &self.does {
            Does::Add { add, .. } => asks(add),
            Does::Set { .. } => false,
            Does::Changes { changes, .. } => changes
                .iter()
                .any(|change| change.add.as_ref().is_some_and(asks)),
        }
    }
}

#[derive(Clone, Debug, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum Amount {
    Number(i64),
    Words(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Add {
    Number(i64),
    Dice(String),
    Ask { minus: bool },
}

impl Amount {
    fn read(&self) -> Result<Add, String> {
        match self {
            Self::Number(n) => Ok(Add::Number(*n)),
            Self::Words(words) => match words.trim() {
                "ask" => Ok(Add::Ask { minus: false }),
                "-ask" => Ok(Add::Ask { minus: true }),
                dice => Dice::parse(dice)
                    .map(|_| Add::Dice(dice.to_owned()))
                    .map_err(|_| format!("“{dice}” is not a number, dice, ask or -ask.")),
            },
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    pub at: i64,
    pub say: String,
    #[serde(default)]
    pub tables: Vec<MarkTable>,
    #[serde(default)]
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(untagged)]
pub enum MarkTable {
    Key(String),
    Named {
        table: String,
        #[serde(rename = "for")]
        names: Vec<String>,
    },
}

impl MarkTable {
    pub fn key(&self) -> &str {
        match self {
            Self::Key(key) | Self::Named { table: key, .. } => key,
        }
    }

    pub fn names(&self) -> &[String] {
        match self {
            Self::Key(_) => &[],
            Self::Named { names, .. } => names,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct DayMark {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub at: Option<u64>,
    #[serde(default)]
    pub every: Option<u64>,
    #[serde(default)]
    pub from: Option<u64>,
    pub say: String,
    #[serde(default)]
    pub tables: Vec<MarkTable>,
    #[serde(default)]
    pub changes: Vec<Change>,
}

impl DayMark {
    pub fn next_day(&self, today: u64) -> Option<u64> {
        match (self.at, self.every) {
            (Some(day), None) => (day > today).then_some(day),
            (None, Some(every)) if every > 0 => {
                let from = self.from.unwrap_or(1);
                let periods = (today.saturating_sub(from) / every).checked_add(1)?;
                let day = from.checked_add(periods.checked_mul(every)?)?;
                (day < u64::MAX).then_some(day)
            }
            _ => None,
        }
    }

    pub fn days_until(&self, today: u64) -> impl Iterator<Item = u64> + '_ {
        std::iter::successors(self.next_day(0), |day| self.next_day(*day))
            .take_while(move |day| *day <= today)
    }

    pub fn title(&self) -> &str {
        self.name
            .as_deref()
            .unwrap_or_else(|| first_sentence(&self.say))
    }

    pub fn says(&self) -> Says<'_> {
        Says {
            say: &self.say,
            tables: &self.tables,
            changes: &self.changes,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Says<'a> {
    pub say: &'a str,
    pub tables: &'a [MarkTable],
    pub changes: &'a [Change],
}

impl Mark {
    pub fn says(&self) -> Says<'_> {
        Says {
            say: &self.say,
            tables: &self.tables,
            changes: &self.changes,
        }
    }
}

fn first_sentence(say: &str) -> &str {
    say.split_once('.').map_or(say, |(first, _)| first).trim()
}

impl Definition {
    pub fn start(&self, instance: Option<&str>) -> i64 {
        match &self.start {
            Start::Value(value) => *value,
            Start::Per(values) => instance.and_then(|i| values.get(i)).copied().unwrap_or(0),
        }
    }

    pub fn instances(&self) -> Vec<Option<&str>> {
        if self.per.is_empty() {
            vec![None]
        } else {
            self.per.iter().map(|word| Some(word.as_str())).collect()
        }
    }

    fn has_line(&self, instance: Option<&str>) -> bool {
        match instance {
            None => self.per.is_empty(),
            Some(name) => self.per.iter().any(|word| word == name),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tracker {
    pub key: String,
    pub def: Result<Definition, String>,
    pub note: Uuid,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Dated {
    pub key: String,
    pub def: Result<DayMark, String>,
    pub note: Uuid,
}

#[derive(Clone, Default)]
pub struct Rules {
    pub notes: Vec<String>,
    pub empty_notes: Vec<(Uuid, String)>,
    pub member_names: HashMap<(Uuid, String), (String, bool)>,
    pub trackers: Vec<Tracker>,
    pub day_marks: Vec<Dated>,
    pub problems: Vec<(Option<Uuid>, String)>,
    pub unreadable: Option<String>,
    pub unreadable_file: Option<RulesFile>,
    pub tables: Option<Arc<Sources>>,
}

impl Rules {
    pub fn in_play(&self) -> bool {
        !self.notes.is_empty() || !self.problems.is_empty() || self.unreadable.is_some()
    }

    pub fn same_definitions(&self, other: &Rules) -> bool {
        (
            &self.notes,
            &self.empty_notes,
            &self.member_names,
            &self.trackers,
            &self.day_marks,
            &self.problems,
            &self.unreadable,
        ) == (
            &other.notes,
            &other.empty_notes,
            &other.member_names,
            &other.trackers,
            &other.day_marks,
            &other.problems,
            &other.unreadable,
        )
    }

    pub fn def(&self, key: &str) -> Option<&Definition> {
        self.trackers
            .iter()
            .find(|tracker| tracker.key == key)
            .and_then(|tracker| tracker.def.as_ref().ok())
    }

    pub fn day_mark(&self, key: &str) -> Option<&DayMark> {
        self.day_marks
            .iter()
            .find(|mark| mark.key == key)
            .and_then(|mark| mark.def.as_ref().ok())
    }

    pub fn day_title<'a>(&'a self, key: &'a str) -> &'a str {
        self.day_mark(key).map_or(key, DayMark::title)
    }

    pub fn table_name<'a>(&'a self, key: &'a str) -> &'a str {
        self.tables
            .as_ref()
            .and_then(|tables| tables.table(key))
            .map_or(key, |table| table.name())
    }
}

pub fn read_in_play(value: Option<&Value>) -> Result<Vec<Uuid>, String> {
    #[derive(Deserialize)]
    struct Reference {
        id: Uuid,
    }
    match value {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(value) => serde_yaml_ng::from_value::<Vec<Reference>>(value.clone())
            .map(|list| list.into_iter().map(|r| r.id).collect())
            .map_err(|error| format!("splat_in_play: {error}")),
    }
}

pub fn is_house_rule_note(entry: &crate::content::Entry) -> bool {
    entry.kind == "rule" && entry.fields.rule_implementation() == Some(IMPLEMENTATION)
}

impl Rules {
    pub fn cannot_read(file: RulesFile, error: String) -> Self {
        Self {
            unreadable: Some(error),
            unreadable_file: Some(file),
            ..Self::default()
        }
    }
}

fn members<'a>(
    entry: &'a crate::content::Entry,
    part: &str,
) -> impl Iterator<Item = (String, Value)> + 'a {
    entry
        .fields
        .get("splat_members")
        .and_then(|members| members.get(part))
        .and_then(Value::as_mapping)
        .into_iter()
        .flatten()
        .filter_map(|(key, value)| Some((key.as_str()?.to_owned(), value.clone())))
}

pub fn read_rules(
    tables: Arc<Sources>,
    notes: Vec<Result<crate::content::Entry, (Uuid, String)>>,
    unreadable: Vec<&crate::content::Entry>,
) -> Rules {
    let mut rules = Rules {
        tables: Some(tables),
        ..Rules::default()
    };
    let mut owners: HashMap<String, Vec<String>> = HashMap::new();
    for entry in unreadable {
        for (key, _) in members(entry, "trackers").chain(members(entry, "day_marks")) {
            owners.entry(key).or_default().push(entry.name.clone());
        }
    }
    for note in notes {
        let entry = match note {
            Ok(entry) => entry,
            Err((id, problem)) => {
                rules.problems.push((Some(id), problem));
                continue;
            }
        };
        let entry = &entry;
        if !is_house_rule_note(entry) {
            rules.problems.push((
                Some(entry.id),
                format!(
                    "{} is in play, but it is not a house rule note.",
                    entry.name
                ),
            ));
            continue;
        }
        rules.notes.push(entry.name.clone());
        let mut empty = true;
        for (key, value) in members(entry, "trackers").chain(members(entry, "day_marks")) {
            empty = false;
            if let Some(name) = value.get("name").and_then(Value::as_str) {
                let pin = value.get("pin").and_then(Value::as_bool).unwrap_or(false);
                rules
                    .member_names
                    .insert((entry.id, key.clone()), (name.to_owned(), pin));
            }
            owners.entry(key).or_default().push(entry.name.clone());
        }
        if empty {
            rules.empty_notes.push((entry.id, entry.name.clone()));
        }
        for (key, value) in members(entry, "trackers") {
            rules.trackers.push(Tracker {
                key,
                def: serde_yaml_ng::from_value::<Definition>(value)
                    .map_err(|error| format!("In {}, {error}", entry.name)),
                note: entry.id,
            });
        }
        for (key, value) in members(entry, "day_marks") {
            rules.day_marks.push(Dated {
                key,
                def: serde_yaml_ng::from_value::<DayMark>(value).map_err(|error| error.to_string()),
                note: entry.id,
            });
        }
    }
    let shared = |key: &str| {
        owners.get(key).filter(|o| o.len() > 1).map(|notes| {
            format!(
                "The key {key} is in {}. A key names one tracker or day mark.",
                notes.join(" and ")
            )
        })
    };
    let checked: Vec<_> = rules
        .trackers
        .iter()
        .map(
            |tracker| match (&tracker.def, shared(&tracker.key).as_ref()) {
                (Err(error), _) | (Ok(_), Some(error)) => Err(error.clone()),
                (Ok(def), None) => validate_definition(def, &rules).map(|()| def.clone()),
            },
        )
        .collect();
    let dated: Vec<_> = rules
        .day_marks
        .iter()
        .map(|mark| match (&mark.def, shared(&mark.key).as_ref()) {
            (Err(error), _) | (Ok(_), Some(error)) => Err(error.clone()),
            (Ok(def), None) => validate_day_mark(def, &rules).map(|()| def.clone()),
        })
        .collect();
    for (tracker, def) in rules.trackers.iter_mut().zip(checked) {
        tracker.def = def;
    }
    for (mark, def) in rules.day_marks.iter_mut().zip(dated) {
        mark.def = def;
    }
    rules
}

fn check_table(rules: &Rules, key: &str) -> Result<(), String> {
    match &rules.tables {
        Some(tables) => tables.problem(key).map_or(Ok(()), Err),
        None => Err(format!("No roll table has the key “{key}”.")),
    }
}

fn check_change(
    rules: &Rules,
    own: Option<&Definition>,
    change: &Change,
    alone: bool,
) -> Result<(), String> {
    let (key, target) = match &change.tracker {
        Some(key) => {
            let Some(target) = rules.trackers.iter().find(|t| t.key == *key) else {
                return Err(format!("No tracker in play has the key “{key}”."));
            };
            (key.as_str(), target.def.as_ref().ok())
        }
        None => (
            "This tracker",
            Some(own.ok_or("A day mark’s change names its tracker.")?),
        ),
    };
    if let Some(target) = target {
        match (&change.instance, target.per.is_empty()) {
            (Some(_), true) => {
                return Err(format!(
                    "{key} has no per, so a change to it names no line."
                ));
            }
            (Some(word), false) if !target.per.contains(word) => {
                return Err(format!("{key} has no line for {word}."));
            }
            (None, false) if change.tracker.is_some() => {
                let lines = own.map_or(&[][..], |own| own.per.as_slice());
                if lines.is_empty() {
                    return Err(format!("{key} has per, so a change to it needs a name."));
                }
                if let Some(word) = lines.iter().find(|word| !target.per.contains(word)) {
                    return Err(format!("{key} has no line for {word}."));
                }
            }
            _ => {}
        }
    }
    let number = |n| {
        i32::try_from(n)
            .map(|_| ())
            .map_err(|_| "Use a number from -2,147,483,648 to 2,147,483,647.".to_owned())
    };
    match (&change.add, change.set) {
        (Some(add), None) => match add.read()? {
            Add::Ask { .. } if !alone => Err("ask works only in an action of one change.".into()),
            Add::Number(n) => number(n),
            _ => Ok(()),
        },
        (None, Some(set)) => number(set),
        _ => Err("A change has add or set.".into()),
    }
}

fn check_says(rules: &Rules, own: Option<&Definition>, says: Says<'_>) -> Result<(), String> {
    for t in says.tables {
        check_table(rules, t.key())?;
    }
    for c in says.changes {
        check_change(rules, own, c, false)?;
        if matches!(c.add.as_ref().map(Amount::read), Some(Ok(Add::Ask { .. }))) {
            return Err("A mark’s change cannot ask.".into());
        }
    }
    Ok(())
}

pub fn validate_definition(def: &Definition, rules: &Rules) -> Result<(), String> {
    let mut lines = std::collections::HashSet::new();
    for line in &def.per {
        if !lines.insert(line) {
            return Err(format!(
                "Two lines are named “{line}”. Give each line its own name."
            ));
        }
    }
    if let Start::Per(values) = &def.start
        && let Some(word) = values.keys().find(|word| !def.per.contains(word))
    {
        return Err(format!("start names “{word}”, which is not in per."));
    }
    let mut labels = std::collections::HashSet::new();
    for quick in &def.quick {
        if !labels.insert(&quick.label) {
            return Err(format!(
                "Two actions are named “{}”. Give each action its own name.",
                quick.label
            ));
        }
        let changes = quick.does.changes();
        if changes.is_empty() {
            return Err(format!("{} needs at least one change.", quick.label));
        }
        for change in changes.iter() {
            check_change(rules, Some(def), change, changes.len() == 1)
                .map_err(|error| format!("{}: {error}", quick.label))?;
        }
        if let Some(key) = quick.does.table() {
            check_table(rules, key).map_err(|error| format!("{}: {error}", quick.label))?;
        }
    }
    for mark in &def.marks {
        check_says(rules, Some(def), mark.says())?;
    }
    Ok(())
}

pub fn validate_day_mark(mark: &DayMark, rules: &Rules) -> Result<(), String> {
    match (mark.at, mark.every, mark.from) {
        (Some(0), None, _) | (None, Some(0), _) => {
            return Err("A day mark’s day is 1 or more.".into());
        }
        (Some(_), None, Some(_)) => return Err("from works only with every.".into()),
        (Some(_), None, _) | (None, Some(_), _) => {}
        _ => return Err("A day mark has at or every.".into()),
    }
    check_says(rules, None, mark.says())
}

#[derive(Clone, Debug, PartialEq)]
pub enum Today {
    Day(u64),
    NotRead(String),
}

impl Default for Today {
    fn default() -> Self {
        Self::Day(0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub id: NoticeRef,
    pub key: String,
    pub instance: Option<String>,
    pub rolls: Vec<TableRoll>,
    pub days: Vec<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct State {
    values: HashMap<(String, Option<String>), i64>,
    pub due: Vec<Notice>,
    after: HashMap<String, i64>,
    raised: HashMap<String, Vec<i64>>,
    lowered: HashMap<String, Vec<i64>>,
    pub unknown: Vec<(String, usize)>,
    pub missing_lines: std::collections::BTreeMap<(String, Option<String>), usize>,
    pub finished_days: HashMap<String, &'static str>,
    pub overflowed: Vec<String>,
    pub too_many_days: std::collections::BTreeSet<String>,
    pub clock_not_read: Option<String>,
}

impl State {
    pub fn value_after(&self, entry: &str) -> Option<i64> {
        self.after.get(entry).copied()
    }

    pub fn lowered(&self, entry: &str) -> &[i64] {
        self.lowered.get(entry).map_or(&[], Vec::as_slice)
    }

    pub fn raised_by(&self, entry: &str) -> &[i64] {
        self.raised.get(entry).map_or(&[], Vec::as_slice)
    }
    pub fn value(&self, rules: &Rules, key: &str, instance: Option<&str>) -> i64 {
        self.values
            .get(&(key.to_owned(), instance.map(str::to_owned)))
            .copied()
            .or_else(|| rules.def(key).map(|def| def.start(instance)))
            .unwrap_or(0)
    }

    pub fn notice(&self, id: &NoticeRef) -> Option<&Notice> {
        self.due.iter().find(|notice| notice.id == *id)
    }

    fn raised(&self, id: &NoticeRef) -> bool {
        match id {
            NoticeRef::Value { change, at } => self
                .raised
                .get(change)
                .is_some_and(|marks| marks.contains(at)),
            NoticeRef::Day { .. } => true,
        }
    }
}

pub fn replay(rules: &Rules, ledger: &Ledger, today: &Today) -> State {
    let mut state = State::default();
    let mut ended = std::collections::HashSet::new();
    let mut day_rolls: HashMap<NoticeRef, Vec<TableRoll>> = HashMap::new();
    let mut positions: HashMap<NoticeRef, usize> = HashMap::new();
    let mut unknown = HashMap::new();
    let mut count_unknown = |key: &str| {
        let at = *unknown.entry(key.to_owned()).or_insert_with(|| {
            state.unknown.push((key.to_owned(), 0));
            state.unknown.len() - 1
        });
        state.unknown[at].1 += 1;
    };
    let mut pending: HashMap<_, Vec<(usize, i64)>> = HashMap::new();
    let mut closed = std::collections::HashSet::new();
    let acted_on: std::collections::HashSet<&NoticeRef> =
        ledger.changes.iter().filter_map(Entry::notice).collect();
    for entry in &ledger.changes {
        let change = match &entry.action {
            Action::Change(change) => change,
            Action::Notice {
                notice: id @ NoticeRef::Day { mark, day },
                act,
            } => {
                if let Some(def) = rules.day_mark(mark) {
                    match act {
                        NoticeAct::Roll(roll) => {
                            day_rolls.entry(id.clone()).or_default().push(roll.clone())
                        }
                        NoticeAct::Done | NoticeAct::Dismissed => {
                            if def.at == Some(*day) {
                                state.finished_days.insert(
                                    mark.clone(),
                                    if entry.dismissed() {
                                        "Dismissed"
                                    } else {
                                        "Done"
                                    },
                                );
                            }
                            ended.insert(id.clone());
                        }
                    }
                } else if !rules.day_marks.iter().any(|m| m.key == *mark) {
                    count_unknown(mark);
                }
                continue;
            }
            Action::Notice { notice, act } => {
                if let Some(&at) = positions.get(notice) {
                    match act {
                        NoticeAct::Roll(roll) => state.due[at].rolls.push(roll.clone()),
                        NoticeAct::Done | NoticeAct::Dismissed => {
                            closed.insert(at);
                        }
                    }
                }
                continue;
            }
        };
        let key = &change.tracker;
        let Some(def) = rules.def(key) else {
            if !rules.trackers.iter().any(|tracker| tracker.key == *key) {
                count_unknown(key);
            }
            continue;
        };
        let instance = change.instance.as_deref();
        let place = (key.clone(), change.instance.clone());
        if !def.has_line(instance) {
            *state.missing_lines.entry(place).or_default() += 1;
            continue;
        }
        let before = state
            .values
            .get(&place)
            .copied()
            .unwrap_or_else(|| def.start(instance));
        let Some(after) = change.amount.value_after(before) else {
            state.overflowed.push(entry.id.clone());
            continue;
        };
        state.values.insert(place.clone(), after);
        state.after.insert(entry.id.clone(), after);
        if after < before
            && let Some(open) = pending.get_mut(&place)
        {
            open.retain(|&(index, at)| {
                if at <= after {
                    return true;
                }
                closed.insert(index);
                state.lowered.entry(entry.id.clone()).or_default().push(at);
                false
            });
        }
        for mark in &def.marks {
            if before < mark.at && mark.at <= after {
                let id = NoticeRef::Value {
                    change: entry.id.clone(),
                    at: mark.at,
                };
                let index = state.due.len();
                if acted_on.contains(&id) {
                    positions.insert(id.clone(), index);
                } else {
                    pending
                        .entry(place.clone())
                        .or_default()
                        .push((index, mark.at));
                }
                state.due.push(Notice {
                    id,
                    key: key.clone(),
                    instance: change.instance.clone(),
                    rolls: Vec::new(),
                    days: Vec::new(),
                });
                state
                    .raised
                    .entry(entry.id.clone())
                    .or_default()
                    .push(mark.at);
            }
        }
    }
    state.due = state
        .due
        .into_iter()
        .enumerate()
        .filter_map(|(index, notice)| (!closed.contains(&index)).then_some(notice))
        .collect();
    let marks = rules
        .day_marks
        .iter()
        .filter_map(|m| m.def.as_ref().ok().map(|def| (m.key.as_str(), def)));
    let today = match today {
        Today::Day(day) => *day,
        Today::NotRead(why) => {
            if marks.clone().next().is_some() {
                state.clock_not_read = Some(why.clone());
            }
            return state;
        }
    };
    let mut dated: Vec<Notice> = marks
        .filter_map(|(key, def)| {
            let id = |day| NoticeRef::Day {
                mark: key.to_owned(),
                day,
            };
            const MAX_OPEN_DAYS: usize = 30_000;
            let days: Vec<u64> = def
                .days_until(today)
                .filter(|day| !ended.contains(&id(*day)))
                .take(MAX_OPEN_DAYS + 1)
                .collect();
            if days.len() > MAX_OPEN_DAYS {
                state.too_many_days.insert(key.to_owned());
                return None;
            }
            let first = id(*days.first()?);
            Some(Notice {
                rolls: day_rolls.remove(&first).unwrap_or_default(),
                id: first,
                key: key.to_owned(),
                instance: None,
                days,
            })
        })
        .collect();
    dated.sort_by_key(|notice| notice.days.first().copied());
    dated.append(&mut state.due);
    state.due = dated;
    state
}

fn open_as_drawn<'a>(state: &'a State, drawn: &Notice) -> Result<&'a Notice, Refused> {
    if let (NoticeRef::Day { .. }, Some(_)) = (&drawn.id, &state.clock_not_read) {
        return Err(Refused::TimelineUnreadable);
    }
    let open = state.notice(&drawn.id).ok_or(Refused::NoLongerDue)?;
    if open.key != drawn.key || open.instance != drawn.instance {
        return Err(Refused::Changed(Part::Notice));
    }
    Ok(open)
}

pub fn mark_of<'a>(rules: &'a Rules, notice: &Notice) -> Option<Says<'a>> {
    match &notice.id {
        NoticeRef::Value { at, .. } => rules
            .def(&notice.key)?
            .marks
            .iter()
            .find(|mark| mark.at == *at)
            .map(Mark::says),
        NoticeRef::Day { mark, .. } => rules.day_mark(mark).map(DayMark::says),
    }
}

pub fn short_name(rules: &Rules, tracker: &str, instance: Option<&str>, at: i64) -> String {
    let say = rules
        .def(tracker)
        .and_then(|def| def.marks.iter().find(|mark| mark.at == at))
        .map_or("Notice", |mark| mark.say.as_str());
    let first = first_sentence(say);
    match instance {
        Some(name) => format!("{first} for {name}"),
        None => first.to_owned(),
    }
}

pub fn day_name(rules: &Rules, mark: &str, day: u64) -> String {
    format!("{}, Day {day}", rules.day_title(mark))
}

impl Notice {
    pub fn name(&self, rules: &Rules) -> String {
        match &self.id {
            NoticeRef::Value { at, .. } => {
                short_name(rules, &self.key, self.instance.as_deref(), *at)
            }
            NoticeRef::Day { mark, day } => day_name(rules, mark, *day),
        }
    }
}

pub fn place_name(rules: &Rules, key: &str, instance: Option<&str>) -> String {
    let name = rules.def(key).map_or(key, |def| def.name.as_str());
    match instance {
        Some(instance) => format!("{name} ({instance})"),
        None => name.to_owned(),
    }
}

pub fn undo_target(ledger: &Ledger, session: Option<Uuid>) -> Vec<Entry> {
    ledger
        .changes
        .iter()
        .rev()
        .find(|entry| entry.session == session)
        .map_or_else(Vec::new, |newest| with_dependents(ledger, newest))
}

pub fn with_dependents(ledger: &Ledger, seed: &Entry) -> Vec<Entry> {
    let mut by_press: HashMap<&str, Vec<&Entry>> = HashMap::new();
    let mut by_change: HashMap<&str, Vec<&Entry>> = HashMap::new();
    for entry in &ledger.changes {
        if let Some(press) = &entry.press {
            by_press.entry(press).or_default().push(entry);
        }
        if let Some(change) = entry.notice().and_then(NoticeRef::change) {
            by_change.entry(change).or_default().push(entry);
        }
    }
    let mut pending = vec![seed];
    let mut taken = std::collections::HashSet::new();
    while let Some(entry) = pending.pop() {
        if !taken.insert(entry.id.as_str()) {
            continue;
        }
        if let Some(press) = &entry.press
            && let Some(others) = by_press.remove(press.as_str())
        {
            pending.extend(others);
        }
        if let Some(others) = by_change.remove(entry.id.as_str()) {
            pending.extend(others);
        }
    }
    ledger
        .changes
        .iter()
        .filter(|entry| taken.contains(entry.id.as_str()))
        .cloned()
        .collect()
}

pub trait ChangeLookup {
    fn change(&self, id: &str) -> Option<&Entry>;
}

impl ChangeLookup for Ledger {
    fn change(&self, id: &str) -> Option<&Entry> {
        self.changes.iter().find(|entry| entry.id == id)
    }
}

pub fn notice_name(rules: &Rules, ledger: &impl ChangeLookup, notice: &NoticeRef) -> String {
    match notice {
        NoticeRef::Value { change, at } => {
            let raised = ledger.change(change).and_then(Entry::change);
            short_name(
                rules,
                raised.map(|e| e.tracker.as_str()).unwrap_or_default(),
                raised.and_then(|e| e.instance.as_deref()),
                *at,
            )
        }
        NoticeRef::Day { mark, day } => day_name(rules, mark, *day),
    }
}

pub fn head(entries: &[Entry]) -> Option<&Entry> {
    entries
        .iter()
        .find(|e| e.ended().is_some())
        .or_else(|| entries.iter().find(|e| e.change().is_some()))
        .or(entries.first())
}

pub fn label(rules: &Rules, ledger: &impl ChangeLookup, entries: &[Entry]) -> String {
    let Some(entry) = head(entries) else {
        return String::new();
    };
    match &entry.action {
        Action::Change(change) => change.why.clone().unwrap_or_else(|| {
            format!(
                "{} change",
                place_name(rules, &change.tracker, change.instance.as_deref())
            )
        }),
        Action::Notice { notice, act } => match act {
            NoticeAct::Roll(roll) => format!("{} roll", rules.table_name(&roll.table)),
            NoticeAct::Done => format!("{} done", notice_name(rules, ledger, notice)),
            NoticeAct::Dismissed => {
                let ends = entries.iter().filter(|e| e.dismissed()).count();
                if let NoticeRef::Day { mark, .. } = notice
                    && ends > 1
                {
                    return format!("{} ×{ends} dismissed", rules.day_title(mark));
                }
                format!("{} dismissed", notice_name(rules, ledger, notice))
            }
        },
    }
}

pub fn timeline_title(rules: &Rules, ledger: &Ledger, entries: &[Entry]) -> String {
    let label = label(rules, ledger, entries);
    match head(entries)
        .and_then(Entry::change)
        .and_then(|change| change.instance.as_deref())
    {
        Some(line) => format!("{label}: {line}"),
        None => label,
    }
}

pub fn orphaned(rules: &Rules, today: &Today, ledger: &Ledger, next: &Ledger) -> Option<String> {
    let (before, after) = (replay(rules, ledger, today), replay(rules, next, today));
    let orphan = next.changes.iter().find(|entry| {
        entry
            .notice()
            .is_some_and(|notice| before.raised(notice) && !after.raised(notice))
    })?;
    let press: Vec<Entry> = next
        .changes
        .iter()
        .filter(|entry| entry.same_press(orphan))
        .cloned()
        .collect();
    Some(label(rules, next, &press))
}

pub fn undo_op(
    rules: &Rules,
    today: &Today,
    ledger: &Ledger,
    session: Option<Uuid>,
    expected: &[Entry],
) -> Result<Op, Refused> {
    let target = undo_target(ledger, session);
    if target != expected {
        return Err(Refused::LedgerChanged);
    }
    let op = Op::Remove(target);
    if let Some(name) = orphaned(rules, today, ledger, &ledger.apply(&op)?) {
        return Err(Refused::DependsOn(name));
    }
    Ok(op)
}

pub enum RestoreFault {
    Stale(Refused),
    Dependent(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    BelowMin {
        tracker: String,
        min: i64,
    },
    EveryNameRolled,
    NoLine {
        tracker: String,
        line: Option<String>,
    },
    UnknownTracker(String),
    NoAmount(String),
    BadAmount(String),
    UnknownTable(String),
    TableCannotRoll(String),
    NoRow {
        table: String,
        total: i64,
    },
    NoNumber,
    Changed(Part),
    NoLongerDue,
    Gone(Part),
    LedgerChanged,
    RulesChanged,
    RulesUnreadable(RulesFile),
    TimelineUnreadable,
    DependsOn(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulesFile {
    Manifest,
    HouseRuleNote,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Notice,
    Mark,
    Table,
    Name,
    Action,
    Entry,
    EntryBefore,
    DayCount,
}

pub fn restore_op(
    rules: &Rules,
    today: &Today,
    ledger: &Ledger,
    placed: ledger::Placed,
) -> Result<Op, RestoreFault> {
    let op = Op::Restore(placed);
    let next = ledger.apply(&op).map_err(RestoreFault::Stale)?;
    if let Some(name) = orphaned(rules, today, ledger, &next) {
        return Err(RestoreFault::Dependent(name));
    }
    Ok(op)
}
