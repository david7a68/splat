//! `Trackers.md`, the ledger: one ordered list of acts in the campaign's root. This module is
//! its one reader and its one writer. An act is applied to the file as it is on disk at the
//! click, and saved with the shared atomic write and its outside-change check
//! (`file_batch::apply`), so one act writes one file and never half of it.
use serde::{Deserialize, Serialize};
use serde_yaml_ng::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

/// The ledger's file name, in the campaign's root folder.
pub const FILE: &str = "Trackers.md";
const VERSION: u32 = 1;

fn version() -> u32 {
    VERSION
}

/// The whole file: a version, the acts in order, and one line of free text for a value.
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
            trackers_version: VERSION,
            changes: Vec::new(),
            notes: BTreeMap::new(),
            extra: BTreeMap::new(),
        }
    }
}

/// A press may write several entries. Each entry records exactly one change or notice action.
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

/// A change fits a signed 32-bit number. The sum of changes uses 64 bits.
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
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(1))?;
        match self {
            Self::Roll(roll) => map.serialize_entry("roll", roll)?,
            Self::Done => map.serialize_entry("done", &true)?,
            Self::Dismissed => map.serialize_entry("dismissed", &true)?,
        }
        map.end()
    }
}

/// The flat properties in Trackers.md. No partial or conflicting combination reaches replay.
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

    fn try_from(fields: Fields) -> Result<Self, String> {
        let Fields {
            id,
            tracker,
            instance,
            add,
            set,
            was,
            why,
            notice,
            roll,
            row,
            press,
            done,
            dismissed,
            session,
            event,
            extra,
        } = fields;
        let action = match (tracker, notice) {
            (Some(tracker), None) if !done && !dismissed => {
                let amount = match (add, set, was) {
                    (Some(add), None, None) => Delta::Add { add },
                    (None, Some(set), was) => Delta::Set { set, was },
                    _ => {
                        return Err(format!(
                            "Entry {id} needs either add or set. Only set can have was."
                        ));
                    }
                };
                let roll = match roll {
                    Some(Roll::Dice(text)) => Some(text),
                    None => None,
                    Some(Roll::Table(_)) => {
                        return Err(format!("Entry {id} needs a notice for a table roll."));
                    }
                };
                Action::Change(ValueChange {
                    tracker,
                    instance,
                    amount,
                    why,
                    roll,
                    row,
                })
            }
            (None, Some(notice))
                if instance.is_none()
                    && add.is_none()
                    && set.is_none()
                    && was.is_none()
                    && why.is_none()
                    && row.is_none() =>
            {
                let act = match (roll, done, dismissed) {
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
            press,
            session,
            event,
            extra,
        })
    }
}

/// A notice's identity. A mark at a value: the change that crossed the mark, and the mark's
/// value. A day mark: its key and the day it comes due on, so a notice is the same period
/// whatever event moved the clock there.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum NoticeRef {
    Value { change: String, at: i64 },
    Day { mark: String, day: u64 },
}

impl NoticeRef {
    /// The change that raised a notice at a value; a day notice has none.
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
        Entry {
            id: id.into(),
            ..Self::new(Action::Change(ValueChange {
                tracker: tracker.to_owned(),
                instance: line.map(str::to_owned),
                amount,
                why,
                roll: None,
                row: None,
            }))
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_notice(id: impl Into<String>, notice: NoticeRef, act: NoticeAct) -> Self {
        Entry {
            id: id.into(),
            ..Self::new(Action::Notice { notice, act })
        }
    }

    pub(super) fn new(action: Action) -> Self {
        Self {
            id: String::new(),
            action,
            press: None,
            session: None,
            event: None,
            extra: BTreeMap::new(),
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
            Action::Notice {
                notice,
                act: NoticeAct::Done | NoticeAct::Dismissed,
            } => Some(notice),
            _ => None,
        }
    }

    pub fn dismissed(&self) -> bool {
        matches!(
            self.action,
            Action::Notice {
                act: NoticeAct::Dismissed,
                ..
            }
        )
    }

    /// The entries of one act: those that share its `use`, or itself.
    pub fn same_press(&self, other: &Entry) -> bool {
        match (&self.press, &other.press) {
            (Some(a), Some(b)) => a == b,
            _ => self.id == other.id,
        }
    }
}

/// A new entry ID: `c-` and eight hex digits.
pub(super) fn new_id(prefix: &str, id: Uuid) -> String {
    let id = id.simple().to_string();
    format!("{prefix}-{}", &id[id.len() - 8..])
}

/// One act, as a change of the list on disk.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// New entries at the end. An entry whose ID is already in the file is not added again.
    Append(Vec<Entry>),
    /// These entries, exactly as they were read, leave the list.
    Remove(Vec<Entry>),
    /// Entries that a `Remove` took go back, each after the entry it followed then, as that
    /// entry was read (`None`: at the top), so the acts made since keep their places. Its order
    /// is the list's.
    Restore(Placed),
}

