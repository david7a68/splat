//! House rule notes, and the replay of their tracker ledger.
pub mod ledger;
mod record;
pub use record::{Act, ActionRef, NoticePress, find_quick, roll_range};

use crate::content::Entry as Note;
use crate::loot::Sources;
use ledger::{Action, Entry, Ledger, NoticeAct, NoticeRef, Op, TableRoll};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_yaml_ng::Value;
use splat_content::dice::Dice;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use uuid::Uuid;

pub const IMPLEMENTATION: &str = "splat:house_rules";

pub trait RuleSource {
    fn manifest(&self, campaign: &crate::campaign::Campaign) -> Result<&str, &str>;
    fn note(&self, id: Uuid) -> Option<(&Note, bool)>;
    fn loot_sources(&self) -> Arc<Sources>;
    fn generation(&self) -> u64;
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    pub name: String,
    #[serde(default)]
    pub start: Start,
    pub min: Option<i64>,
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

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Change {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tracker: Option<String>,
    /// The line of a tracker with `per`. With none, the line the act was made on.
    #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add: Option<Amount>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<i64>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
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
    pub fn parts(&self) -> (Vec<Change>, Option<&str>) {
        let own = |add, set| {
            let (tracker, instance) = (None, None);
            vec![Change {
                tracker,
                instance,
                add,
                set,
            }]
        };
        let (changes, table) = match self {
            Self::Add { add, table } => (own(Some(add.clone()), None), table),
            Self::Set { set, table } => (own(None, Some(*set)), table),
            Self::Changes { changes, table } => (changes.clone(), table),
        };
        (changes, table.as_deref())
    }
}

impl Quick {
    pub fn asks(&self) -> bool {
        self.does.parts().0.iter().any(Change::asks)
    }
}

impl Change {
    fn asks(&self) -> bool {
        matches!(
            self.add.as_ref().map(Amount::read),
            Some(Ok(Add::Ask { .. }))
        )
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(untagged)]
pub enum Amount {
    Number(i64),
    Words(String),
}

enum Add<'a> {
    Number(i64),
    Dice(&'a str),
    Ask { minus: bool },
}

impl Amount {
    fn read(&self) -> Result<Add<'_>, String> {
        match self {
            Self::Number(n) => Ok(Add::Number(*n)),
            Self::Words(words) => match words.trim() {
                "ask" => Ok(Add::Ask { minus: false }),
                "-ask" => Ok(Add::Ask { minus: true }),
                dice => match Dice::parse(dice) {
                    Ok(_) => Ok(Add::Dice(dice)),
                    Err(_) => Err(format!("“{dice}” is not a number, dice, ask or -ask.")),
                },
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
    /// With none, the first sentence of `say`.
    pub name: Option<String>,
    pub at: Option<u64>,
    pub every: Option<u64>,
    /// With none, a schedule counts from Day 1.
    pub from: Option<u64>,
    pub say: String,
    #[serde(default)]
    pub tables: Vec<MarkTable>,
    #[serde(default)]
    pub changes: Vec<Change>,
}

impl DayMark {
    pub fn title(&self) -> &str {
        let name = self.name.as_deref();
        name.unwrap_or_else(|| first_sentence(&self.say))
    }

    /// The next occurrence strictly after today, without replaying earlier days.
    pub fn next_day(&self, today: u64) -> Option<u64> {
        match (self.at, self.every) {
            (Some(day), None) => (day > today).then_some(day),
            (None, Some(every)) if every > 0 => {
                let from = self.from.unwrap_or(1);
                let periods = (today.saturating_sub(from) / every).checked_add(1)?;
                from.checked_add(periods.checked_mul(every)?)
            }
            _ => None,
        }
    }

    pub fn days_until(&self, today: u64) -> impl Iterator<Item = u64> + '_ {
        std::iter::successors(self.next_day(0), |day| self.next_day(*day))
            .take_while(move |day| *day <= today)
    }

    fn says(&self) -> Says<'_> {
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
    fn says(&self) -> Says<'_> {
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
            return vec![None];
        }
        self.per.iter().map(|word| Some(word.as_str())).collect()
    }

