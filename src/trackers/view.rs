//! The words of the trackers: results, refusals, the Due rows and the quick actions.
use super::{
    ActionRef, Amount, Change, ChangeLookup, Definition, Effect, Notice, Rules, Says, State, head,
    mark_of, notice_name, place_name, plain_reminder, reached, reminder, roll_range, short_name,
};
use crate::design::{Acts, ResultOrder, parse_signed, signed, whole};
use crate::trackers::ledger::{Action, Entry, NoticeAct, NoticeRef, ValueChange};
use splat_campaign::and_list;
use splat_content::dice::Dice;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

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
    pub(super) note: uuid::Uuid,
    pub asked: Asked,
    pub typed: String,
    pub(super) original: Option<i64>,
    pub(super) status: Field,
    pub(super) state: InputState,
    pub(super) from: AskedIn,
}

/// What remains of an open number field after a rule change.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    Current,
    /// The tile keeps the old amount in its field.
    NewEffect,
    /// Another house rule now provides the same control. Start a fresh edit.
    Moved,
    /// The field closes and Trackers shows the new button.
    Replaced {
        asks: bool,
    },
    Gone,
}

impl Field {
    pub(super) fn open(self) -> bool {
        matches!(self, Self::Current | Self::NewEffect)
    }

    fn advice(self) -> &'static str {
        match self {
            Self::Current => " If the field still shows your number, press Enter to try again.",
            Self::NewEffect => " The action has a new effect. Escape cancels the old amount.",
            _ => "",
        }
    }

    pub(super) fn next_step(self, asking: &Asking, valid: bool) -> &'static str {
        let asked = &asking.asked;
        match self {
            Self::Current | Self::NewEffect => "",
            Self::Moved => match (asked, valid) {
                (Asked::Value(_), true) => " Enter the value again.",
                (Asked::Value(_), false) => " Type a whole number.",
                (Asked::Amount(_), true) => {
                    " Choose the action in Trackers and enter the amount again."
                }
                (Asked::Amount(_), false) => {
                    " Choose the action in Trackers and type a whole number."
                }
            },
            Self::Replaced { asks: false } => {
                " The action has a new effect. It no longer asks for an amount."
            }
            Self::Replaced { asks: true } if asking.from != AskedIn::Trackers => {
                " The action has a new effect. Choose it in Trackers and type a whole number."
            }
            Self::Replaced { asks: true } if valid => {
                " The action has a new effect. Choose it again to enter an amount."
            }
            Self::Replaced { asks: true } => {
                " The action has a new effect. Choose it again to enter a whole number."
            }
            Self::Gone => match (asked, valid) {
                (Asked::Value(_), true) => " When the tracker returns, enter the value again.",
                (Asked::Amount(_), true) => " When the action returns, enter the amount again.",
                (Asked::Value(_), false) => " When the tracker returns, type a whole number.",
                (Asked::Amount(_), false) => " When the action returns, type a whole number.",
            },
        }
    }
}

pub(super) enum InputState {
    Editing,
    Releasing,
    Invalid,
    Refused(Refusal),
    /// Keep the failed read as history when the value field returns.
    LedgerRefused(String),
    /// An amount reports in the footer. Only this field owns its live instructions.
    Reported {
        id: ResultOrder,
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    Amount(ActionRef),
    Value(TrackerLine),
}

impl Asking {
    pub(super) fn amount(&self) -> Option<i64> {
        parse_signed(&self.typed).filter(|n| i32::try_from(*n).is_ok())
    }

    pub(super) fn unchanged(&self, amount: Option<i64>) -> bool {
        amount.is_some() && amount == self.original
    }

    pub(super) fn applies_on_leave(&self) -> bool {
        matches!(self.asked, Asked::Value(_)) && self.warning().is_none()
    }

    pub fn entered(&self) -> Option<&str> {
        (!self.typed.trim().is_empty()).then_some(&self.typed)
    }

    /// A ledger warning can hide the field before it loses focus, or after a write failed.
    pub fn hidden_value(&self, rules: &Rules) -> Option<String> {
        let Asked::Value(line) = &self.asked else {
            return None;
        };
        let amount = self.amount();
        if self.unchanged(amount) {
            return None;
        }
        let name = place_name(rules, &line.tracker, line.line.as_deref());
        let typed = &self.typed;
        let repair = "Fix the file and choose Try again.";
        Some(if amount.is_none() {
            let problem = match self.entered() {
                Some(words) => format!("“{words}” is not valid for {name}."),
                None => format!("The value for {name} is empty."),
            };
            format!("{problem} Closing Trackers will not save it. {repair}")
        } else if self.applies_on_leave() {
            format!(
                "“{typed}” is pending for {name}. Splat will try to save it when you close Trackers."
            )
        } else {
            format!(
                "“{typed}” was not saved for {name}. Closing Trackers will not retry. {repair} Then press Enter in the field."
            )
        })
    }

