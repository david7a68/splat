//! The history of each tracker and day mark, and the problems of the house rule notes.
use super::view::{outcome, roll_words};
use super::{
    ChangeLookup, Definition, Rules, Start, State, Trackers, checked_op, depends_on, ids, label,
    ledger, place_name, removal, touched_later, with_dependents,
};
use crate::design::{Acts, acts::Redo, count, signed, whole};
use ledger::{Action, Delta, Entry, Ledger, NoticeRef, Op};
use std::collections::{HashMap, HashSet};
use std::slice::from_ref;
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub entry: Entry,
    pub words: String,
    pub value: Option<i64>,
}

struct Changes<'a>(HashMap<&'a str, &'a Entry>);

impl<'a> Changes<'a> {
    fn of(ledger: &'a Ledger) -> Self {
        Self(ledger.changes.iter().map(|e| (e.id.as_str(), e)).collect())
    }
}

impl ChangeLookup for Changes<'_> {
    fn change(&self, id: &str) -> Option<&Entry> {
        self.0.get(id).copied()
    }
}

fn amount(delta: Delta) -> String {
    match delta {
        Delta::Set { set, .. } => format!("set to {}", whole(set.into())),
        Delta::Add { add } => signed(i64::from(add)),
    }
}

fn history_key<'a>(entry: &'a Entry, changes: &'a Changes<'_>) -> Option<&'a str> {
    match &entry.action {
        Action::Change(change) => Some(&change.tracker),
        Action::Notice { notice, .. } => match notice {
            NoticeRef::Value { change, .. } => Some(&changes.change(change)?.change()?.tracker),
            NoticeRef::Day { mark, .. } => Some(mark),
        },
    }
}