    fn has_line(&self, instance: Option<&str>) -> bool {
        match instance {
            None => self.per.is_empty(),
            Some(name) => self.per.iter().any(|word| word == name),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Member<T> {
    pub key: String,
    pub def: Result<T, String>,
    pub note: Uuid,
}

pub type Tracker = Member<Definition>;
pub type Dated = Member<DayMark>;

fn def_of<'a, T>(members: &'a [Member<T>], key: &str) -> Option<&'a T> {
    let member = members.iter().find(|member| member.key == key)?;
    member.def.as_ref().ok()
}

#[derive(Clone, Default)]
pub struct Rules {
    pub notes: Vec<String>,
    pub empty_notes: Vec<(Uuid, String)>,
    pub member_names: HashMap<(Uuid, String), String>,
    pub trackers: Vec<Tracker>,
    pub day_marks: Vec<Dated>,
    /// An invalid tracker with marks or an invalid day mark can hide a notice.
    pub blocked_marks: bool,
    pub problems: Vec<(Option<Uuid>, String)>,
    pub unreadable: Option<String>,
    pub tables: Option<Arc<Sources>>,
}

impl Rules {
    pub fn in_play(&self) -> bool {
        !self.notes.is_empty() || !self.problems.is_empty() || self.unreadable.is_some()
    }

    pub fn same_definitions(&self, other: &Rules) -> bool {
        self.notes == other.notes
            && self.empty_notes == other.empty_notes
            && self.member_names == other.member_names
            && self.trackers == other.trackers
            && self.day_marks == other.day_marks
            && self.blocked_marks == other.blocked_marks
            && self.problems == other.problems
            && self.unreadable == other.unreadable
    }

    pub fn def(&self, key: &str) -> Option<&Definition> {
        def_of(&self.trackers, key)
    }

    pub fn day_mark(&self, key: &str) -> Option<&DayMark> {
        def_of(&self.day_marks, key)
    }

    pub fn day_title<'a>(&'a self, key: &'a str) -> &'a str {
        self.day_mark(key).map_or(key, DayMark::title)
    }

    pub fn table_name<'a>(&'a self, key: &'a str) -> &'a str {
        let table = self.tables.as_ref().and_then(|tables| tables.table(key));
        table.map_or(key, |table| table.name())
    }