/// Removed entries with the entry each one followed when it was removed.
pub type Placed = Vec<(Option<Entry>, Entry)>;

impl Ledger {
    /// The file's text. A missing file is an empty ledger; a file that cannot be read is an
    /// error, and nothing is ever written over it.
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        let (front, _) = crate::note::split_note(text)
            .ok_or("Trackers.md has no properties block at its top.")?;
        let value = properties(front)?;
        let ledger: Self = serde_yaml_ng::from_value(value).map_err(|error| error.to_string())?;
        let mut seen = std::collections::HashSet::new();
        for entry in &ledger.changes {
            if !seen.insert(entry.id.as_str()) {
                return Err(format!("The ID {} is on two entries.", entry.id));
            }
        }
        Ok(ledger)
    }

    /// The text to write, with the body of `old` kept below the properties.
    pub fn render(&self, old: &str) -> Result<String, String> {
        let body = crate::note::split_note(old).map_or("", |(_, body)| body);
        let yaml = serde_yaml_ng::to_string(self).map_err(|error| error.to_string())?;
        Ok(format!("---\n{yaml}---\n{body}"))
    }

    /// The place of an entry as read, or a refusal when its ID now holds different fields.
    pub fn position_as_read(
        &self,
        entry: &Entry,
        part: super::Part,
    ) -> Result<Option<usize>, super::Refused> {
        let at = self.changes.iter().position(|old| old.id == entry.id);
        if at.is_some_and(|at| self.changes[at] != *entry) {
            return Err(super::Refused::Changed(part));
        }
        Ok(at)
    }

    /// The list after `op`, or why it cannot be applied to this list.
    pub fn apply(&self, op: &Op) -> Result<Self, super::Refused> {
        use super::{Part, Refused};
        use std::collections::{HashMap, HashSet};
        let mut next = self.clone();
        match op {
            Op::Append(entries) => {
                let mut seen: HashSet<_> = self.changes.iter().map(|old| &old.id).collect();
                next.changes.extend(
                    entries
                        .iter()
                        .filter(|entry| seen.insert(&entry.id))
                        .cloned(),
                );
            }
            Op::Remove(entries) => {
                let mut held: HashMap<_, _> =
                    self.changes.iter().map(|old| (&old.id, old)).collect();
                for entry in entries {
                    if held.remove(&entry.id).is_some_and(|old| old != entry) {
                        return Err(Refused::Changed(Part::Entry));
                    }
                }
                next.changes.retain(|entry| held.contains_key(&entry.id));
            }
            Op::Restore(placed) => {
                // Splice in ledger order. Each entry may follow one restored just
                // before it, or the same predecessor as another restored entry.
                let mut held: HashMap<_, _> =
                    self.changes.iter().map(|old| (&old.id, old)).collect();
                let mut links = HashMap::new();
                let mut previous = None;
                for old in &self.changes {
                    links.insert(previous, old);
                    previous = Some(&old.id);
                }
                for (after, entry) in placed {
                    if let Some(&old) = held.get(&entry.id) {
                        if old != entry {
                            return Err(Refused::Changed(Part::Entry));
                        }
                        continue;
                    }
                    if let Some(after) = after {
                        let old = held
                            .get(&after.id)
                            .ok_or(Refused::Gone(Part::EntryBefore))?;
                        if *old != after {
                            return Err(Refused::Changed(Part::EntryBefore));
                        }
                    }
                    held.insert(&entry.id, entry);
                    if let Some(following) = links.insert(after.as_ref().map(|e| &e.id), entry) {
                        links.insert(Some(&entry.id), following);
                    }
                }
                next.changes.clear();
                let mut previous = None;
                while let Some(&entry) = links.get(&previous) {
                    next.changes.push(entry.clone());
                    previous = Some(&entry.id);
                }
            }
        }
        Ok(next)
    }
}

/// The YAML between the fences of a properties block.
fn front_yaml(front: &str) -> &str {
    let inner = front
        .trim_start_matches('\u{feff}')
        .strip_prefix("---")
        .unwrap_or(front);
    let inner = inner.trim_start_matches(['\r', '\n']);
    inner.rsplit_once("---").map_or(inner, |(yaml, _)| yaml)
}