pub(super) fn rows(rules: &Rules, ledger: &Ledger, state: &State) -> HashMap<String, Vec<Row>> {
    let mut rows: HashMap<String, Vec<Row>> = HashMap::new();
    let changes = Changes::of(ledger);
    for entry in &ledger.changes {
        let one = from_ref(entry);
        let Some(key) = history_key(entry, &changes) else {
            continue;
        };
        let words = match &entry.action {
            Action::Change(change) => {
                let line = change.instance.as_ref();
                if change.why.is_none()
                    && let Delta::Set { set, .. } = change.amount
                {
                    let line = line.map_or(String::new(), |name| format!("{name}: "));
                    format!("{line}Set to {}", whole(set.into()))
                } else {
                    let line = line.map_or(String::new(), |name| format!("{name} "));
                    let label = label(rules, &changes, one);
                    format!("{label}: {line}{}", amount(change.amount))
                }
            }
            Action::Notice { .. } => outcome(rules, &changes, state, one).words(),
        };
        rows.entry(key.to_owned()).or_default().push(Row {
            entry: entry.clone(),
            words,
            value: state.effects.get(&entry.id).map(|effect| effect.value),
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
    let trackers = rules.trackers.iter();
    let trackers = trackers.filter_map(|t| Some((t.note, &t.key, t.def.as_ref().err()?)));
    let marks = rules.day_marks.iter();
    let marks = marks.filter_map(|m| Some((m.note, &m.key, m.def.as_ref().err()?)));
    for (note, key, error) in trackers.chain(marks) {
        let name = rules.member_names.get(&(note, key.clone())).unwrap_or(key);
        out.push((Some(note), format!("{name}: {error}")));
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
                let (value, min) = (whole(value), whole(min));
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
        return format!("Start: {}", whole(*value));
    }
    let start =
        |line: Option<&str>| format!("{} {}", line.unwrap_or_default(), whole(def.start(line)));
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

/// A history deletion belongs to its original note, even if the tracker moves.
pub fn owner(object: &str) -> Option<Uuid> {
    object.split_once(' ')?.0.parse().ok()
}

/// What one Delete takes out: the entry, the others of its press, and the entries on the notices
/// that they raised.
pub struct Deletion {
    place: Place,
    pub(super) entries: Vec<Entry>,
    /// The act by its label and changes: `Take seal: Keyring +1`.
    pub name: String,
    pub label: String,
    pub detail: String,
    /// What the selected press did, including each value it left.
    pub press: Vec<(Option<Uuid>, String)>,
    /// The changes of other acts that go too, with their sessions.
    pub related: Vec<(Option<Uuid>, String)>,
}

impl Deletion {
    pub fn together(&self) -> bool {
        self.entries.len() > 1
    }
}

impl super::Made {
    /// A press must still be possible where it goes back. A later Done can follow a
    /// roll, but two presses cannot both finish the same notice.
    fn may_restore(
        &self,
        rules: &Rules,
        today: &super::Today,
        ledger: &Ledger,
        next: &Ledger,
    ) -> Result<(), String> {
        if self.notice.is_some() {
            let first = &self.entries[0].id;
            let at = next
                .changes
                .iter()
                .position(|entry| &entry.id == first)
                .ok_or(super::LEDGER_CHANGED)?;
            let before = super::replay_entries(rules, &next.changes[..at], today);
            if before.notice_press(rules, &self.entries)? != self.notice {
                return Err(super::LEDGER_CHANGED.into());
            }
            let ends: HashSet<_> = self.entries.iter().filter_map(Entry::ended).collect();
            if !ends.is_empty()
                && ledger
                    .changes
                    .iter()
                    .filter_map(Entry::ended)
                    .any(|id| ends.contains(id))
            {
                return Err(super::LEDGER_CHANGED.into());
            }
        }
        let state = super::replay(rules, next, today);
        if outcome(rules, next, &state, &self.entries).words() != self.words() {
            return Err(super::LEDGER_CHANGED.into());
        }
        Ok(())
    }
}

impl Trackers {
    /// Commit read the ledger again before reporting a mismatch. A moved file can come back.
    pub(super) fn changed_press(&mut self, press: &super::Made) -> String {
        if !matches!(self.baseline, Some(Some(_))) || self.unreadable.is_some() {
            return super::LEDGER_CHANGED.into();
        }
        let current = Changes::of(&self.ledger);
        let mut edited = None;
        for old in &press.entries {
            let Some(now) = current.change(&old.id) else {
                self.acts.forget(press.id);
                let why = "Trackers.md changed. An entry is missing. Check the tracker’s history.";
                return crate::design::acts::refused_undo(why, &press.words());
            };
            if now != old {
                edited = Some(now);
            }
        }
        let Some(edited) = edited else {
            return super::LEDGER_CHANGED.into();
        };
        let history = history_key(edited, &current).and_then(|key| {
            self.rules
                .def(key)
                .map(|def| def.name.as_str())
                .or_else(|| self.rules.day_mark(key).map(super::DayMark::title))
        });
        let history = history.unwrap_or("the tracker’s");
        format!("Trackers.md changed. Undo would remove an edited entry. Check {history} history.")
    }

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
        let lookup = Changes::of(&self.ledger);
        let describe = |entry: &Entry| {
            // Give the value and roll at this point in the history. A reminder
            // raised then may no longer be due.
            let words = if let Some(change) = entry.change() {
                let name = place_name(&self.rules, &change.tracker, change.instance.as_deref());
                let mut words = match self.state.effects.get(&entry.id) {
                    Some(effect) => format!("{name} changed to {}.", whole(effect.value)),
                    None => format!("{name} {} did not count.", amount(change.amount)),
                };
                if let Some(roll) = roll_words(change) {
                    words.push(' ');
                    words.push_str(&roll);
                }
                words
            } else {
                outcome(&self.rules, &lookup, &self.state, from_ref(entry)).words()
            };
            (entry.session, words)
        };
        let press = press.iter().map(describe).collect();
        let related = others.iter().map(describe).collect();
        let label = match entries.len() {
            1 => "Delete tracker change".to_owned(),
            all => format!("Delete {all} tracker changes"),
        };
        let mut detail = name.clone();
        if !others.is_empty() {
            let more = count(others.len(), "related entry", "related entries");
            detail = format!("{name} and {more}");
        }
        Deletion {
            place,
            entries,
            press,
            related,
            name,
            label,
            detail,
        }
    }

    pub fn delete(&mut self, shown: &Deletion) {
        let Deletion { place, name, .. } = shown;
        let (object, store): (_, fn(&mut Self) -> &mut Acts<Self>) = match place {
            Place::History(note) => {
                let object = format!("{note} {}", shown.entries[0].id);
                (object, |trackers| &mut trackers.deleted)
            }
            Place::Result(object) => (object.clone(), |trackers| &mut trackers.acts),
        };
        let mut removed = None;
        if let Err(why) = self.swap_entries(&shown.entries, &mut removed, None) {
            let words = format!("“{name}” was not deleted. {why}");
            store(self).refuse(words);
            return store(self).owned_by(object);
        }
        let mut words = format!("Deleted “{name}”.");
        if !shown.related.is_empty() {
            let related = shown.related.iter().map(|(_, words)| words.as_str());
            let related = related.collect::<Vec<_>>().join(" ");
            words = format!("{words} With it: {related}");
        }
        let (undo, entries) = (format!("Undo delete {name}"), shown.entries.clone());
        store(self).swap(object, words, undo, Redo::NoWords, move |trackers| {
            trackers.swap_entries(&entries, &mut removed, None)
        });
    }

    /// A press and a deletion move the same entries in opposite directions.
    /// Only a press promises to put the values back as the DM saw them.
    pub(super) fn swap_entries(
        &mut self,
        entries: &[Entry],
        removed: &mut Option<Removed>,
        press: Option<&super::Made>,
    ) -> Result<(), String> {
        // A refused Undo keeps its button. A refused Redo leaves the history.
        let retry = match (press, removed.as_ref()) {
            (Some(_), Some(_)) => {
                "This Redo is no longer available. Use the action again if it still applies."
            }
            (None, None) => "If the entry is still in the history, open its menu to try again.",
            _ => "Use the Undo button to try again.",
        };
        let explain = |why: String| {
            if why == super::RULES_CHANGED {
                format!("{why} {retry}")
            } else {
                why
            }
        };
        let own = ids(entries);
        if let Some(Removed(placed, swap)) = removed {
            let result = self.commit(Some(swap), |rules, ledger, today| {
                if ledger.changes.iter().any(|e| own.contains(e.id.as_str())) {
                    return Err(super::LEDGER_CHANGED.into());
                }
                let op = checked_op(rules, today, ledger, Op::Restore(placed.clone()))?;
                let next = ledger.apply(&op)?;
                if let Some(later) = touched_later(&next, entries, press.is_some()) {
                    return Err(depends_on(&label(rules, ledger, from_ref(later))));
                }
                if let Some(press) = press {
                    press.may_restore(rules, today, ledger, &next)?;
                }
                Ok(op)
            });
            result.map_err(explain)?;
            *removed = None;
        } else {
            let mut placed = Vec::new();
            let made = press.map(|press| &press.swap);
            let result = self.commit(made, |rules, ledger, today| {
                let op = removal(rules, today, ledger, entries, press.is_some())?;
                let old = &ledger.changes;
                for (at, entry) in old.iter().enumerate() {
                    if own.contains(entry.id.as_str()) {
                        let before = at.checked_sub(1).map(|before| old[before].clone());
                        placed.push((before, entry.clone()));
                    }
                }
                Ok(op)
            });
            let (_, swap) = result.map_err(explain)?;
            *removed = Some(Removed(placed, swap));
            self.made.retain(|object, made| {
                let left = made.entries.iter().any(|e| own.contains(e.id.as_str()));
                if left {
                    self.acts.changed(object);
                }
                !left
            });
        }
        Ok(())
    }
}

pub(super) struct Removed(Vec<(Option<Entry>, Entry)>, ledger::Swap);