    pub fn cannot_read(error: String) -> Self {
        Self {
            unreadable: Some(error),
            ..Self::default()
        }
    }
}

pub const IN_PLAY: &str = "splat_in_play";

pub fn rules_in_play(entry: &Note) -> Result<Vec<Uuid>, String> {
    read_in_play(entry.fields.get(IN_PLAY)).map_err(|why| format!("{}: {why}", entry.path))
}

/// A bad reference leaves the whole list unknown, including the switches for other rules.
pub fn read_in_play(value: Option<&Value>) -> Result<Vec<Uuid>, String> {
    #[derive(Deserialize)]
    struct Reference {
        id: Uuid,
    }
    let list: Option<Vec<Reference>> =
        serde_yaml_ng::from_value(value.cloned().unwrap_or_default()).map_err(|_| {
            format!("“{IN_PLAY}” must be a list of house rules. Give each rule a valid “id”.")
        })?;
    Ok(list.into_iter().flatten().map(|r| r.id).collect())
}

pub fn is_house_rule_note(entry: &Note) -> bool {
    entry.kind == "rule" && entry.fields.rule_implementation() == Some(IMPLEMENTATION)
}

const TRACKERS: &str = "trackers";
const DAY_MARKS: &str = "day_marks";

fn members<'a>(entry: &'a Note, part: &str) -> impl Iterator<Item = (&'a str, &'a Value)> {
    let members = entry.fields.get("splat_members");
    let part = members.and_then(|members| members.get(part)?.as_mapping());
    let part = part.into_iter().flatten();
    part.filter_map(|(key, value)| Some((key.as_str()?, value)))
}

fn read_members<T: DeserializeOwned>(entry: &Note, part: &str) -> impl Iterator<Item = Member<T>> {
    members(entry, part).map(|(key, value)| Member {
        key: key.to_owned(),
        def: serde_yaml_ng::from_value(value.clone())
            .map_err(|error| format!("In {}, {error}", entry.name)),
        note: entry.id,
    })
}

/// A bad member stops only itself.
pub fn read_rules(
    tables: Arc<Sources>,
    notes: Vec<Result<Note, (Uuid, String)>>,
    unreadable: Vec<&Note>,
) -> Rules {
    let mut rules = Rules {
        tables: Some(tables),
        ..Rules::default()
    };
    let mut owners: HashMap<String, Vec<String>> = HashMap::new();
    let mut with_marks = HashSet::new();
    // Reserve the keys from the last readable copy. Never use a stale definition.
    for entry in unreadable {
        for (key, _) in members(entry, TRACKERS).chain(members(entry, DAY_MARKS)) {
            let owners = owners.entry(key.to_owned()).or_default();
            owners.push(entry.name.clone());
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
        let name = &entry.name;
        if !is_house_rule_note(&entry) {
            let words = format!("{name} is in play, but it is not a house rule note.");
            rules.problems.push((Some(entry.id), words));
            continue;
        }
        rules.notes.push(name.clone());
        let mut empty = true;
        for (key, value) in members(&entry, TRACKERS).chain(members(&entry, DAY_MARKS)) {
            empty = false;
            // The tracker can fail to parse before its marks are read.
            if let Some(marks) = value.get("marks")
                && marks.as_sequence().is_none_or(|marks| !marks.is_empty())
            {
                with_marks.insert((entry.id, key.to_owned()));
            }
            if let Some(name) = value.get("name").and_then(Value::as_str) {
                let member = (entry.id, key.to_owned());
                rules.member_names.insert(member, name.to_owned());
            }
            let owners = owners.entry(key.to_owned()).or_default();
            owners.push(name.clone());
        }
        if empty {
            rules.empty_notes.push((entry.id, name.clone()));
        }
        for mut tracker in read_members::<Definition>(&entry, TRACKERS) {
            if let Ok(def) = &mut tracker.def {
                // A change and a value identify one notice. Keep the first mark in file order.
                let mut counts = HashMap::new();
                def.marks.retain(|mark| {
                    let count = counts.entry(mark.at).or_insert(0);
                    *count += 1;
                    if *count == 2 {
                        let words = format!(
                            "{} has more than one mark at {} in {}. Splat uses the first. Give each mark a different value.",
                            def.name, mark.at, entry.path
                        );
                        rules.problems.push((Some(entry.id), words));
                    }
                    *count == 1
                });
            }
            rules.trackers.push(tracker);
        }
        rules.day_marks.extend(read_members(&entry, DAY_MARKS));
    }
    let trackers = checked(&rules.trackers, &owners, |def| {
        validate_definition(def, &rules)
    });
    let day_marks = checked(&rules.day_marks, &owners, |def| {
        validate_day_mark(def, &rules)
    });
    let blocked_marks = day_marks.iter().any(|m| m.def.is_err())
        || trackers
            .iter()
            .any(|t| t.def.is_err() && with_marks.contains(&(t.note, t.key.clone())));
    Rules {
        trackers,
        day_marks,
        blocked_marks,
        ..rules
    }
}

fn checked<T: Clone>(
    members: &[Member<T>],
    owners: &HashMap<String, Vec<String>>,
    check: impl Fn(&T) -> Result<(), String>,
) -> Vec<Member<T>> {
    let mut members = members.to_vec();
    for member in &mut members {
        let Ok(def) = &member.def else { continue };
        let fault = match owners.get(&member.key).filter(|notes| notes.len() > 1) {
            Some(notes) => Some(format!(
                "The key {} is in {}. A key names one tracker or day mark.",
                member.key,
                notes.join(" and ")
            )),
            None => check(def).err(),
        };
        if let Some(fault) = fault {
            member.def = Err(fault);
        }
    }
    members
}

fn check_table(rules: &Rules, key: &str) -> Result<(), String> {
    match &rules.tables {
        Some(tables) => tables.problem(key).map_or(Ok(()), Err),
        None => Err(format!("No roll table has the key “{key}”.")),
    }
}

/// `own` is the tracker the change belongs to. `alone`: the act has no other change, so it may ask.
fn check_change(
    rules: &Rules,
    own: Option<&Definition>,
    change: &Change,
    alone: bool,
) -> Result<(), String> {
    let (key, target) = match &change.tracker {
        Some(key) => {
            let target = rules.trackers.iter().find(|t| t.key == *key);
            let target =
                target.ok_or_else(|| format!("No tracker in play has the key “{key}”."))?;
            (key.as_str(), target.def.as_ref().ok())
        }
        None => {
            let own = own.ok_or("A day mark’s change names its tracker.")?;
            ("This tracker", Some(own))
        }
    };
    if let Some(target) = target {
        let no_line = |word| Err(format!("{key} has no line for {word}."));
        match &change.instance {
            Some(_) if target.per.is_empty() => {
                return Err(format!(
                    "{key} has no per, so a change to it names no line."
                ));
            }
            Some(word) if !target.per.contains(word) => return no_line(word),
            None if change.tracker.is_some() && !target.per.is_empty() => {
                let lines = own.map_or(&[][..], |own| own.per.as_slice());
                if lines.is_empty() {
                    return Err(format!("{key} has per, so a change to it needs a name."));
                }
                if let Some(word) = lines.iter().find(|word| !target.per.contains(word)) {
                    return no_line(word);
                }
            }
            _ => {}
        }
    }
    let number = match (&change.add, change.set) {
        (Some(add), None) => match add.read()? {
            Add::Ask { .. } if !alone => {
                return Err("ask works only in an action of one change.".into());
            }
            Add::Number(n) => n,
            _ => 0,
        },
        (None, Some(set)) => set,
        _ => return Err("A change has add or set.".into()),
    };
    match i32::try_from(number) {
        Ok(_) => Ok(()),
        Err(_) => Err("Use a number from -2,147,483,648 to 2,147,483,647.".into()),
    }
}

fn check_says(
    rules: &Rules,
    own: Option<(&Definition, i64)>,
    says: Says<'_>,
) -> Result<(), String> {
    if let Some(key) = repeated(says.tables.iter().map(MarkTable::key)) {
        let mark = match own {
            Some((_, at)) => format!("The mark at {at}"),
            None => "This day mark".to_owned(),
        };
        let named = says
            .tables
            .iter()
            .any(|table| table.key() == key && !table.names().is_empty());
        let advice = if named {
            "Keep one entry and put all names in one list."
        } else {
            "Keep one entry."
        };
        return Err(format!("{mark} repeats table “{key}”. {advice}"));
    }
    for table in says.tables {
        check_table(rules, table.key())?;
    }
    for change in says.changes {
        check_change(rules, own.map(|(def, _)| def), change, false)?;
    }
    Ok(())
}

fn repeated<'a>(names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let mut seen = HashSet::new();
    names.into_iter().find(|name| !seen.insert(*name))
}

pub fn validate_definition(def: &Definition, rules: &Rules) -> Result<(), String> {
    if let Some(line) = repeated(def.per.iter().map(String::as_str)) {
        return Err(format!(
            "Two lines are named “{line}”. Give each line its own name."
        ));
    }
    if let Start::Per(values) = &def.start
        && let Some(word) = values.keys().find(|word| !def.per.contains(word))
    {
        return Err(format!("start names “{word}”, which is not in per."));
    }
    if let Some(label) = repeated(def.quick.iter().map(|quick| quick.label.as_str())) {
        return Err(format!(
            "Two actions are named “{label}”. Give each action its own name."
        ));
    }
    for quick in &def.quick {
        let named = |error| format!("{}: {error}", quick.label);
        let (changes, table) = quick.does.parts();
        if changes.is_empty() {
            return Err(format!("{} needs at least one change.", quick.label));
        }
        for change in &changes {
            check_change(rules, Some(def), change, changes.len() == 1).map_err(named)?;
        }
        if let Some(key) = table {
            check_table(rules, key).map_err(named)?;
        }
    }
    let mut marks = def.marks.iter();
    marks.try_for_each(|mark| check_says(rules, Some((def, mark.at)), mark.says()))
}

pub fn validate_day_mark(mark: &DayMark, rules: &Rules) -> Result<(), String> {
    match (mark.at, mark.every, mark.from) {
        (Some(0), None, _) | (None, Some(0), _) => Err("A day mark’s day is 1 or more.".into()),
        (Some(_), None, Some(_)) => Err("from works only with every.".into()),
        (Some(_), None, _) | (None, Some(_), _) => check_says(rules, None, mark.says()),
        _ => Err("A day mark has at or every.".into()),
    }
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
    /// One notice for all its open days, oldest first. It acts on the first.
    pub days: Vec<u64>,
}

#[derive(Clone, Debug, Default)]
pub struct Effect {
    pub value: i64,
    pub raised: Vec<i64>,
    pub lowered: Vec<i64>,
}

type Line = (String, Option<String>);

#[derive(Clone, Debug, Default)]
pub struct State {
    values: HashMap<Line, i64>,
    pub due: Vec<Notice>,
    pub effects: HashMap<String, Effect>,
    /// How many entries name each tracker that no note in play has, in the file's order.
    pub unknown: Vec<(String, usize)>,
    pub missing_lines: BTreeMap<Line, usize>,
    /// How each one-time day mark ended, also when the clock moved back since.
    pub finished_days: HashMap<String, &'static str>,
    pub too_many_days: BTreeSet<String>,
    pub clock_not_read: Option<String>,
}

impl State {
    pub fn value(&self, rules: &Rules, key: &str, instance: Option<&str>) -> i64 {
        let line = (key.to_owned(), instance.map(str::to_owned));
        self.values.get(&line).copied().unwrap_or_else(|| {
            let def = rules.def(key);
            def.map_or(0, |def| def.start(instance))
        })
    }