/// The one rule of what a ledger is: its properties, as parsed, have `trackers_version`. A note
/// of the DM's with this name is not a ledger, and is never written over.
fn properties(front: &str) -> Result<Value, String> {
    let value: Value =
        serde_yaml_ng::from_str(front_yaml(front)).map_err(|error| error.to_string())?;
    if value.get("trackers_version").is_none() {
        return Err(
            "Trackers.md is not a tracker ledger: its properties have no trackers_version.".into(),
        );
    }
    Ok(value)
}

/// Is this file in a campaign's root the ledger? Its name, and the rule of `properties`.
pub fn is_ledger(file_name: &str, front: Option<&str>) -> bool {
    file_name.eq_ignore_ascii_case(FILE) && front.is_some_and(|front| properties(front).is_ok())
}

/// Where the ledger of a campaign lives.
pub fn path(campaign_root: &Path) -> PathBuf {
    campaign_root.join(FILE)
}

/// What a save could not do.
#[derive(Clone, Debug, PartialEq)]
pub enum Fault {
    /// The file on disk cannot be read. Nothing is written.
    NotRead(String),
    /// The act does not fit the list on disk now. Nothing is written.
    Refused(super::Refused),
    /// The write failed. Nothing is written, and nothing waits.
    NotSaved(String),
}

/// The file as it is on disk now: its bytes, or none when it does not exist.
pub fn read_bytes(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(splat_content::file_fault::on_read(path)(error)),
    }
}

/// The ledger in these bytes.
pub fn parse_bytes(bytes: Option<&[u8]>) -> Result<Ledger, String> {
    match bytes {
        None => Ok(Ledger::default()),
        Some(bytes) => Ledger::parse(&String::from_utf8_lossy(bytes)),
    }
}

/// Read the file now, build the act from what it holds, and write the result as one atomic
/// save. Returns the bytes now on disk and the list they hold.
pub fn commit(
    path: &Path,
    build: impl FnOnce(&Ledger) -> Result<Op, super::Refused>,
) -> Result<(Vec<u8>, Ledger, Op), Fault> {
    let before = read_bytes(path).map_err(Fault::NotRead)?;
    let ledger = parse_bytes(before.as_deref()).map_err(Fault::NotRead)?;
    let op = build(&ledger).map_err(Fault::Refused)?;
    let next = ledger.apply(&op).map_err(Fault::Refused)?;
    let old = before
        .as_deref()
        .map(String::from_utf8_lossy)
        .unwrap_or_default();
    let text = match next.render(&old) {
        Ok(text) => text,
        Err(error) => return Err(Fault::NotSaved(error)),
    };
    use crate::file_batch::{Written, write};
    match write(path, before.as_deref(), text.as_bytes()) {
        Written::Done(()) => {}
        // Each act reads the file again (`read_bytes` above), so a refusal or a file kept
        // beside needs no baseline here.
        outcome @ (Written::Refused(_) | Written::NotRestored { .. }) => {
            return Err(Fault::NotSaved(outcome.words(path).unwrap_or_default()));
        }
    }
    Ok((text.into_bytes(), next, op))
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;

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
        assert_eq!(
            moved.apply(&Op::Restore(placed)),
            Err(crate::trackers::Refused::Changed(
                crate::trackers::Part::EntryBefore
            ))
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = path(dir.path());
        fs::write(&path, "---\nchanges: [\n---\n").unwrap();
        let fault = commit(&path, |_| Ok(Op::Append(Vec::new()))).unwrap_err();
        assert!(matches!(fault, Fault::NotRead(_)), "{fault:?}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "---\nchanges: [\n---\n");
        // A note of the DM's with the ledger's name.
        let note = "---\ntags: [race]\n---\n\n# Trackers\n";
        fs::write(&path, note).unwrap();
        assert!(matches!(
            commit(&path, |_| Ok(Op::Append(Vec::new()))),
            Err(Fault::NotRead(_))
        ));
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
                matches!(
                    commit(&path, |_| Ok(Op::Append(Vec::new()))),
                    Err(Fault::NotRead(_))
                ),
                "{invalid}"
            );
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
        fs::write(&path, DESIGN.replace("c-5e6f7a8b", "c-1a2b3c4d")).unwrap();
        assert!(matches!(
            commit(&path, |_| Ok(Op::Append(Vec::new()))),
            Err(Fault::NotRead(_))
        ));
    }
}
