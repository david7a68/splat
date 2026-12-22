//! `Trackers.md`: one ordered list of acts in the campaign's root. Its one reader and writer.
use super::LEDGER_CHANGED;
use crate::file_batch::{Written, write};
use serde::{Deserialize, Serialize, Serializer, ser::SerializeMap};
use serde_yaml_ng::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// The ledger's file name, in the campaign's root folder.
pub const FILE: &str = "Trackers.md";

fn version() -> u32 {
    1
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ledger {
    #[serde(default = "version")]
    pub trackers_version: u32,
    #[serde(default)]
    pub changes: Vec<Entry>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub notes: BTreeMap<String, String>,
    /// Keys this version does not know stay in the file.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl Default for Ledger {
    fn default() -> Self {
        Self {
            trackers_version: version(),
            changes: Vec::new(),
            notes: BTreeMap::new(),
            extra: BTreeMap::new(),
        }
    }
}

/// One change or one notice action. The entries of one press share its `use`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Fields")]
pub struct Entry {
    pub id: String,
    #[serde(flatten)]
    pub action: Action,
    #[serde(rename = "use", skip_serializing_if = "Option::is_none")]
    pub press: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Action {
    Change(ValueChange),
    Notice {
        notice: NoticeRef,
        #[serde(flatten)]
        act: NoticeAct,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ValueChange {
    pub tracker: String,
    #[serde(rename = "for", skip_serializing_if = "Option::is_none")]
    pub instance: Option<String>,
    #[serde(flatten)]
    pub amount: Delta,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roll: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Delta {
    Add {
        add: i32,
    },
    Set {
        set: i32,
        #[serde(skip_serializing_if = "Option::is_none")]
        was: Option<i64>,
    },
}

impl Delta {
    pub(super) fn value_after(self, before: i64) -> Option<i64> {
        match self {
            Self::Add { add } => before.checked_add(i64::from(add)),
            Self::Set { set, .. } => Some(i64::from(set)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum NoticeAct {
    Roll(TableRoll),
    Done,
    Dismissed,
}

impl Serialize for NoticeAct {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(1))?;
        match self {
            Self::Roll(roll) => map.serialize_entry("roll", roll)?,
            Self::Done => map.serialize_entry("done", &true)?,
            Self::Dismissed => map.serialize_entry("dismissed", &true)?,
        }
        map.end()
    }
}

/// An entry as the file holds it. A partial or a conflicting one is refused.
#[derive(Deserialize)]
struct Fields {
    id: String,
    tracker: Option<String>,
    #[serde(rename = "for")]
    instance: Option<String>,
    add: Option<i32>,
    set: Option<i32>,
    was: Option<i64>,
    why: Option<String>,
    notice: Option<NoticeRef>,
    roll: Option<Roll>,
    row: Option<String>,
    #[serde(rename = "use")]
    press: Option<String>,
    #[serde(default)]
    done: bool,
    #[serde(default)]
    dismissed: bool,
    session: Option<Uuid>,
    event: Option<String>,
    #[serde(flatten)]
    extra: BTreeMap<String, Value>,
}

impl TryFrom<Fields> for Entry {
    type Error = String;

    fn try_from(f: Fields) -> Result<Self, String> {
        let id = f.id;
        let change_only = f.instance.is_some()
            || f.why.is_some()
            || f.row.is_some()
            || f.add.is_some()
            || f.set.is_some()
            || f.was.is_some();
        let action = match (f.tracker, f.notice) {
            (Some(tracker), None) if !f.done && !f.dismissed => {
                let amount = match (f.add, f.set, f.was) {
                    (Some(add), None, None) => Delta::Add { add },
                    (None, Some(set), was) => Delta::Set { set, was },
                    _ => {
                        return Err(format!(
                            "Entry {id} needs either add or set. Only set can have was."
                        ));
                    }
                };
                let roll = match f.roll {
                    Some(Roll::Dice(text)) => Some(text),
                    None => None,
                    Some(Roll::Table(_)) => {
                        return Err(format!("Entry {id} needs a notice for a table roll."));
                    }
                };
                Action::Change(ValueChange {
                    tracker,
                    instance: f.instance,
                    amount,
                    why: f.why,
                    roll,
                    row: f.row,
                })
            }
            (None, Some(notice)) if !change_only => {
                let act = match (f.roll, f.done, f.dismissed) {
                    (Some(Roll::Table(roll)), false, false) => NoticeAct::Roll(roll),
                    (None, true, false) => NoticeAct::Done,
                    (None, false, true) => NoticeAct::Dismissed,
                    _ => {
                        return Err(format!(
                            "Entry {id} needs one notice action. Choose roll, done or dismissed."
                        ));
                    }
                };
                Action::Notice { notice, act }
            }
            _ => {
                return Err(format!(
                    "Entry {id} must be a tracker change or a notice action."
                ));
            }
        };
        Ok(Entry {
            id,
            action,
            press: f.press,
            session: f.session,
            event: f.event,
            extra: f.extra,
        })
    }
}

/// A notice's identity: the change that crossed a mark with the mark's value, or a day mark with
/// the day it comes due on.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum NoticeRef {
    Value { change: String, at: i64 },
    Day { mark: String, day: u64 },
}

impl NoticeRef {
    /// The change that raised a notice at a value.
    pub fn change(&self) -> Option<&str> {
        match self {
            Self::Value { change, .. } => Some(change),
            Self::Day { .. } => None,
        }
    }
}

/// A quick action's dice (`"1d6: [4]"`), or a notice's roll on a table.
#[derive(Deserialize)]
#[serde(untagged)]
enum Roll {
    Dice(String),
    Table(TableRoll),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableRoll {
    pub table: String,
    #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub value: i64,
    pub row: String,
}

impl Entry {
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_change(
        id: impl Into<String>,
        tracker: &str,
        line: Option<&str>,
        amount: Delta,
        why: Option<String>,
    ) -> Self {
        let change = ValueChange {
            tracker: tracker.to_owned(),
            instance: line.map(str::to_owned),
            amount,
            why,
            roll: None,
            row: None,
        };
        Self {
            id: id.into(),
            ..Action::Change(change).into()
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_notice(id: impl Into<String>, notice: NoticeRef, act: NoticeAct) -> Self {
        Self {
            id: id.into(),
            ..Action::Notice { notice, act }.into()
        }
    }

    pub fn change(&self) -> Option<&ValueChange> {
        match &self.action {
            Action::Change(change) => Some(change),
            Action::Notice { .. } => None,
        }
    }

    pub fn notice(&self) -> Option<&NoticeRef> {
        match &self.action {
            Action::Notice { notice, .. } => Some(notice),
            Action::Change(_) => None,
        }
    }

    pub fn ended(&self) -> Option<&NoticeRef> {
        match &self.action {
            Action::Notice { notice, act } if !matches!(act, NoticeAct::Roll(_)) => Some(notice),
            _ => None,
        }
    }

    pub fn dismissed(&self) -> bool {
        let Action::Notice { act, .. } = &self.action else {
            return false;
        };
        *act == NoticeAct::Dismissed
    }

    pub fn same_press(&self, other: &Entry) -> bool {
        self.id == other.id || self.press.is_some() && self.press == other.press
    }
}

impl From<Action> for Entry {
    fn from(action: Action) -> Self {
        Self {
            id: String::new(),
            action,
            press: None,
            session: None,
            event: None,
            extra: BTreeMap::new(),
        }
    }
}

/// One act, as a change of the list on disk.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// New entries at the end. An entry whose ID is already in the file is not added again.
    Append(Vec<Entry>),
    /// These entries, exactly as they were read, leave the list.
    Remove(Vec<Entry>),
    /// Removed entries go back, each after the entry it followed then (`None`: at the top), in
    /// the list's order.
    Restore(Vec<(Option<Entry>, Entry)>),
}

impl Ledger {
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        let (front, _) = crate::note::split_note(text)
            .ok_or("Trackers.md has no properties block at its top.")?;
        let ledger: Self =
            serde_yaml_ng::from_value(properties(front)?).map_err(|error| error.to_string())?;
        let mut seen = HashSet::new();
        let mut entries = ledger.changes.iter();
        match entries.find(|entry| !seen.insert(entry.id.as_str())) {
            Some(entry) => Err(format!("The ID {} is on two entries.", entry.id)),
            None => Ok(ledger),
        }
    }

    /// The text to write, with the body of `old` kept below the properties.
    pub fn render(&self, old: &str) -> Result<String, String> {
        let body = crate::note::split_note(old).map_or("", |(_, body)| body);
        let yaml = serde_yaml_ng::to_string(self).map_err(|error| error.to_string())?;
        Ok(format!("---\n{yaml}---\n{body}"))
    }

    /// The list after `op`, or why this list does not take it.
    pub fn apply(&self, op: &Op) -> Result<Self, String> {
        let changed = || Err(LEDGER_CHANGED.to_owned());
        let mut next = self.clone();
        let mut held: HashMap<_, _> = self.changes.iter().map(|old| (&old.id, old)).collect();
        match op {
            Op::Append(entries) => {
                for entry in entries {
                    if held.insert(&entry.id, entry).is_none() {
                        next.changes.push(entry.clone());
                    }
                }
            }
            Op::Remove(entries) => {
                for entry in entries {
                    if held.remove(&entry.id).is_some_and(|old| old != entry) {
                        return changed();
                    }
                }
                next.changes.retain(|entry| held.contains_key(&entry.id));
            }
            Op::Restore(placed) => {
                // The entry that follows each one, in time that does not grow with their product.
                let mut follows = HashMap::new();
                let mut previous = None;
                for old in &self.changes {
                    follows.insert(previous, old);
                    previous = Some(&old.id);
                }
                for (after, entry) in placed {
                    if let Some(&old) = held.get(&entry.id) {
                        if old != entry {
                            return changed();
                        }
                        continue;
                    }
                    if let Some(after) = after
                        && held.get(&after.id) != Some(&after)
                    {
                        return changed();
                    }
                    held.insert(&entry.id, entry);
                    let after = after.as_ref().map(|after| &after.id);
                    if let Some(following) = follows.insert(after, entry) {
                        follows.insert(Some(&entry.id), following);
                    }
                }
                next.changes.clear();
                let mut previous = None;
                while let Some(&entry) = follows.get(&previous) {
                    next.changes.push(entry.clone());
                    previous = Some(&entry.id);
                }
            }
        }
        Ok(next)
    }
}

/// A ledger's properties have `trackers_version`. A note of the DM's with this name is no ledger,
/// and is never written over.
fn properties(front: &str) -> Result<Value, String> {
    let inner = front.trim_start_matches('\u{feff}');
    let inner = inner.strip_prefix("---").unwrap_or(front);
    let yaml = inner.rsplit_once("---").map_or(inner, |(yaml, _)| yaml);
    let value: Value = serde_yaml_ng::from_str(yaml).map_err(|error| error.to_string())?;
    match value.get("trackers_version") {
        Some(_) => Ok(value),
        None => Err(
            "Trackers.md is not a tracker ledger: its properties have no trackers_version.".into(),
        ),
    }
}

/// Is this file in a campaign's root the ledger?
pub fn is_ledger(file_name: &str, front: Option<&str>) -> bool {
    file_name.eq_ignore_ascii_case(FILE) && front.is_some_and(|front| properties(front).is_ok())
}

pub fn path(campaign_root: &Path) -> PathBuf {
    campaign_root.join(FILE)
}

/// The file as it is on disk now: its bytes, or none when it does not exist.
pub fn read_bytes(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(splat_content::file_fault::on_read(path)(error)),
    }
}

pub fn parse_bytes(bytes: Option<&[u8]>) -> Result<Ledger, String> {
    Ledger::parse(&String::from_utf8_lossy(bytes.unwrap_or_default()))
}

/// Read the file now, build the act from what it holds, and write the result as one atomic save.
/// Returns the bytes now on disk and the list they hold, or why nothing was written.
pub fn commit(
    path: &Path,
    build: impl FnOnce(&Ledger) -> Result<Op, String>,
) -> Result<(Vec<u8>, Ledger, Op), String> {
    let not_read = |error| format!("{FILE} cannot be read: {error}");
    let not_saved = |error| format!("{FILE} was not saved: {error}");
    let before = read_bytes(path).map_err(not_read)?;
    let ledger = parse_bytes(before.as_deref()).map_err(not_read)?;
    let op = build(&ledger)?;
    let next = ledger.apply(&op)?;
    let old = String::from_utf8_lossy(before.as_deref().unwrap_or_default());
    let text = next.render(&old).map_err(not_saved)?;
    match write(path, before.as_deref(), text.as_bytes()) {
        Written::Done(()) => Ok((text.into_bytes(), next, op)),
        outcome => Err(not_saved(outcome.words(path).unwrap_or_default())),
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use std::fs;

    const DESIGN: &str = "---\ntrackers_version: 1\nchanges:\n- id: c-1a2b3c4d\n  tracker: seals\n  for: Old Guard\n  add: 1\n  session: 070eca36-331c-46cc-b5a6-32a6e35265da\n- id: c-5e6f7a8b\n  tracker: favor\n  add: -1\n  use: u-77aa01\n  roll: \"1d6: [4]\"\n  row: A healing potion\n  event: t-08a07eb0ec\n- id: c-6f7a8b9c\n  notice: {change: c-1a2b3c4d, at: 1}\n  roll: {table: rival_track, for: Old Guard, value: 4, row: Takes a seal.}\n  session: 070eca36-331c-46cc-b5a6-32a6e35265da\n- id: c-7a8b9c0d\n  notice: {change: c-1a2b3c4d, at: 1}\n  done: true\n  session: 070eca36-331c-46cc-b5a6-32a6e35265da\n- id: c-8b9c0d1e\n  notice: {mark: month_end, day: 32}\n  dismissed: true\nnotes:\n  seals/Old Guard: Coming for the party\n---\n\nThe DM's own words.\n";

    #[test]
    fn the_designs_ledger_reads_and_writes_back_every_field() {
        let text = DESIGN.replace("tracker: seals", "tracker: seals\n  custom: [keep, this]");
        let ledger = Ledger::parse(&text).unwrap();
        assert!(
            matches!(
                ledger.changes.iter().map(|e| &e.action).collect::<Vec<_>>().as_slice(),
                [
                    Action::Change(ValueChange { instance: Some(line), .. }),
                    Action::Change(ValueChange { roll: Some(dice), .. }),
                    Action::Notice { act: NoticeAct::Roll(TableRoll { value: 4, name: Some(name), .. }), .. },
                    Action::Notice { act: NoticeAct::Done, .. },
                    Action::Notice { notice: NoticeRef::Day { mark, day: 32 }, act: NoticeAct::Dismissed }
                ] if line == "Old Guard" && dice == "1d6: [4]" && name == "Old Guard" && mark == "month_end"
            ),
            "{:?}",
            ledger.changes
        );
        assert_eq!(ledger.changes[0].extra["custom"][1].as_str(), Some("this"));
        let text = ledger.render(&text).unwrap();
        assert!(text.ends_with("---\n\nThe DM's own words.\n"), "{text}");
        assert_eq!(Ledger::parse(&text).unwrap(), ledger);
    }

    #[test]
    fn a_retry_adds_an_entry_once_and_undo_refuses_an_entry_changed_on_disk() {
        let ledger = Ledger::parse(DESIGN).unwrap();
        let entry = Entry::test_change("c-00000001", "favor", None, Delta::Add { add: 1 }, None);
        let edit = |entry: &mut Entry, add| {
            let Action::Change(change) = &mut entry.action else {
                unreachable!()
            };
            change.amount = Delta::Add { add };
        };
        let once = ledger.apply(&Op::Append(vec![entry.clone()])).unwrap();
        let twice = once.apply(&Op::Append(vec![entry.clone()])).unwrap();
        assert_eq!(once, twice);
        assert_eq!(twice.changes.len(), 6);
        let mut edited = once.clone();
        edit(&mut edited.changes[5], 2);
        assert!(edited.apply(&Op::Remove(vec![entry.clone()])).is_err());
        let undone = once.apply(&Op::Remove(vec![entry.clone()])).unwrap();
        assert_eq!(undone, ledger);
        assert_eq!(undone.apply(&Op::Remove(vec![entry])).unwrap(), ledger);
        // Remove's Undo puts entries back after the entry each followed, also after a newer
        // act, and once only; it refuses when that entry or its own changed on disk.
        let second = ledger.changes[1].clone();
        let placed = vec![(Some(ledger.changes[0].clone()), second.clone())];
        let removed = once.apply(&Op::Remove(vec![second.clone()])).unwrap();
        let back = removed.apply(&Op::Restore(placed.clone())).unwrap();
        assert_eq!(back, once);
        assert_eq!(back.apply(&Op::Restore(placed.clone())).unwrap(), once);
        let first = ledger.changes[0].clone();
        let mut gone = removed.apply(&Op::Remove(vec![first])).unwrap();
        assert!(gone.apply(&Op::Restore(placed.clone())).is_err());
        gone = once.clone();
        edit(&mut gone.changes[1], 9);
        assert!(gone.apply(&Op::Restore(placed.clone())).is_err());
        // The entry before it was edited on disk: the place it names is not the place read.
        let mut moved = removed.clone();
        edit(&mut moved.changes[0], 20);
        assert!(moved.apply(&Op::Restore(placed)).is_err());
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = path(dir.path());
        fs::write(&path, "---\nchanges: [\n---\n").unwrap();
        let fault = commit(&path, |_| Ok(Op::Append(Vec::new()))).unwrap_err();
        assert!(fault.starts_with("Trackers.md cannot be read: "), "{fault}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "---\nchanges: [\n---\n");
        // A note of the DM's with the ledger's name.
        let note = "---\ntags: [race]\n---\n\n# Trackers\n";
        fs::write(&path, note).unwrap();
        assert!(commit(&path, |_| Ok(Op::Append(Vec::new()))).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), note);
        for (was, invalid) in [
            ("add: 1", "add: 1\n  set: 2"),
            ("add: 1", "add: 1\n  was: 0"),
            ("done: true", "done: true\n  dismissed: true"),
            ("done: true", "done: true\n  tracker: seals\n  add: 1"),
            ("done: true", "roll: 1d6"),
            ("add: 1", "set: 3000000000"),
        ] {
            let text = DESIGN.replace(was, invalid);
            fs::write(&path, &text).unwrap();
            assert!(
                commit(&path, |_| Ok(Op::Append(Vec::new()))).is_err(),
                "{invalid}"
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
        fs::write(&path, DESIGN.replace("c-5e6f7a8b", "c-1a2b3c4d")).unwrap();
        assert!(commit(&path, |_| Ok(Op::Append(Vec::new()))).is_err());
    }
}
