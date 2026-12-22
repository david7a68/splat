//! The history of each tracker and day mark, and the problems of the house rule notes.
use super::view::result_words;
use super::{
    ChangeLookup, Definition, Refused, RestoreFault, Rules, Start, State, Trackers, ids, label,
    ledger, place_name, removal, restore_op, turn, with_dependents,
};
use crate::design::{Acts, count, signed};
use ledger::{Action, Delta, Entry, Ledger, NoticeRef};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub entry: Entry,
    pub words: String,
    pub value: Option<i64>,
}

struct Changes<'a>(HashMap<&'a str, &'a Entry>);

impl ChangeLookup for Changes<'_> {
    fn change(&self, id: &str) -> Option<&Entry> {
        self.0.get(id).copied()
    }
}

fn amount(delta: Delta) -> String {
    match delta {
        Delta::Set { set, .. } => format!("set to {set}"),
        Delta::Add { add } => signed(i64::from(add)),
    }
}

pub(super) fn rows(rules: &Rules, ledger: &Ledger, state: &State) -> HashMap<String, Vec<Row>> {
    let mut rows: HashMap<String, Vec<Row>> = HashMap::new();
    let changes = Changes(ledger.changes.iter().map(|e| (e.id.as_str(), e)).collect());
    for entry in &ledger.changes {
        let one = std::slice::from_ref(entry);
        let (key, words) = match &entry.action {
            Action::Change(change) => {
                let line = change.instance.as_ref();
                let line = line.map_or(String::new(), |name| format!("{name} "));
                let label = label(rules, &changes, one);
                let words = format!("{label}: {line}{}", amount(change.amount));
                (&change.tracker, words)
            }
            Action::Notice { notice, .. } => {
                let raised = |id| Some(&changes.change(id)?.change()?.tracker);
                let key = match notice {
                    NoticeRef::Value { change, .. } => raised(change),
                    NoticeRef::Day { mark, .. } => Some(mark),
                };
                let Some(key) = key else { continue };
                (key, result_words(rules, &changes, state, one))
            }
        };
        rows.entry(key.clone()).or_default().push(Row {
            entry: entry.clone(),
            words,
            value: state.value_after(&entry.id),
        });
    }
    rows
}

/// What does not count, each with its house rule note.
pub(super) fn problems(rules: &Rules, state: &State) -> Vec<(Option<Uuid>, String)> {
    let file = ledger::FILE;
    let mut out = rules.problems.clone();
    for key in &state.too_many_days {
        let words = format!(
            "{} has more than 30,000 days due. Check the lengths in Timeline.md and the day mark.",
            rules.day_title(key)
        );
        out.push((None, words));
    }
    let trackers = rules
        .trackers
        .iter()
        .map(|t| (t.note, &t.key, t.def.as_ref().err()));
    let marks = rules
        .day_marks
        .iter()
        .map(|m| (m.note, &m.key, m.def.as_ref().err()));
    for (note, key, error) in trackers.chain(marks) {
        if let Some(error) = error {
            let member = rules.member_names.get(&(note, key.clone()));
            let name = member.map_or(key, |(name, _)| name);
            out.push((Some(note), format!("{name}: {error}")));
        }
    }
    for ((key, line), entries) in &state.missing_lines {
        let owner = rules.trackers.iter().find(|tracker| tracker.key == *key);
        let missing = match line {
            Some(_) => "no longer has this name",
            None => "now needs a name",
        };
        let words = format!(
            "{} {missing}. Splat did not count {} in {file}.",
            place_name(rules, key, line.as_deref()),
            count(*entries, "entry", "entries"),
        );
        out.push((owner.map(|tracker| tracker.note), words));
    }
    for id in &state.overflowed {
        let words = format!(
            "The change {id} in {file} would put the value out of range. Splat did not count it."
        );
        out.push((None, words));
    }
    for (key, entries) in &state.unknown {
        let words = format!(
            "Splat did not count {} in {file}: no house rule note in play has {key}.",
            count(*entries, "entry", "entries"),
        );
        out.push((None, words));
    }
    for tracker in &rules.trackers {
        let Ok(def) = &tracker.def else { continue };
        for line in def.instances() {
            let value = state.value(rules, &tracker.key, line);
            if let Some(min) = def.min.filter(|min| value < *min) {
                let name = place_name(rules, &tracker.key, line);
                let words = format!("{name} is {value}, below its min of {min}.");
                out.push((Some(tracker.note), words));
            }
        }
    }
    out
}

pub fn in_play(rules: &Rules, note: Uuid) -> bool {
    rules.trackers.iter().any(|t| t.note == note)
        || rules.day_marks.iter().any(|m| m.note == note)
        || rules.problems.iter().any(|(owner, _)| *owner == Some(note))
}

pub fn start_words(def: &Definition) -> String {
    if let Start::Value(value) = &def.start {
        return format!("Start: {value}");
    }
    let start = |line: Option<&str>| format!("{} {}", line.unwrap_or_default(), def.start(line));
    let each: Vec<_> = def.instances().into_iter().map(start).collect();
    format!("Start: {}", each.join(", "))
}