    fn raised(&self, id: &NoticeRef) -> bool {
        let NoticeRef::Value { change, at } = id else {
            return true;
        };
        let effect = self.effects.get(change);
        effect.is_some_and(|effect| effect.raised.contains(at))
    }

    fn count_unknown(&mut self, key: &str) {
        match self.unknown.iter_mut().find(|(known, _)| known == key) {
            Some((_, count)) => *count += 1,
            None => self.unknown.push((key.to_owned(), 1)),
        }
    }
}

/// Dismiss All writes one entry for each open day, so more days than this are refused.
const MAX_OPEN_DAYS: usize = 30_000;

/// A value is `start`, then every change in ledger order. A day mark's notices are its days up to
/// `today` that no entry ends.
pub fn replay(rules: &Rules, ledger: &Ledger, today: &Today) -> State {
    replay_entries(rules, &ledger.changes, today)
}

/// The state at a point in the ledger. Later entries cannot end a notice or take a turn here.
pub fn replay_entries(rules: &Rules, entries: &[Entry], today: &Today) -> State {
    let mut state = State::default();
    let mut ended = HashSet::new();
    let mut day_rolls: HashMap<&NoticeRef, Vec<TableRoll>> = HashMap::new();
    let mut due: Vec<Option<Notice>> = Vec::new();
    // A fall ends the notices that no entry anywhere in the ledger names: `falling` holds them
    // by line, with their place in `due`. `held` has the place of each other one.
    let named: HashSet<&NoticeRef> = entries.iter().filter_map(Entry::notice).collect();
    let mut held: HashMap<NoticeRef, usize> = HashMap::new();
    let mut falling: HashMap<Line, Vec<(usize, i64)>> = HashMap::new();
    for entry in entries {
        let change = match &entry.action {
            Action::Change(change) => change,
            Action::Notice { notice, act } => {
                if let NoticeRef::Day { mark, day } = notice {
                    match (rules.day_mark(mark), act) {
                        (Some(_), NoticeAct::Roll(roll)) => {
                            day_rolls.entry(notice).or_default().push(roll.clone());
                        }
                        (Some(def), _) => {
                            if def.at == Some(*day) {
                                let how = if entry.dismissed() {
                                    "Dismissed"
                                } else {
                                    "Done"
                                };
                                state.finished_days.insert(mark.clone(), how);
                            }
                            ended.insert(notice);
                        }
                        (None, _) if rules.day_marks.iter().all(|m| m.key != *mark) => {
                            state.count_unknown(mark);
                        }
                        (None, _) => {}
                    }
                } else if let Some(&at) = held.get(notice) {
                    match (act, &mut due[at]) {
                        (NoticeAct::Roll(roll), Some(open)) => open.rolls.push(roll.clone()),
                        (NoticeAct::Roll(_), None) => {}
                        (_, open) => *open = None,
                    }
                }
                continue;
            }
        };
        let key = &change.tracker;
        let Some(def) = rules.def(key) else {
            if rules.trackers.iter().all(|tracker| tracker.key != *key) {
                state.count_unknown(key);
            }
            continue;
        };
        let instance = change.instance.as_deref();
        let line = (key.clone(), change.instance.clone());
        if !def.has_line(instance) {
            *state.missing_lines.entry(line).or_default() += 1;
            continue;
        }
        let before = state.values.get(&line).copied();
        let before = before.unwrap_or_else(|| def.start(instance));
        let value = change.amount.value_after(before);
        state.values.insert(line.clone(), value);
        let mut effect = Effect {
            value,
            ..Effect::default()
        };
        if value < before
            && let Some(open) = falling.get_mut(&line)
        {
            for (place, at) in open.extract_if(.., |(_, at)| *at > value) {
                due[place] = None;
                effect.lowered.push(at);
            }
        }
        for mark in &def.marks {
            if before < mark.at && mark.at <= value {
                let id = NoticeRef::Value {
                    change: entry.id.clone(),
                    at: mark.at,
                };
                if named.contains(&id) {
                    held.insert(id.clone(), due.len());
                } else {
                    let open = falling.entry(line.clone()).or_default();
                    open.push((due.len(), mark.at));
                }
                due.push(Some(Notice {
                    id,
                    key: key.clone(),
                    instance: change.instance.clone(),
                    rolls: Vec::new(),
                    days: Vec::new(),
                }));
                effect.raised.push(mark.at);
            }
        }
        state.effects.insert(entry.id.clone(), effect);
    }
    let day_marks = rules.day_marks.iter();
    let day_marks = day_marks.filter_map(|m| Some((&m.key, m.def.as_ref().ok()?)));
    match today {
        Today::NotRead(why) => {
            let any = day_marks.count() > 0;
            state.clock_not_read = any.then(|| why.clone());
        }
        Today::Day(today) => {
            for (mark, def) in day_marks {
                let id = |day| NoticeRef::Day {
                    mark: mark.clone(),
                    day,
                };
                let open = def
                    .days_until(*today)
                    .filter(|day| !ended.contains(&id(*day)));
                let days: Vec<u64> = open.take(MAX_OPEN_DAYS + 1).collect();
                if days.len() > MAX_OPEN_DAYS {
                    state.too_many_days.insert(mark.clone());
                } else if let Some(first) = days.first() {
                    state.due.push(Notice {
                        rolls: day_rolls.remove(&id(*first)).unwrap_or_default(),
                        id: id(*first),
                        key: mark.clone(),
                        instance: None,
                        days,
                    });
                }
            }
        }
    }
    state.due.sort_by_key(|notice| notice.days[0]);
    state.due.extend(due.into_iter().flatten());
    state
}

pub fn mark_of<'a>(rules: &'a Rules, notice: &Notice) -> Option<Says<'a>> {
    match &notice.id {
        NoticeRef::Value { at, .. } => {
            let mut marks = rules.def(&notice.key)?.marks.iter();
            marks.find(|mark| mark.at == *at).map(Mark::says)
        }
        NoticeRef::Day { mark, .. } => rules.day_mark(mark).map(DayMark::says),
    }
}