    /// An open field can outlive a refusal, or have no refusal yet.
    pub fn key(&self) -> &'static str {
        match self.status {
            Field::NewEffect => "Esc",
            _ => "Enter",
        }
    }

    pub fn warning(&self) -> Option<&str> {
        if self.status == Field::NewEffect {
            return self.warning_for(self.status.advice().trim_start());
        }
        self.warning_for("Type a whole number. Enter applies it. Escape cancels.")
    }

    pub fn hidden_warning(&self) -> Option<&str> {
        self.warning_for("When the field returns, type a whole number.")
    }

    fn warning_for(&self, invalid: &'static str) -> Option<&str> {
        match &self.state {
            InputState::Invalid => Some(invalid),
            InputState::LedgerRefused(reason) => Some(reason),
            InputState::Refused(refusal) => Some(refusal.warning()),
            _ => None,
        }
    }

    pub fn retry_after_read(&self) -> bool {
        matches!(self.state, InputState::LedgerRefused(_))
    }

    pub fn releasing(&self) -> bool {
        matches!(self.state, InputState::Releasing)
    }

    pub(super) fn update_advice(&self, acts: &mut Acts<super::Trackers>, field: Option<Field>) {
        if let InputState::Reported { id, reason } = &self.state
            && let Some(act) = acts.current_mut().find(|act| act.id == *id)
        {
            act.words.clone_from(reason);
            act.words.push_str(field.map_or("", Field::advice));
        }
    }

    pub(super) fn refresh(&mut self, rules: &Rules) -> Field {
        self.status = self.field(rules);
        self.status
    }

    fn field(&self, rules: &Rules) -> Field {
        let field = match self.asked.owner(rules) {
            Some(note) if note == self.note => Field::Current,
            Some(_) => Field::Moved,
            None => return Field::Gone,
        };
        let Asked::Amount(action) = &self.asked else {
            return field;
        };
        let quick = rules
            .def(&action.tracker)
            .and_then(|def| def.quick.iter().find(|quick| quick.label == action.label));
        match quick {
            Some(quick) if quick.does == action.does => field,
            Some(_) if field.open() && self.from != AskedIn::Trackers => Field::NewEffect,
            Some(quick) => Field::Replaced { asks: quick.asks() },
            None => Field::Gone,
        }
    }
}

impl Asked {
    /// A Trackers tile keeps the old amount at its button. A write still checks the effect.
    pub fn at_button(&self, current: &ActionRef) -> bool {
        matches!(self, Self::Amount(old) if old.tracker == current.tracker
            && old.line == current.line && old.label == current.label)
    }

    pub(super) fn line(&self) -> (&str, Option<&str>) {
        match self {
            Self::Value(line) => (&line.tracker, line.line.as_deref()),
            Self::Amount(action) => (&action.tracker, action.line.as_deref()),
        }
    }