/// Where the result of a deletion shows.
#[derive(Clone)]
pub enum Place {
    /// Under the history of this house rule note.
    History(Uuid),
    /// In place of the result of the act on this object.
    Result(String),
}

/// What one Delete takes out: the entry, the others of its press, and the entries on the notices
/// that they raised.
pub struct Deletion {
    place: Place,
    entries: Vec<Entry>,
    /// The act by its label and changes: `Take seal: Keyring +1`.
    pub name: String,
    pub label: String,
    pub detail: String,
    /// The changes of other acts that go too, with their sessions. The DM confirms them.
    pub related: Vec<(Option<Uuid>, String)>,
}

impl Deletion {
    /// Whether the ledger can lose these entries now.
    pub(super) fn stands(&self, trackers: &Trackers) -> bool {
        let Trackers {
            rules,
            today,
            ledger,
            ..
        } = trackers;
        !self.entries.is_empty() && removal(rules, today, ledger, &self.entries, false).is_ok()
    }
}

impl Trackers {
    pub fn deletion(&self, place: Place, entry: &Entry) -> Deletion {
        let entries = with_dependents(&self.ledger, entry);
        let (press, others): (Vec<Entry>, Vec<Entry>) = entries
            .iter()
            .cloned()
            .partition(|other| other.same_press(entry));
        let mut name = label(&self.rules, &self.ledger, &press);
        let changes = press.iter().filter_map(Entry::change).map(|change| {
            let tracker = self.rules.def(&change.tracker).map(|def| &def.name);
            let line = change.instance.as_ref().or(tracker);
            let line = line.unwrap_or(&change.tracker);
            format!("{line} {}", amount(change.amount))
        });
        let changes = changes.collect::<Vec<_>>().join(", ");
        if !changes.is_empty() {
            name = format!("{name}: {changes}");
        }
        let related = others.iter().map(|other| {
            let one = std::slice::from_ref(other);
            let words = result_words(&self.rules, &self.ledger, &self.state, one);
            (other.session, words)
        });
        let related = related.collect();
        let (label, detail) = match (entries.len(), others.len()) {
            (1, _) => ("Delete tracker change".to_owned(), name.clone()),
            (all, 0) => (format!("Delete {all} tracker changes"), name.clone()),
            (all, more) => {
                let more = count(more, "related entry", "related entries");
                let detail = format!("{name} and {more}");
                (format!("Delete {all} tracker changes"), detail)
            }
        };
        Deletion {
            place,
            entries,
            related,
            name,
            label,
            detail,
        }
    }

    pub fn delete(&mut self, shown: &Deletion) {
        let Deletion { place, name, .. } = shown;
        let gone = ids(&shown.entries);
        let (object, store): (_, fn(&mut Self) -> &mut Acts<Self>) = match place {
            Place::History(note) => {
                self.deleted_in = Some(*note);
                let object = format!("{note} {}", shown.entries[0].id);
                (object, |trackers| &mut trackers.deleted)
            }
            Place::Result(object) => (object.clone(), |trackers| &mut trackers.acts),
        };
        let mut placed = Vec::new();
        let done = self.commit(|rules, ledger, today| {
            let op = removal(rules, today, ledger, &shown.entries, false)?;
            let old = &ledger.changes;
            for (at, entry) in old.iter().enumerate() {
                if gone.contains(entry.id.as_str()) {
                    let before = at.checked_sub(1).map(|before| old[before].clone());
                    placed.push((before, entry.clone()));
                }
            }
            Ok(op)
        });
        if let Err(why) = done {
            let words = format!("“{name}” was not deleted. {why}");
            return store(self).refuse(words);
        }
        self.made.retain(|object, made| {
            let left = made.entries.iter().any(|e| gone.contains(e.id.as_str()));
            if left {
                self.acts.changed(object);
            }
            !left
        });
        let mut words = format!("Deleted “{name}”.");
        if !shown.related.is_empty() {
            let related = shown.related.iter().map(|(_, words)| words.as_str());
            let related = related.collect::<Vec<_>>().join(" ");
            words = format!("{words} With it: {related}");
        }
        let undo = format!("Undo delete {name}");
        store(self).done(object, words, undo, move |trackers| {
            let restored = trackers.commit(|rules, ledger, today| {
                let taken: HashSet<_> = ledger.changes.iter().filter_map(turn).collect();
                let twice = |entry: &&Entry| turn(entry).is_some_and(|turn| taken.contains(&turn));
                if let Some(entry) = placed.iter().map(|(_, entry)| entry).find(twice) {
                    let later = label(rules, ledger, std::slice::from_ref(entry));
                    return Err(Refused::DependsOn(later));
                }
                restore_op(rules, today, ledger, placed.clone()).map_err(|why| match why {
                    RestoreFault::Stale(cause) => cause,
                    RestoreFault::Dependent(name) => Refused::DependsOn(name),
                })
            });
            restored.map(|_| ())
        });
    }
}