/// The words that the file has for a mark that the DM gave none.
pub fn reminder(name: &str, at: i64) -> String {
    format!("{name} reached {at}.")
}

/// The same words on screen: a true minus sign, and no period.
pub fn reached(name: &str, at: i64) -> String {
    let sign = if at < 0 { "\u{2212}" } else { "" };
    format!("{name} reached {sign}{}", at.unsigned_abs())
}

/// The notice of a mark without words of its own, as one sentence without its period.
pub fn plain_reminder(
    rules: &Rules,
    tracker: &str,
    instance: Option<&str>,
    at: i64,
) -> Option<String> {
    let def = rules.def(tracker)?;
    let plain = reminder(&def.name, at);
    let mut marks = def.marks.iter();
    marks
        .find(|mark| mark.at == at)
        .filter(|mark| mark.say == plain)?;
    let line = instance.map_or(String::new(), |line| format!(" for {line}"));
    Some(reached(&format!("{}{line}", def.name), at))
}

pub fn short_name(rules: &Rules, tracker: &str, instance: Option<&str>, at: i64) -> String {
    if let Some(words) = plain_reminder(rules, tracker, instance, at) {
        return words;
    }
    let mut marks = rules.def(tracker).into_iter().flat_map(|def| &def.marks);
    let mark = marks.find(|mark| mark.at == at);
    let first = mark.map_or("Notice", |mark| first_sentence(&mark.say));
    match instance {
        Some(name) => format!("{first} for {name}"),
        None => first.to_owned(),
    }
}