    pub(super) fn owner(&self, rules: &Rules) -> Option<uuid::Uuid> {
        let (key, line) = self.line();
        let tracker = rules.trackers.iter().find(|t| t.key == key)?;
        let def = tracker.def.as_ref().ok()?;
        def.instances().contains(&line).then_some(tracker.note)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackerLine {
    pub tracker: String,
    pub line: Option<String>,
}

pub(super) fn not_recorded(name: &str, why: &str) -> String {
    format!("Nothing was recorded for {name}. {why}")
}

/// The number can outlive the field. Only the field can offer an Enter retry.
pub(super) struct Refusal {
    reason: String,
    while_open: Option<String>,
}

impl Refusal {
    pub(super) fn new(name: &str, why: &str, field: Field) -> Self {
        let reason = not_recorded(name, why);
        let while_open = (why == super::RULES_CHANGED && field.open())
            .then(|| format!("{reason}{}", field.advice()));
        Self { reason, while_open }
    }

    pub(super) fn warning(&self) -> &str {
        self.while_open.as_deref().unwrap_or(&self.reason)
    }

    pub(super) fn report(self, acts: &mut Acts<super::Trackers>) -> InputState {
        let Some(warning) = self.while_open else {
            acts.refuse(self.reason);
            return InputState::Editing;
        };
        acts.refuse(warning);
        InputState::Reported {
            id: acts.newest_first().next().expect("the amount refusal").id,
            reason: self.reason,
        }
    }

    pub(super) fn closed(&self, typed: &str, field: Field) -> String {
        let mut words = format!("You entered “{typed}”. {}", self.reason);
        if field == Field::Current && self.while_open.is_some() {
            words.push_str(" Enter the value again.");
        }
        words
    }
}

/// The identity shared by a tracker row and the results of its actions.
pub fn line_object(tracker: &str, line: Option<&str>) -> String {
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

/// `"1d6: [4]"` reads as `Rolled 4 on 1d6`.
fn rolled(text: &str) -> String {
    let Some((dice, faces)) = text.split_once(": [") else {
        return format!("Rolled {text}");
    };
    let faces = faces.trim_end_matches(']').split(',');
    let faces: Vec<i64> = faces.filter_map(|face| face.trim().parse().ok()).collect();
    let total = Dice::parse(dice).and_then(|dice| dice.settle(&faces, false));
    let total = total.map_or_else(|_| faces.iter().sum(), |roll| roll.total);
    format!("Rolled {total} on {dice}")
}

pub(super) fn roll_words(change: &ValueChange) -> Option<String> {
    let roll = change.roll.as_ref()?;
    Some(match &change.row {
        Some(row) => format!("{}: {row}", rolled(roll)),
        None => format!("{}.", rolled(roll)),
    })
}

/// The names of marks. Marks that share a name also show their values.
fn told_apart(marks: Vec<(String, i64)>) -> Vec<String> {
    let mut counts = HashMap::new();
    for (name, _) in &marks {
        *counts.entry(name).or_insert(0) += 1;
    }
    let shown = marks.iter().map(|(name, at)| match counts[name] > 1 {
        true => format!("{name} at {}", whole(*at)),
        false => name.clone(),
    });
    shown.collect()
}

/// The values a press left are history. A notice it raised can go away and come back.
pub(super) struct Outcome {
    recorded: Vec<String>,
    raised: Vec<(NoticeRef, Option<String>)>,
    lowered: Vec<String>,
}

impl Outcome {
    pub(super) fn words(&self) -> String {
        self.show(|_| true).0
    }

    pub(super) fn follow(
        &self,
        act: &mut crate::design::acts::Act<super::Trackers>,
        due: &HashSet<&NoticeRef>,
    ) {
        if self.raised.is_empty() {
            return;
        }
        let (words, notice) = self.show(|id| due.contains(id));
        act.words = words;
        act.offers.retain(|(label, _)| label != "Show notice");
        if let Some(notice) = notice {
            let show =
                move |trackers: &mut super::Trackers| trackers.wants_notice = Some(notice.clone());
            act.offers.insert(0, ("Show notice".into(), Rc::new(show)));
        }
    }

    fn show(&self, open: impl Fn(&NoticeRef) -> bool) -> (String, Option<NoticeRef>) {
        let mut first = None;
        let mut raised = Vec::new();
        for (id, name) in &self.raised {
            if !open(id) {
                continue;
            }
            first.get_or_insert(id);
            if let (NoticeRef::Value { at, .. }, Some(name)) = (id, name) {
                raised.push((name.clone(), *at));
            }
        }
        let mut words = self.recorded.clone();
        if !raised.is_empty() {
            let are = if raised.len() > 1 { "are" } else { "is" };
            words.push(format!("{} {are} due.", and_list(&told_apart(raised))));
        }
        words.extend(self.lowered.iter().cloned());
        (words.join(" "), first.cloned())
    }
}

pub(super) fn outcome(
    rules: &Rules,
    ledger: &impl ChangeLookup,
    state: &State,
    entries: &[Entry],
) -> Outcome {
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
        let effect = state.effects.get(&entry.id);
        // A mark without words of its own says the value, so one sentence is enough.
        let mut reached = Vec::new();
        for &at in effect.iter().flat_map(|did| &did.raised) {
            let id = NoticeRef::Value {
                change: entry.id.clone(),
                at,
            };
            let name = if let Some(reminder) = plain_reminder(rules, key, line, at) {
                reached.push((at, format!("{reminder}.")));
                None
            } else {
                Some(short_name(rules, key, line, at))
            };
            raised.push((id, name));
        }
        if let Some(Effect { value: after, .. }) = effect
            && !reached.iter().any(|(at, _)| at == after)
        {
            let name = rules.def(key).map_or(key, |def| def.name.as_str());
            let line = line.map_or(String::new(), |line| format!(" for {line}"));
            words.push(format!("{name}{line} changed to {}.", whole(*after)));
        }
        words.extend(roll_words(change));
        let named = |at: &i64| (short_name(rules, key, line, *at), *at);
        words.extend(reached.into_iter().map(|(_, reminder)| reminder));
        lowered.extend(effect.iter().flat_map(|did| &did.lowered).map(named));
    }
    let lowered = told_apart(lowered)
        .into_iter()
        .map(|name| format!("{name} is no longer due."))
        .collect();
    Outcome {
        recorded: words,
        raised,
        lowered,
    }
}

/// The tracker, line and effect shared by identical proposals.
pub type Proposal = (String, Option<String>, String);

/// Only the number and order of identical copies matter to a choice or its keyboard focus.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ChangeKey {
    pub proposal: Proposal,
    pub occurrence: usize,
    pub copies: usize,
}

pub type Tick = (NoticeRef, ChangeKey);
/// The next roll of a notice on a table: the notice, the table, the rolls made before it, and the
/// name it is for.
pub type RollKey = (NoticeRef, String, usize, Option<String>);

fn ticks(notice: &Notice, mark: Says<'_>) -> Vec<Tick> {
    let mut seen = HashMap::new();
    let changes: Vec<_> = mark
        .changes
        .iter()
        .map(|change| {
            let tracker = change.tracker.clone().unwrap_or_else(|| notice.key.clone());
            let does = format!("{:?} {:?}", change.add, change.set);
            let same = (tracker, change.instance.clone(), does);
            let count = seen.entry(same.clone()).or_insert(0);
            let nth = *count;
            *count += 1;
            (same, nth)
        })
        .collect();
    changes
        .into_iter()
        .map(|(proposal, occurrence)| {
            let key = ChangeKey {
                copies: seen[&proposal],
                proposal,
                occurrence,
            };
            (notice.id.clone(), key)
        })
        .collect()
}

fn change_words(rules: &Rules, key: &str, line: Option<&str>, change: &Change) -> String {
    let key = change.tracker.as_deref().unwrap_or(key);
    let lines = rules.def(key).is_some_and(|def| !def.per.is_empty());
    let line = change.instance.as_deref().or(line).filter(|_| lines);
    let amount = match (&change.add, change.set) {
        (_, Some(set)) => format!("set to {}", whole(set)),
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

/// Show a short amount only when it describes the action on this line.
fn suffix(action: &ActionRef, changes: &[Change]) -> Option<String> {
    let [change] = changes else { return None };
    if action.label.contains(|c: char| c.is_ascii_digit())
        || change
            .tracker
            .as_ref()
            .is_some_and(|key| key != &action.tracker)
        || change.instance.is_some() && change.instance != action.line
    {
        return None;
    }
    match (&change.add, change.set) {
        (_, Some(set)) => Some(format!("={}", whole(set))),
        (Some(Amount::Number(n)), None) => Some(signed(*n)),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct QuickAction {
    pub reference: ActionRef,
    /// The button, a refusal and Undo all identify the same tracker and line.
    pub(super) name: String,
    pub asks: bool,
    pub tracker: String,
    pub effects: String,
    pub suffix: Option<String>,
}

impl QuickAction {
    pub fn button_name(&self) -> String {
        let mut name = self.name.clone();
        if self.asks {
            name.push('…');
        }
        name
    }
}

/// A tracker can still name a saved choice after it loses its last action.
pub(super) struct TrackerActions {
    pub name: String,
    pub actions: Vec<QuickAction>,
}

/// The actions of each line, by the key of its tracker.
pub(super) fn line_actions(rules: &Rules) -> HashMap<String, TrackerActions> {
    // Each definition has unique labels. Count them before adding lines or an amount prompt.
    let mut names = HashMap::new();
    for tracker in &rules.trackers {
        let Ok(def) = &tracker.def else { continue };
        for quick in &def.quick {
            *names.entry(&quick.label).or_insert(0) += 1;
        }
    }
    let of = rules.trackers.iter().filter_map(|tracker| {
        let def = tracker.def.as_ref().ok()?;
        let lines = def.instances().into_iter();
        let actions = lines.flat_map(|line| actions_of(rules, &tracker.key, def, line));
        let entry = TrackerActions {
            name: def.name.clone(),
            actions: actions.collect(),
        };
        Some((tracker.key.clone(), entry))
    });
    let mut lines: HashMap<_, _> = of.collect();
    for action in lines.values_mut().flat_map(|tracker| &mut tracker.actions) {
        if names[&action.reference.label] > 1 {
            action.name = format!("{} · {}", action.tracker, action.name);
        }
    }
    lines
}

fn actions_of(rules: &Rules, key: &str, def: &Definition, line: Option<&str>) -> Vec<QuickAction> {
    let action = |quick| {
        let reference = ActionRef::of(key, line, quick);
        let (changes, table) = reference.does.parts();
        let effects = changes
            .iter()
            .map(|change| change_words(rules, key, line, change));
        let roll = table.map(|key| format!("Roll on {}", rules.table_name(key)));
        QuickAction {
            name: reference.words(),
            effects: effects.chain(roll).collect::<Vec<_>>().join(", "),
            suffix: suffix(&reference, &changes),
            asks: quick.asks(),
            tracker: def.name.clone(),
            reference,
        }
    };
    def.quick.iter().map(action).collect()
}

#[derive(Clone)]
pub struct DueRoll {
    pub label: String,
    /// A repeated heading already identifies its die in the label.
    pub field_die: Option<String>,
    pub key: RollKey,
    range: (i64, i64),
    pub notes: Vec<String>,
    pub blocked: Option<&'static str>,
    pub results: Vec<String>,
    /// The names that wait for their roll. A table without names waits for one.
    pub left: usize,
}

impl DueRow {
    /// The question comes first so it is also visible on a short Due tile.
    pub(super) fn ask_again(&mut self, ask: bool) {
        if self.asking == ask {
            return;
        }
        const AGAIN: &str = "Choose the changes again. ";
        self.asking = ask;
        for words in std::iter::once(&mut self.words).chain(&mut self.under_heading) {
            if ask {
                words.insert_str(0, AGAIN);
            } else {
                words.drain(..AGAIN.len());
            }
        }
    }

    /// The notice as one sentence. A reminder without words of its own is one already.
    pub fn is_due(&self) -> String {
        let due = || format!("{} is due", self.short);
        self.plain.clone().unwrap_or_else(due)
    }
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
    asking: bool,
    pub words: String,
    /// The words under a day mark's own heading.
    pub under_heading: Option<String>,
    pub rolls: Vec<DueRoll>,
    /// The results of rolls on a table that the mark no longer has.
    pub other_results: Vec<String>,
    pub checks: Vec<(String, Tick)>,
    pub short: String,
    /// The whole notice, for a mark without words of its own.
    plain: Option<String>,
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
            row.short = format!("{} at {} · {tracker}", row.short, whole(*at));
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
        let source = rules.tables.as_ref().and_then(|tables| tables.table(key));
        let mut field_die = source.map(|source| source.dice.to_string());
        if same.nth(1).is_some() {
            let dice = field_die
                .take()
                .map_or(String::new(), |dice| format!(", {dice}"));
            label.push_str(&format!(" ({}{dice})", at + 1));
            if !names.is_empty() {
                notes.push(format!("For {}", names.join(", ")));
            }
        }
        let all_rolled = !names.is_empty() && next.is_none();
        rolls.push(DueRoll {
            label,
            field_die,
            key: (notice.id.clone(), key.to_owned(), count, next.cloned()),
            range: roll_range(rules, key).unwrap_or((i64::MIN, i64::MAX)),
            notes,
            blocked: all_rolled.then_some("Each name has its roll."),
            results: Vec::new(),
            left: match names.len() {
                0 => usize::from(count == 0),
                names => names.saturating_sub(count),
            },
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
        asking: false,
        words: mark.say.to_owned(),
        under_heading: None,
        rolls,
        other_results,
        checks: checks.zip(ticks(notice, mark)).collect(),
        short: notice.name(rules),
        plain: None,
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
    } else if let NoticeRef::Value { at, .. } = &notice.id {
        let name = place_name(rules, &notice.key, notice.instance.as_deref());
        let cause = format!("{}.", reached(&name, *at));
        row.plain = plain_reminder(rules, &notice.key, notice.instance.as_deref(), *at);
        if row.plain.is_some() {
            row.words = cause;
        } else if row.words != reminder(&name, *at) {
            row.words = format!("{cause} {}", row.words);
        }
    }
    row
}
