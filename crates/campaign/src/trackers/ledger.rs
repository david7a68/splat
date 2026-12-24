//! `Trackers.md`: one ordered list of acts in the campaign's root. Its one reader and writer.
use super::LEDGER_CHANGED;
use crate::file_batch::write;
use serde::{Deserialize, Serialize, Serializer, ser::SerializeMap};
use serde_yaml_ng::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use uuid::Uuid;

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
        let change_only = f.instance.is_some()
            || f.why.is_some()
            || f.row.is_some()
            || f.add.is_some()
            || f.set.is_some()
            || f.was.is_some();
        let wrong = || {
            let act =
                "one tracker change (add or set), or one notice action (roll, done or dismissed)";
            format!("Entry {} needs {act}.", f.id)
        };
        let action = match (f.tracker, f.notice) {
            (Some(tracker), None) if !f.done && !f.dismissed => Action::Change(ValueChange {
                tracker,
                instance: f.instance,
                amount: match (f.add, f.set, f.was) {
                    (Some(add), None, None) => Delta::Add { add },
                    (None, Some(set), was) => Delta::Set { set, was },
                    _ => return Err(wrong()),
                },
                why: f.why,
                roll: match f.roll {
                    None => None,
                    Some(Roll::Dice(text)) => Some(text),
                    Some(Roll::Table(_)) => return Err(wrong()),
                },
                row: f.row,
            }),
            (None, Some(notice)) if !change_only => {
                let act = match (f.roll, f.done, f.dismissed) {
                    (Some(Roll::Table(roll)), false, false) => NoticeAct::Roll(roll),
                    (None, true, false) => NoticeAct::Done,
                    (None, false, true) => NoticeAct::Dismissed,
                    _ => return Err(wrong()),
                };
                Action::Notice { notice, act }
            }
            _ => return Err(wrong()),
        };
        Ok(Entry {
            id: f.id,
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
    pub fn change(&self) -> Option<&str> {
        match self {
            Self::Value { change, .. } => Some(change),
            Self::Day { .. } => None,
        }
    }
}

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
        matches!(&self.action, Action::Notice { act, .. } if *act == NoticeAct::Dismissed)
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

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// An entry whose ID is already in the file is not added again.
    Append(Vec<Entry>),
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

    /// The file with these entries. Each comment in its properties stays, or nothing comes back.
    pub fn render(&self, old: &str) -> Result<String, String> {
        use splat_content::content::yaml;
        let (front, body) = crate::note::split_note(old).unwrap_or_default();
        let front = splat_content::normalise_line_endings(yaml_of(front));
        let new = serde_yaml_ng::to_value(self).map_err(|error| error.to_string())?;
        let yaml = match yaml::edit("The property block", &front, &new)? {
            Some(lines) => yaml::text(&front, &lines),
            None => yaml::words(self)?,
        };
        Ok(format!("---\n{yaml}---\n{body}"))
    }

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
                let mut missing = Vec::new();
                for (after, entry) in placed {
                    match held.get(&entry.id) {
                        Some(old) if *old != entry => return changed(),
                        Some(_) => {}
                        None => missing.push((after.as_ref(), entry)),
                    }
                }
                let mut missing = missing.into_iter().peekable();
                next.changes.clear();
                for old in std::iter::once(None).chain(self.changes.iter().map(Some)) {
                    next.changes.extend(old.cloned());
                    let mut last = old;
                    while let Some((_, entry)) = missing.next_if(|(after, _)| *after == last) {
                        next.changes.push(entry.clone());
                        last = Some(entry);
                    }
                }
                if missing.next().is_some() {
                    return changed();
                }
            }
        }
        Ok(next)
    }
}

fn yaml_of(front: &str) -> &str {
    let inner = front.trim_start_matches('\u{feff}');
    let inner = inner.strip_prefix("---").unwrap_or(front);
    let yaml = inner.rsplit_once("---").map_or(inner, |(yaml, _)| yaml);
    yaml.trim_start_matches(['\r', '\n'])
}

/// A ledger's properties have `trackers_version`. A note of the DM's with this name is no ledger,
/// and is never written over.
fn properties(front: &str) -> Result<Value, String> {
    let value: Value =
        serde_yaml_ng::from_str(yaml_of(front)).map_err(|error| error.to_string())?;
    match value.get("trackers_version") {
        Some(_) => Ok(value),
        None => Err(
            "Trackers.md is not a tracker ledger: its properties have no trackers_version.".into(),
        ),
    }
}