fn day_name(rules: &Rules, mark: &str, day: u64) -> String {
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

/// The others of its press, and every entry about a notice that they raised, in the ledger's order.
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
    let mut taken = HashSet::new();
    while let Some(entry) = pending.pop() {
        if taken.insert(entry.id.as_str()) {
            let press = entry
                .press
                .as_ref()
                .and_then(|p| by_press.remove(p.as_str()));
            pending.extend(press.into_iter().flatten());
            pending.extend(by_change.remove(entry.id.as_str()).into_iter().flatten());
        }
    }
    let gone = |entry: &&Entry| taken.contains(entry.id.as_str());
    ledger.changes.iter().filter(gone).cloned().collect()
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
            let (tracker, line) = raised.map_or(("", None), |change| {
                (change.tracker.as_str(), change.instance.as_deref())
            });
            short_name(rules, tracker, line, *at)
        }
        NoticeRef::Day { mark, day } => day_name(rules, mark, *day),
    }
}

pub fn head(entries: &[Entry]) -> Option<&Entry> {
    let end = entries.iter().find(|entry| entry.ended().is_some());
    end.or_else(|| entries.iter().find(|entry| entry.change().is_some()))
        .or(entries.first())
}

pub fn label(rules: &Rules, ledger: &impl ChangeLookup, entries: &[Entry]) -> String {
    let Some(entry) = head(entries) else {
        return String::new();
    };
    let (notice, act) = match &entry.action {
        Action::Change(change) => {
            let place = || place_name(rules, &change.tracker, change.instance.as_deref());
            let why = change.why.clone();
            return why.unwrap_or_else(|| format!("{} change", place()));
        }
        Action::Notice { notice, act } => (notice, act),
    };
    let ends = entries.iter().filter(|entry| entry.dismissed()).count();
    match (act, notice) {
        (NoticeAct::Roll(roll), _) => format!("{} roll", rules.table_name(&roll.table)),
        (NoticeAct::Done, _) => format!("{} done", notice_name(rules, ledger, notice)),
        (NoticeAct::Dismissed, NoticeRef::Day { mark, .. }) if ends > 1 => {
            format!("{} ×{ends} dismissed", rules.day_title(mark))
        }
        (NoticeAct::Dismissed, _) => {
            format!("{} dismissed", notice_name(rules, ledger, notice))
        }
    }
}

/// The act on a notice that a change raises in `ledger` and raises no more in `next`.
pub fn orphaned(rules: &Rules, today: &Today, ledger: &Ledger, next: &Ledger) -> Option<String> {
    let (before, after) = (replay(rules, ledger, today), replay(rules, next, today));
    let orphan = next.changes.iter().find(|entry| {
        let notice = entry.notice();
        notice.is_some_and(|notice| before.raised(notice) && !after.raised(notice))
    })?;
    let press = next.changes.iter().filter(|entry| entry.same_press(orphan));
    let press: Vec<Entry> = press.cloned().collect();
    Some(label(rules, next, &press))
}

pub const LEDGER_CHANGED: &str = "Trackers.md changed. Check the new values, then press again.";
pub const DAY_CHANGED: &str = "The campaign day changed. Check the notices, then press again.";
pub const RULES_CHANGED: &str = "The house rule note changed. Check it, then press again.";

/// Why an act waits for a later one, `label`, that needs what it takes away.
pub fn depends_on(label: &str) -> String {
    format!("Undo or delete “{label}” first.")
}

pub fn checked_op(rules: &Rules, today: &Today, ledger: &Ledger, op: Op) -> Result<Op, String> {
    match orphaned(rules, today, ledger, &ledger.apply(&op)?) {
        Some(label) => Err(depends_on(&label)),
        None => Ok(op),
    }
}