pub fn is_ledger(file_name: &str, front: Option<&str>) -> bool {
    file_name.eq_ignore_ascii_case(FILE) && front.is_some_and(|front| properties(front).is_ok())
}

pub fn path(campaign_root: &Path) -> PathBuf {
    campaign_root.join(FILE)
}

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

/// The bytes of the file before a write and after it.
pub type Swap = (Option<Vec<u8>>, Vec<u8>);

/// Read the file now, build the act from what it holds, and write the result as one atomic save.
/// Returns the bytes before and after, the list they hold, or why nothing was written. An act that
/// takes back `undone` gives the exact file of then, while the file is as that write left it.
pub fn commit(
    path: &Path,
    undone: Option<&Swap>,
    build: impl FnOnce(&Ledger) -> Result<Op, String>,
) -> Result<(Swap, Ledger, Op), String> {
    let not_read = |error| format!("{FILE} cannot be read: {error}");
    let not_saved = |error| format!("{FILE} was not saved: {error}");
    let before = read_bytes(path).map_err(not_read)?;
    let ledger = parse_bytes(before.as_deref()).map_err(not_read)?;
    let op = build(&ledger)?;
    if before.is_none() && matches!(op, Op::Restore(_)) {
        return Err(LEDGER_CHANGED.into());
    }
    let next = ledger.apply(&op)?;
    let old = String::from_utf8_lossy(before.as_deref().unwrap_or_default());
    let then = undone.filter(|(_, after)| before.as_ref() == Some(after));
    let then = then.and_then(|(then, _)| then.as_ref());
    let same = |then: &&Vec<u8>| parse_bytes(Some(then)).is_ok_and(|then| then == next);
    let bytes = match then.filter(same) {
        Some(then) => then.clone(),
        None => next.render(&old).map_err(not_saved)?.into_bytes(),
    };
    write(path, before.as_deref(), &bytes).map_err(|why| not_saved(why.words(path)))?;
    Ok(((before, bytes), next, op))
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::disallowed_methods,
        reason = "a test writes its fixtures and outside changes in a temporary folder"
    )]
    use super::*;
    use std::fs;

    const DESIGN: &str = "---\ntrackers_version: 1\nchanges:\n- id: c-1a2b3c4d\n  tracker: seals\n  for: Old Guard\n  add: 1\n  session: 070eca36-331c-46cc-b5a6-32a6e35265da\n  custom:\n  - keep\n  - this\n- id: c-5e6f7a8b\n  tracker: favor\n  add: -1\n  roll: '1d6: [4]'\n  row: A healing potion\n  use: u-77aa01\n  event: t-08a07eb0ec\n- id: c-6f7a8b9c\n  notice:\n    change: c-1a2b3c4d\n    at: 1\n  roll:\n    table: rival_track\n    for: Old Guard\n    value: 4\n    row: Takes a seal.\n- id: c-7a8b9c0d\n  notice:\n    change: c-1a2b3c4d\n    at: 1\n  done: true\n- id: c-8b9c0d1e\n  notice:\n    mark: month_end\n    day: 32\n  dismissed: true\nnotes:\n  seals/Old Guard: Coming for the party\n---\n\nThe DM's own words.\n";

    #[test]
    fn an_act_goes_in_once_and_undo_refuses_an_entry_changed_on_disk() {
        let ledger = Ledger::parse(DESIGN).unwrap();
        let text = ledger.render(DESIGN).unwrap();
        assert_eq!(text, DESIGN, "every field goes back as it was read");
        let entry = Entry::test_change("c-00000001", "favor", None, Delta::Add { add: 1 }, None);
        let edited = |ledger: &Ledger, at: usize| {
            let mut ledger = ledger.clone();
            if let Action::Change(change) = &mut ledger.changes[at].action {
                change.amount = Delta::Add { add: 20 };
            }
            ledger
        };
        let append = Op::Append(vec![entry.clone()]);
        let once = ledger.apply(&append).unwrap();
        assert_eq!(once.changes.len(), 6);
        assert_eq!(once.apply(&append).unwrap(), once);
        let remove = Op::Remove(vec![entry]);
        assert_eq!(once.apply(&remove).unwrap(), ledger);
        assert_eq!(ledger.apply(&remove).unwrap(), ledger);
        assert!(edited(&once, 5).apply(&remove).is_err());

        // Remove's Undo: each entry goes back after the one it followed, and once only.
        let [first, second] = [0, 1].map(|at| ledger.changes[at].clone());
        let restore = Op::Restore(vec![(Some(first.clone()), second.clone())]);
        let removed = once.apply(&Op::Remove(vec![second])).unwrap();
        assert_eq!(removed.apply(&restore).unwrap(), once);
        assert_eq!(once.apply(&restore).unwrap(), once);
        let gone = removed.apply(&Op::Remove(vec![first])).unwrap();
        for changed in [gone, edited(&once, 1), edited(&removed, 0)] {
            assert!(changed.apply(&restore).is_err());
        }
    }

    #[test]
    fn the_comments_in_the_properties_stay_or_stop_the_act() {
        let dir = tempfile::tempdir().unwrap();
        let path = path(dir.path());
        let read = || fs::read_to_string(&path).unwrap();
        let commented = DESIGN
            .replace("trackers_version: 1", "trackers_version: 1 # mine")
            .replace("- id: c-5e6f7a8b", "# The potion\n- id: c-5e6f7a8b")
            .replace("add: 1\n  session", "add: 1 # a seal\n  session");
        for text in [commented.clone(), commented.replace('\n', "\r\n")] {
            fs::write(&path, &text).unwrap();
            let entry = Entry::test_change("c-01", "favor", None, Delta::Add { add: 1 }, None);
            let append = |_: &Ledger| Ok(Op::Append(vec![entry.clone()]));
            commit(&path, None, append).unwrap();
            let row = "- id: c-01\n  tracker: favor\n  add: 1\nnotes:";
            let added = commented.replace("notes:", row);
            assert_eq!(read().replace("\r\n", "\n"), added);
            commit(&path, None, |_| Ok(Op::Remove(vec![entry.clone()]))).unwrap();
            assert_eq!(read().replace("\r\n", "\n"), commented);
        }
        fs::write(&path, &commented).unwrap();
        // The row goes, its comment stays, and the Undo gives the exact file of before.
        let ledger = Ledger::parse(&commented).unwrap();
        let [seal, potion] = [0, 1].map(|at| ledger.changes[at].clone());
        let (swap, ..) = commit(&path, None, |_| Ok(Op::Remove(vec![potion.clone()]))).unwrap();
        assert!(
            read().contains("# The potion\n- id: c-6f7a8b9c"),
            "{}",
            read()
        );
        let restore = |_: &Ledger| Ok(Op::Restore(vec![(Some(seal.clone()), potion.clone())]));
        commit(&path, Some(&swap), restore).unwrap();
        assert_eq!(read(), commented);
        // Words that came after the act stay with its Undo.
        commit(&path, None, |_| Ok(Op::Remove(vec![potion.clone()]))).unwrap();
        fs::write(&path, read() + "Later.\n").unwrap();
        commit(&path, Some(&swap), restore).unwrap();
        assert!(read().ends_with("Later.\n"));
        assert_eq!(Ledger::parse(&read()).unwrap(), ledger);

        fs::write(&path, &commented).unwrap();
        let why = commit(&path, None, |_| Ok(Op::Remove(vec![seal.clone()]))).unwrap_err();
        assert!(
            why.starts_with("Trackers.md was not saved: ") && why.contains("“# a seal”"),
            "{why}"
        );
        assert_eq!(read(), commented);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = path(dir.path());
        let changed = |was, now| DESIGN.replace(was, now);
        for text in [
            "---\nchanges: [\n---\n".to_owned(),
            "---\ntags: [race]\n---\n\n# A note of the DM's\n".to_owned(),
            changed("add: 1", "add: 1\n  set: 2"),
            changed("add: 1", "add: 1\n  was: 0"),
            changed("add: 1", "set: 3000000000"),
            changed("done: true", "done: true\n  dismissed: true"),
            changed("done: true", "done: true\n  tracker: seals\n  add: 1"),
            changed("done: true", "roll: 1d6"),
            changed("c-5e6f7a8b", "c-1a2b3c4d"),
        ] {
            fs::write(&path, &text).unwrap();
            let fault = commit(&path, None, |_| Ok(Op::Append(Vec::new()))).unwrap_err();
            assert!(fault.contains("Trackers.md"), "{fault}");
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
        }
    }
}
